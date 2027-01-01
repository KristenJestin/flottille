//! The daemon's link to the user's other machines (`docs/remote.md`, "Architecture", "The
//! transport", "The version"), with remote on: one endpoint, whose links go through the user's hub
//! over the session this machine keeps to it (`hub_session.rs`); a link kept to every machine this
//! one trusts that the hub says is online. Nothing listens and no address is dialled: the direct
//! link was removed on 2026-11-21.
//!
//! No NAT traversal, no discovery: with the hub unreachable, machines do not link, and say so with
//! the hub's own sentence.
//!
//! The machines it trusts are in `remote/peers.json`, which the control session to the hub writes
//! from the member list once the machine is set up (`hub_session.rs`). It is in the key folder,
//! which no agent reaches (`gate::keys`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use flottille_core::paths::Paths;
use flottille_link::{
    Capabilities, ConnectionShare, Endpoint, Hello, Link, LinkError, MachineKey, MachineMessage,
    Message, Offered, PeerState, PublicKey, Role, Share, Traffic,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::VERSION;
use crate::daemon::Daemon;
use crate::projects::Failure;

/// The machines this one trusts.
const PEERS_FILE: &str = "peers.json";
/// The addresses of this machine declared by hand for the direct link, removed on 2026-11-21: a
/// key folder of before holds it, which the link's start takes away.
const ADDRESSES_FILE: &str = "addresses.json";
/// How often the daemon looks for a machine to dial.
const ROUND: Duration = Duration::from_secs(1);
/// The longest a machine that cannot be reached waits before it is dialled again.
const LONGEST_WAIT: Duration = Duration::from_secs(5);
/// What a machine this one does not trust is told.
const NOT_TRUSTED: &str = "refused: this machine's key is not one of the user's";
/// What closes the link to a machine the hub no longer says online.
const GONE_FROM_HUB: &str = "it is no longer connected to the hub";
/// What closes the second link two machines that dialled each other at once made.
const LINKED_ALREADY: &str = "linked already";
/// How long a request whose link was let go for another waits for the link kept.
const WAIT_KEPT: Duration = Duration::from_secs(10);
/// How long a key refused is not said again in the log.
const SAID_AGAIN: Duration = Duration::from_secs(60);
/// The most keys refused said in the log within `SAID_AGAIN`: a key costs a stranger nothing, so
/// each of its dials may bring a new one. The others are counted, and the count said.
const MOST_SAID: usize = 16;
/// How long the links wait at start for the hub's list, before they go on with the one kept.
const FIRST_LIST: Duration = Duration::from_secs(10);

/// What `remote/peers.json` holds.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Peers {
    #[serde(default)]
    machines: Vec<Peer>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Peer {
    name: String,
    key: PublicKey,
}

/// The peers' file as last read whole: one caught half written, or broken by hand, leaves it as
/// it was, and is said once.
struct Kept {
    last: Peers,
    /// Whether `last` is a file that was read whole: false while the file never was, so that an
    /// empty list is not taken for a member list with nobody in it.
    whole: bool,
    said: bool,
    /// What the file was when it was last read, whole or not.
    read: Option<Stamp>,
}

/// The keys refused since `since`, as the log said them.
struct Refused {
    since: Instant,
    /// The keys said, each once: `MOST_SAID` at most.
    said: HashSet<[u8; 32]>,
    /// The links refused whose key was not said.
    others: usize,
}

impl Refused {
    fn new(since: Instant) -> Refused {
        Refused {
            since,
            said: HashSet::new(),
            others: 0,
        }
    }
}

/// What this daemon sees of another machine.
struct Seen {
    state: PeerState,
    /// Since when, in milliseconds since the Unix epoch.
    since: u64,
    reason: Option<String>,
    /// Its build, as it last said it: kept once it is off, and of one that speaks another protocol.
    build: Option<String>,
    /// The link, its generation, and whether this machine dialled it.
    link: Option<(u64, Link, bool)>,
    /// The client link this machine dialled to carry its clients' requests to it.
    client: Option<Link>,
    /// What it offers, as it last said over its link: none once the link ended.
    offers: Option<Capabilities>,
    /// The accounts of its programs, under the same conditions: none for a machine of before.
    accounts: Option<flottille_link::AccountList>,
    /// The models of its programs, the same.
    models: Option<flottille_link::ModelList>,
    /// This machine's sessions and bots whose page is in front there, as it last said over its
    /// link: none once the link ended.
    in_front: Vec<String>,
    /// It runs a Flottille of before, which refused to ring for another machine on this link.
    rings_not: bool,
    dialling: bool,
    next_try: Instant,
    wait: Duration,
}

impl Seen {
    fn new() -> Seen {
        Seen {
            state: PeerState::Offline,
            since: now(),
            reason: None,
            build: None,
            link: None,
            client: None,
            offers: None,
            accounts: None,
            models: None,
            in_front: Vec::new(),
            rings_not: false,
            dialling: false,
            next_try: Instant::now(),
            wait: ROUND,
        }
    }

    fn set(&mut self, state: PeerState, reason: Option<String>) {
        if self.state != state {
            self.since = now();
        }
        self.state = state;
        self.reason = reason;
    }
}

/// Emits an event of the daemon's (`docs/events.md`), from the link and the hub's session.
pub(crate) type Emit = Arc<dyn Fn(&str, Value) + Send + Sync>;

/// Why a link to a machine removed from the member list is closed.
const REMOVED: &str = "it was removed from the member list";

/// The daemon's side of the link.
pub struct Remote {
    endpoint: Endpoint,
    folder: PathBuf,
    hello: Hello,
    peers: Mutex<Kept>,
    seen: Mutex<HashMap<[u8; 32], Seen>>,
    links: std::sync::atomic::AtomicU64,
    /// The keys refused lately, as the log said them.
    refused: Mutex<Refused>,
    /// The closes of sessions of this machine served, so that one is served once.
    closes: Mutex<flottille_link::ClosesServed>,
    /// The numbers of the messages kept by another machine that are being served; those served are
    /// in the store.
    writes: Mutex<HashSet<[u8; 16]>>,
    /// Held while the peers' file is read and written again: apart from `peers`, so that a link
    /// coming in is not judged after a write to the disk.
    writing: Mutex<()>,
    /// The control session to the hub.
    pub(crate) control: std::sync::OnceLock<Arc<crate::hub_session::Control>>,
    /// `None` once the hub's list was taken, or the hub could not give one at start; since when
    /// the daemon waits for one, at start and after the session to the hub was lost (a machine
    /// that wakes from a suspend). Meanwhile, `first_list` at most, no link is accepted or
    /// dialled, so that a machine off during a removal never links to the removed machine by the
    /// list it kept.
    heard: tokio::sync::watch::Sender<Option<tokio::time::Instant>>,
    /// `FIRST_LIST`; shorter in a test.
    first_list: Duration,
    /// The machines a link of which waits for the hub's list.
    waiting: Mutex<HashSet<[u8; 32]>>,
    /// The clocks as the session to the hub last saw them: a machine that woke from a suspend is
    /// told at once, before the session's next round sees it and ends.
    awake: Mutex<crate::hub_session::Awake>,
    emit: Emit,
    /// The requests of the user's clients this machine took, for every link: kept in memory, so
    /// that a restart refuses what was signed before it (`flottille_link::Requests`).
    requests: Mutex<flottille_link::Requests>,
    /// The daemon, which serves those requests as its own clients'; held weakly, the daemon
    /// holding the link.
    daemon: std::sync::OnceLock<std::sync::Weak<Daemon>>,
    /// What this machine offers the others while its member is a runner; none otherwise. Each
    /// link sends it when made and whenever it changes (`offer`).
    offered: tokio::sync::watch::Sender<Option<Capabilities>>,
    /// Asks `keep_offering` to look at what this machine offers now: a link was made.
    offer_now: tokio::sync::Notify,
    /// Wakes the requests that wait for the link kept to a machine (`Remote::send`).
    relinked: tokio::sync::Notify,
    /// This machine's live root sessions, light, while its member is a runner; none otherwise.
    /// Each link sends it when made and whenever it changes, as `offered`.
    sessions: tokio::sync::watch::Sender<Option<flottille_link::SessionList>>,
    /// This machine's projects, each by its repositories' remotes, while its member is a runner:
    /// sent as a message of its own, apart from the sessions (`docs/remote.md`, "The version").
    projects: tokio::sync::watch::Sender<Option<flottille_link::ProjectList>>,
    /// The pilots of another machine of this machine's led sessions, while its member is a runner:
    /// sent as a message of its own, as the projects are.
    pilots: tokio::sync::watch::Sender<Option<flottille_link::PilotList>>,
    /// This machine's bots, light, while its member is a runner (`docs/bots.md`).
    bots: tokio::sync::watch::Sender<Option<flottille_link::BotList>>,
    /// What the faces of this machine's bots have beside their head, their colour and their mouth,
    /// while its member is a runner: a message of its own (`docs/bots.md`, "Its look").
    looks: tokio::sync::watch::Sender<Option<flottille_link::LookList>>,
    /// What the face of each of this machine's bots shows, while its member is a runner: a message
    /// of its own, which changes in a turn where the bots do not (`docs/bots.md`, "Its face").
    faces: tokio::sync::watch::Sender<Option<flottille_link::FaceList>>,
    /// What each of this machine's bots is to the user's other bots, while its member is a runner:
    /// a message of its own (`docs/bots.md`, "Bots between them").
    cards: tokio::sync::watch::Sender<Option<flottille_link::CardList>>,
    /// What this machine's routines hold for the user, while its member is a runner: sent as a
    /// message of its own, as the projects are (#1893).
    routines: tokio::sync::watch::Sender<Option<flottille_link::RoutineList>>,
    /// What this machine's bots listen to, while its member is a runner: sent as a message of its
    /// own, as the projects are.
    listens: tokio::sync::watch::Sender<Option<flottille_link::ListenList>>,
    /// The next runs of the routines here that bots of other machines own, while its member is a
    /// runner: a message of its own (`docs/bots.md`, "What is coming").
    coming: tokio::sync::watch::Sender<Option<flottille_link::ComingList>>,
    /// Those with no next run, paused or on an event: a message of its own too.
    resting: tokio::sync::watch::Sender<Option<flottille_link::RestingList>>,
    /// What this build takes, said once its daemon runs: it never changes.
    takes: tokio::sync::watch::Sender<Option<flottille_link::Takes>>,
    /// The accounts of this machine's programs, while its member is a runner: a message of its own
    /// (`docs/agents.md`, "Accounts").
    accounts: tokio::sync::watch::Sender<Option<flottille_link::AccountList>>,
    /// The models of this machine's programs, the same.
    models: tokio::sync::watch::Sender<Option<flottille_link::ModelList>>,
    /// Counts the member lists taken: a watch carried for a device looks again whether the
    /// device is still a member.
    pub(crate) lists: tokio::sync::watch::Sender<u64>,
    /// The bundles offered to another machine, while it reads them (`travel.rs`).
    pub(crate) transfers: crate::travel::Transfers,
    /// The machines this one is reading a bundle from or placing code of, one thing at a time
    /// each (`travel.rs`).
    pub(crate) receiving: crate::travel::Receiving,
    /// The calls of this machine's agents sent to another machine and not answered yet
    /// (`across::forward`).
    pub(crate) calling: crate::across::Calling,
    /// The launches sent to another machine whose session is not recorded here yet
    /// (`launches.rs`).
    pub(crate) placing: crate::launches::Placings,
    /// The runners whose lists the store was last cut to (`unlist`): it is cut again only when
    /// they change.
    unlisted: Mutex<Option<Vec<String>>>,
    /// The machines trusted when the user was last told of the agents left in their mode on one
    /// removed (`across::modes_of_removed`).
    pub(crate) modes_told_for: Mutex<Option<Vec<PublicKey>>>,
    /// The addresses of the projects' repositories, kept until a project changes (`projects_of`).
    addresses: Addresses,
    /// The tunnels this machine carries and serves (`tunnel.rs`).
    pub(crate) tunnels: crate::tunnel::Tunnels,
    /// Becomes true when this link stops, for its own tasks: the daemon's stop, or remote turned
    /// off, or the link made again somewhere else.
    halt: Arc<tokio::sync::watch::Sender<bool>>,
}

/// Whether `error` says a message was not served because its link was let go for another to the
/// same machine (`LINKED_ALREADY`): by this side, or by the other, which turned it away.
fn unserved_for_another(error: &LinkError) -> bool {
    match error {
        LinkError::NotSent {
            reason: Some(reason),
            ..
        } => reason == LINKED_ALREADY,
        LinkError::TurnedAway(_) => true,
        _ => false,
    }
}

/// Starts the link: the endpoint, the loop that accepts and the one that dials, every link
/// through the hub. A link that cannot start is said, and the daemon goes on without it.
pub fn start(
    paths: &Paths,
    key: MachineKey,
    stopping: tokio::sync::watch::Receiver<bool>,
    emit: Emit,
    daemon: std::sync::Weak<Daemon>,
) -> Result<Arc<Remote>, String> {
    let endpoint = Endpoint::new(&key).map_err(|error| error.to_string())?;
    if crate::remote::says_listen(paths) {
        eprintln!(
            "flottille daemon: [remote] listen in daemon.toml is no longer read: every link goes through \
             the hub, and nothing listens (the key may be removed)"
        );
    }
    let folder = crate::remote::folder(paths);
    migrate(&folder);
    let remote = Arc::new(Remote::new(endpoint, folder, emit.clone()));
    let _ = remote.daemon.set(daemon);
    // The daemon's stop is this link's, and so is the link's own.
    tokio::spawn({
        let halt = remote.halt.clone();
        async move {
            tokio::select! {
                _ = stopped(stopping) => { halt.send_replace(true); }
                _ = stopped(halt.subscribe()) => {}
            }
        }
    });
    let stopping = remote.halt.subscribe();
    // Read before the first link comes in, which is judged by the file as last read.
    remote.peers();
    let control = Arc::new(crate::hub_session::Control::new(
        key,
        crate::remote::folder(paths),
        emit,
    ));
    let _ = remote.control.set(control.clone());
    tokio::spawn(accept(remote.clone()));
    tokio::spawn(crate::hub_session::run(
        control,
        remote.clone(),
        stopping.clone(),
    ));
    tokio::spawn(keep_offering(remote.clone(), stopping.clone()));
    tokio::spawn(dial(remote.clone(), stopping));
    Ok(remote)
}

/// Takes the direct link's addresses, removed on 2026-11-21, out of a key folder of before: the
/// addresses declared by hand (`addresses.json`), and those each machine trusted was given or told
/// (`addresses` and `told` in `peers.json`). The machines trusted stay. A file that cannot be read
/// or written is said, and left as it is: nothing reads those addresses any more.
fn migrate(folder: &Path) {
    let declared = folder.join(ADDRESSES_FILE);
    match std::fs::remove_file(&declared) {
        Ok(()) => eprintln!(
            "flottille daemon: {} of the direct link is removed: every link goes through the hub",
            declared.display()
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => eprintln!(
            "flottille daemon: {} is not removed: {error}",
            declared.display()
        ),
    }
    let file = folder.join(PEERS_FILE);
    let Ok(Some(before)) = read_json::<Option<Value>>(&file) else {
        return;
    };
    let addressed = before["machines"].as_array().is_some_and(|machines| {
        machines
            .iter()
            .any(|machine| machine.get("addresses").is_some() || machine.get("told").is_some())
    });
    if !addressed {
        return;
    }
    let peers = serde_json::from_value::<Peers>(before)
        .map_err(|error| error.to_string())
        .and_then(|peers| write_json(&file, &peers).map_err(|error| error.to_string()));
    if let Err(error) = peers {
        eprintln!(
            "flottille daemon: the addresses in {} are not removed: {error}",
            file.display()
        );
    }
}

/// Until `stopping` says so; nothing held of it, so that a `select!` holding it stays `Send`.
async fn stopped(mut stopping: tokio::sync::watch::Receiver<bool>) {
    let _ = stopping.wait_for(|stop| *stop).await;
}

/// The number of a build as its hello says it, `0.7.0-next.54 (next, d7eebb5329fd)`: `0.7.0-next.54`.
fn number(version: &str) -> &str {
    version.split_whitespace().next().unwrap_or(version)
}

/// Whether a machine of build `theirs` is behind this one, of build `ours`: `None` for the same
/// number, or one that is none.
fn behind(theirs: &str, ours: &str) -> Option<bool> {
    let (theirs, ours) = (
        semver::Version::parse(number(theirs)).ok()?,
        semver::Version::parse(number(ours)).ok()?,
    );
    (theirs != ours).then(|| theirs < ours)
}

/// Whether a machine of build `theirs` has every face of this version: from 0.7.4, its first
/// betas included, or one built from the sources, which says their number.
fn knows_every_face(theirs: &str) -> bool {
    is_from(theirs, (0, 7, 4))
}

/// Whether a machine of build `theirs` takes the wait of a bot at its usage limit with its face.
fn knows_waits(theirs: &str) -> bool {
    is_from(theirs, (0, 7, 7))
}

fn is_from(theirs: &str, version: (u64, u64, u64)) -> bool {
    semver::Version::parse(number(theirs)).is_ok_and(|theirs| {
        let theirs = (theirs.major, theirs.minor, theirs.patch);
        theirs >= version || theirs == (0, 1, 0)
    })
}

/// Whether a machine of the build `theirs` reads a list of faces that says the last words of a bot.
fn knows_last_words(theirs: &str) -> bool {
    is_from(theirs, (0, 8, 0))
}

/// `list` without what a build before 0.8 refuses.
fn without_last_words(mut list: flottille_link::FaceList) -> flottille_link::FaceList {
    for face in &mut list.faces {
        face.last = None;
    }
    list
}

/// `list` without what a build before 0.7.7 refuses.
fn without_waits(list: flottille_link::FaceList) -> flottille_link::FaceList {
    let mut list = without_last_words(list);
    for face in &mut list.faces {
        face.quota = None;
    }
    list
}

/// `list` as a build before 0.7.4 takes it.
fn before(mut list: flottille_link::FaceList) -> flottille_link::FaceList {
    for face in &mut list.faces {
        face.expression = flottille_core::bot::face_expression_before(&face.expression).to_owned();
        face.unread_since = None;
    }
    list
}

/// A line of what is served to a client of a build before 0.7.4 (a phone, another machine's
/// window): each bot it says, in an answer or an event, has a face that client knows. A bot is
/// what says `unread_since`.
fn with_faces_of_before(line: String) -> String {
    fn change(value: &mut Value) {
        match value {
            Value::Array(values) => values.iter_mut().for_each(change),
            Value::Object(fields) => {
                if fields.remove("unread_since").is_some()
                    && let Some(Value::String(said)) = fields.get_mut("expression")
                {
                    *said = flottille_core::bot::face_expression_before(said).to_owned();
                }
                fields.values_mut().for_each(change);
            }
            _ => {}
        }
    }
    // Its quotes are escaped in a text: this is a field.
    if !line.contains("\"unread_since\":") {
        return line;
    }
    let Ok(mut said) = serde_json::from_str(&line) else {
        return line;
    };
    change(&mut said);
    said.to_string()
}

/// This build's hello; a test build may make it another's.
/// The wall clock; in a test build, as far ahead as the file a test names says, in seconds, to
/// play a suspend.
pub(crate) fn wall_now() -> SystemTime {
    let now = SystemTime::now();
    let ahead = cfg!(debug_assertions)
        .then(|| std::env::var_os("FLOTTILLE_TEST_WALL_AHEAD_FILE"))
        .flatten()
        .and_then(|file| std::fs::read_to_string(file).ok())
        .and_then(|text| text.trim().parse().ok())
        .map(Duration::from_secs);
    ahead.map_or(now, |ahead| now + ahead)
}

pub(crate) fn hello() -> Hello {
    cfg!(debug_assertions)
        .then(|| std::env::var("FLOTTILLE_TEST_LINK_HELLO").ok())
        .flatten()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| Hello::ours(VERSION))
}

/// Whether a test makes this machine one of before for `method`: in a test build only, those
/// `FLOTTILLE_TEST_LOCAL_METHODS` lists are refused as a machine that answers them to its own
/// clients alone refuses them.
pub(crate) fn local_as_before(method: &str) -> bool {
    cfg!(debug_assertions)
        && std::env::var("FLOTTILLE_TEST_LOCAL_METHODS")
            .is_ok_and(|methods| methods.split(',').any(|local| local == method))
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_millis() as u64)
        .unwrap_or_default()
}

impl Remote {
    fn new(endpoint: Endpoint, folder: PathBuf, emit: Emit) -> Remote {
        Remote {
            endpoint,
            folder,
            hello: hello(),
            peers: Mutex::new(Kept {
                last: Peers::default(),
                whole: false,
                said: false,
                read: None,
            }),
            seen: Mutex::new(HashMap::new()),
            links: Default::default(),
            refused: Mutex::new(Refused::new(Instant::now())),
            closes: Mutex::new(flottille_link::ClosesServed::default()),
            writes: Mutex::default(),
            writing: Mutex::new(()),
            control: std::sync::OnceLock::new(),
            heard: tokio::sync::watch::Sender::new(Some(tokio::time::Instant::now())),
            first_list: FIRST_LIST,
            waiting: Mutex::new(HashSet::new()),
            awake: Mutex::new(crate::hub_session::Awake::now()),
            emit,
            requests: Mutex::new(flottille_link::Requests::new(SystemTime::now())),
            daemon: std::sync::OnceLock::new(),
            offered: tokio::sync::watch::Sender::new(None),
            offer_now: tokio::sync::Notify::new(),
            relinked: tokio::sync::Notify::new(),
            sessions: tokio::sync::watch::Sender::new(None),
            projects: tokio::sync::watch::Sender::new(None),
            pilots: tokio::sync::watch::Sender::new(None),
            bots: tokio::sync::watch::Sender::new(None),
            looks: tokio::sync::watch::Sender::new(None),
            faces: tokio::sync::watch::Sender::new(None),
            cards: tokio::sync::watch::Sender::new(None),
            routines: tokio::sync::watch::Sender::new(None),
            listens: tokio::sync::watch::Sender::new(None),
            coming: tokio::sync::watch::Sender::new(None),
            resting: tokio::sync::watch::Sender::new(None),
            takes: tokio::sync::watch::Sender::new(None),
            accounts: tokio::sync::watch::Sender::new(None),
            models: tokio::sync::watch::Sender::new(None),
            lists: tokio::sync::watch::Sender::new(0),
            tunnels: crate::tunnel::Tunnels::default(),
            halt: Arc::new(tokio::sync::watch::Sender::new(false)),
            transfers: Default::default(),
            receiving: Default::default(),
            calling: Default::default(),
            placing: Default::default(),
            unlisted: Mutex::new(None),
            modes_told_for: Mutex::new(None),
            addresses: Addresses::default(),
        }
    }

    /// Carries the links through the hub over a session to it just opened, until it ends.
    pub(crate) fn through(&self, port: flottille_link::RelayPort) {
        self.endpoint.through(port);
    }

    /// Why the hub cannot be reached now, when this machine has one and is not connected to it:
    /// what the links that go through it say.
    fn hub_down(&self) -> Option<String> {
        let seen = self.control.get()?.seen();
        if seen["state"] == "connected" {
            return None;
        }
        seen["reason"].as_str().map(str::to_owned)
    }

    /// `error` in a sentence: a machine with no session to the hub says why the hub is out of
    /// reach.
    fn said(&self, error: &LinkError) -> String {
        match (error, self.hub_down()) {
            (LinkError::NoHub(name), Some(why)) => format!("{name} cannot be reached: {why}"),
            _ => error.to_string(),
        }
    }

    /// This machine's name among the user's, as the member list says it.
    pub(crate) fn name_as(&self, name: &str) {
        self.endpoint.name_as(name);
    }

    /// The machines the member list says this one trusts: `(name, key)`. Written over the peers'
    /// file; the link to a machine no longer there is cut at once, and it is let go at the next
    /// round.
    pub(crate) fn trust_machines(&self, machines: Vec<(String, PublicKey)>) {
        let trusted: HashSet<[u8; 32]> = machines.iter().map(|(_, key)| *key.as_bytes()).collect();
        let file = self.folder.join(PEERS_FILE);
        {
            let _writing = self.writing.lock().unwrap();
            let peers = Peers {
                machines: machines
                    .into_iter()
                    .map(|(name, key)| Peer { name, key })
                    .collect(),
            };
            // Kept before the file is written: a link judged meanwhile is judged by this list,
            // never by the one before it, which may still hold a machine removed now.
            {
                let mut kept = self.peers.lock().unwrap();
                kept.last = peers.clone();
                kept.whole = true;
            }
            // A file broken by hand is written over: the list is what says whom to trust.
            let before = read_json::<Peers>(&file).unwrap_or_default();
            let same = serde_json::to_value(&peers).ok() == serde_json::to_value(&before).ok();
            if !same && let Err(error) = write_json(&file, &peers) {
                eprintln!(
                    "flottille daemon: the machines the hub's list trusts were not kept in {}: \
                     {error}",
                    file.display()
                );
            }
            // Kept again with the file's stamp: a `peers()` that read the file before it was
            // written set the list before back, and the stamp would keep it from being read again.
            let mut kept = self.peers.lock().unwrap();
            kept.last = peers;
            kept.read = stamp(&file);
            kept.said = false;
        }
        self.lists
            .send_modify(|taken| *taken = taken.wrapping_add(1));
        // A machine removed from the list: its link is cut now, not when it next says something.
        for (key, seen) in self.seen.lock().unwrap().iter() {
            if !trusted.contains(key) {
                for link in seen
                    .link
                    .iter()
                    .map(|(_, link, _)| link)
                    .chain(seen.client.as_ref())
                {
                    link.close(REMOVED);
                }
            }
        }
    }

    /// The hub's list was taken, or the hub cannot give one now: the links go on.
    pub(crate) fn heard_hub(&self) {
        self.heard.send_replace(None);
    }

    /// The session to the hub was lost: the links wait for the next list again.
    pub(crate) fn lost_hub(&self) {
        self.heard.send_replace(Some(tokio::time::Instant::now()));
    }

    /// The clocks the session to the hub saw at its round.
    /// A sleep since the pair stored is judged before it is overwritten: the session's round or
    /// start would otherwise hide it from `holding`.
    pub(crate) fn awake_at(&self, awake: crate::hub_session::Awake) {
        let slept = {
            let mut stored = self.awake.lock().unwrap();
            let slept = stored.slept_until(&awake);
            *stored = awake;
            slept
        };
        if slept {
            self.lost_hub();
        }
    }

    /// Whether new links wait for the hub's list now: also when the machine slept since the
    /// session's last round, the list it kept having missed what changed meanwhile.
    fn holding(&self) -> bool {
        let slept = {
            let mut awake = self.awake.lock().unwrap();
            let now = crate::hub_session::Awake::now();
            let slept = awake.slept_until(&now);
            if slept {
                *awake = now;
            }
            slept
        };
        if slept {
            self.lost_hub();
        }
        self.heard
            .borrow()
            .is_some_and(|since| since.elapsed() < self.first_list)
    }

    /// Until the hub was heard, `first_list` at most from when the daemon started waiting.
    async fn hub_heard(&self) {
        let mut heard = self.heard.subscribe();
        loop {
            let Some(since) = *heard.borrow_and_update() else {
                return;
            };
            let until = since + self.first_list;
            match tokio::time::timeout_at(until, heard.changed()).await {
                Ok(Ok(())) => continue,
                _ => return,
            }
        }
    }

    /// Closes every link, telling the other machines.
    pub async fn close(&self) {
        self.endpoint.close().await;
    }

    /// Stops this link for good: its tasks end and every link closes (remote turned off).
    pub async fn stop(&self) {
        self.halt.send_replace(true);
        self.close().await;
    }

    /// The machines this one trusts: the file as last read whole, read again only when it changed
    /// since (a hand edit changes its stamp). A list kept that the file could not be written
    /// with (disk full, read-only folder) is not given back the machines it lost.
    fn peers(&self) -> Peers {
        let file = self.folder.join(PEERS_FILE);
        let mut kept = self.peers.lock().unwrap();
        let now = stamp(&file);
        if now == kept.read {
            return kept.last.clone();
        }
        kept.read = now;
        match read_json::<Peers>(&file) {
            Ok(peers) => {
                kept.said = false;
                kept.whole = true;
                kept.last = peers.clone();
                peers
            }
            Err(error) => {
                if !kept.said {
                    eprintln!(
                        "flottille daemon: {} is not read, the last one read is kept: {error}",
                        file.display()
                    );
                    kept.said = true;
                }
                kept.last.clone()
            }
        }
    }

    /// The machine of `key`, when this one trusts it: by the peers' file as last read, read
    /// again only when it changed since, so that a key refused costs no read of it.
    fn trusted(&self, key: &PublicKey) -> Option<Peer> {
        let find = |peers: &Peers| peers.machines.iter().find(|peer| peer.key == *key).cloned();
        {
            let kept = self.peers.lock().unwrap();
            if let Some(peer) = find(&kept.last) {
                return Some(peer);
            }
            if stamp(&self.folder.join(PEERS_FILE)) == kept.read {
                return None;
            }
        }
        find(&self.peers())
    }

    /// Whether the peers as last read hold `key`: no file is read, so that it is asked under the
    /// `seen` lock. `trust_machines` changes them before it cuts the links under that lock.
    fn trusted_kept(&self, key: &PublicKey) -> bool {
        let kept = self.peers.lock().unwrap();
        kept.last.machines.iter().any(|peer| peer.key == *key)
    }

    /// A key refused: said in the log, unless it was lately.
    fn say_refused(&self, key: &PublicKey) {
        for line in self.refused_lines(Some(key), Instant::now()) {
            eprintln!("flottille daemon: {line}");
        }
    }

    /// What the log says of `key` refused at `now`: the key, the first time within `SAID_AGAIN`
    /// and while fewer than `MOST_SAID` were; then, once, that the others are counted. When
    /// `SAID_AGAIN` has passed, with a key or none, how many were counted, and all starts again.
    fn refused_lines(&self, key: Option<&PublicKey>, now: Instant) -> Vec<String> {
        let mut refused = self.refused.lock().unwrap();
        let mut lines = Vec::new();
        if now.duration_since(refused.since) >= SAID_AGAIN {
            if refused.others > 0 {
                lines.push(format!(
                    "{} other links were refused in the last minute, from keys not said",
                    refused.others
                ));
            }
            *refused = Refused::new(now);
        }
        let Some(key) = key else {
            return lines;
        };
        if refused.said.contains(key.as_bytes()) {
            return lines;
        }
        if refused.said.len() < MOST_SAID {
            refused.said.insert(*key.as_bytes());
            lines.push(format!(
                "refused a link from {}: not a machine this one trusts",
                key.fingerprint()
            ));
        } else {
            if refused.others == 0 {
                lines.push(format!(
                    "more than {MOST_SAID} keys were refused within a minute; the others are \
                     counted, not said"
                ));
            }
            refused.others += 1;
        }
        lines
    }

    /// A link made, `dialled` by this machine or by the other: kept, and served. When the two dialled each other at once, each holds two links: both
    /// keep the one the machine of the lower key dialled, and close the other.
    fn linked(self: &Arc<Self>, link: Link, name: String, dialled: bool) {
        let generation = self
            .links
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let key = *link.peer().as_bytes();
        // The peers' file read again if it changed, before the lock: none is read under it.
        let trusted = self.trusted(&link.peer()).is_some();
        {
            let mut seen = self.seen.lock().unwrap();
            // Judged again under the lock `trust_machines` cuts the links under: a removal that
            // came while this link was made has cut the others already, and would miss this one.
            if !trusted || !self.trusted_kept(&link.peer()) {
                link.close(NOT_TRUSTED);
                return;
            }
            let seen = seen.entry(key).or_insert_with(Seen::new);
            if let Some((_, old, old_dialled)) = &seen.link
                && *old_dialled != dialled
            {
                let ours_lower = self.endpoint.key().as_bytes() < link.peer().as_bytes();
                // The lower key's link is the one this side dialled when its key is the lower.
                let keep_new = dialled == ours_lower;
                let dialler = if ours_lower {
                    self.endpoint.key()
                } else {
                    link.peer()
                };
                eprintln!(
                    "flottille daemon: linked to {name} twice; kept the link dialled by {}",
                    dialler.fingerprint()
                );
                // The other is let go, not cut: what is under way on it is finished, what comes
                // is turned away unserved, and goes on the link kept (`Remote::send`).
                if !keep_new {
                    link.retire(LINKED_ALREADY);
                    // Read still, so that what comes on it is turned away, never left unread.
                    tokio::spawn(async move { while link.next().await.is_some() {} });
                    return;
                }
                old.retire(LINKED_ALREADY);
            } else if let Some((_, old, _)) = &seen.link {
                // A link of the same way again: the old one is gone and not noticed yet.
                old.retire(LINKED_ALREADY);
            }
            seen.set(PeerState::Online, None);
            seen.build = Some(link.theirs().flottille.clone());
            seen.link = Some((generation, link.clone(), dialled));
            seen.accounts = None;
            seen.models = None;
            seen.in_front.clear();
            seen.rings_not = false;
            seen.wait = ROUND;
        }
        self.relinked.notify_waiters();
        eprintln!(
            "flottille daemon: linked to {name} (protocol {})",
            link.protocol()
        );
        (self.emit)(
            "remote.connected",
            json!({"name": name, "fingerprint": link.peer().fingerprint()}),
        );
        // The faces it said before, and what it takes, are its version's: a machine of before says
        // none again, and its bots are shown by their state; one of this version says them now.
        if let Some(daemon) = self.daemon() {
            let machine: String = key.iter().map(|byte| format!("{byte:02x}")).collect();
            forget_said(&daemon, &machine);
        }
        tokio::spawn(offer(
            link.clone(),
            self.offered.subscribe(),
            MachineMessage::Capabilities,
            None,
        ));
        tokio::spawn(offer(
            link.clone(),
            self.sessions.subscribe(),
            MachineMessage::Sessions,
            None,
        ));
        tokio::spawn(offer(
            link.clone(),
            self.projects.subscribe(),
            MachineMessage::Projects,
            Some((
                name.to_owned(),
                "this machine's projects: its sessions go on, its project rows stay by name",
            )),
        ));
        tokio::spawn(offer(
            link.clone(),
            self.pilots.subscribe(),
            MachineMessage::Pilots,
            Some((
                name.to_owned(),
                "the parents of this machine's child sessions: its sessions go on, those with a \
                 parent on another machine as roots",
            )),
        ));
        tokio::spawn(offer(
            link.clone(),
            self.bots.subscribe(),
            MachineMessage::Bots,
            Some((
                name.to_owned(),
                "this machine's bots: its sessions go on, its bots are not shown there",
            )),
        ));
        tokio::spawn(offer(
            link.clone(),
            self.looks.subscribe(),
            MachineMessage::Looks,
            Some((
                name.to_owned(),
                "what the faces of this machine's bots wear: they are drawn there by their head \
                 and their colour",
            )),
        ));
        tokio::spawn(offer(
            link.clone(),
            self.faces.subscribe(),
            // A build before 0.7.4 has no face for what is new since, and refuses a list whose
            // faces say since when; one before 0.7.7, one that says what a bot waits for; one
            // before 0.8, one that says its last words.
            match &link.theirs().flottille {
                theirs if knows_last_words(theirs) => MachineMessage::Faces,
                theirs if knows_waits(theirs) => {
                    |list: flottille_link::FaceList| MachineMessage::Faces(without_last_words(list))
                }
                theirs if knows_every_face(theirs) => {
                    |list: flottille_link::FaceList| MachineMessage::Faces(without_waits(list))
                }
                _ => |list: flottille_link::FaceList| {
                    MachineMessage::Faces(before(without_waits(list)))
                },
            },
            Some((
                name.to_owned(),
                "the faces of this machine's bots: its bots are listed there, their faces as their \
                 state says",
            )),
        ));
        tokio::spawn(offer(
            link.clone(),
            self.cards.subscribe(),
            MachineMessage::Cards,
            Some((
                name.to_owned(),
                "what this machine's bots are for: its bots are listed there, to its bots by their \
                 names alone",
            )),
        ));
        tokio::spawn(offer(
            link.clone(),
            self.routines.subscribe(),
            MachineMessage::Routines,
            Some((
                name.to_owned(),
                "what this machine's routines hold: its runs stay rows of its sessions",
            )),
        ));
        tokio::spawn(offer(
            link.clone(),
            self.listens.subscribe(),
            MachineMessage::Listens,
            Some((
                name.to_owned(),
                "what this machine's bots listen to: what a program announces there wakes none of \
                 them",
            )),
        ));
        tokio::spawn(offer(
            link.clone(),
            self.coming.subscribe(),
            MachineMessage::Coming,
            Some((
                name.to_owned(),
                "the next runs of the routines its bots have here: they are not among what is \
                 coming for them there",
            )),
        ));
        tokio::spawn(offer(
            link.clone(),
            self.resting.subscribe(),
            MachineMessage::Resting,
            Some((
                name.to_owned(),
                "the routines its bots have here that are paused or run on an event: they are not \
                 among its bots' there",
            )),
        ));
        tokio::spawn(offer(
            link.clone(),
            self.accounts.subscribe(),
            MachineMessage::Accounts,
            Some((
                name.to_owned(),
                "the accounts of this machine's programs: its agents do not see them there",
            )),
        ));
        tokio::spawn(offer(
            link.clone(),
            self.takes.subscribe(),
            MachineMessage::Takes,
            Some((
                name.to_owned(),
                "what this machine takes: the runs of the routines its bots own there are the \
                 user's",
            )),
        ));
        tokio::spawn(offer(
            link.clone(),
            self.models.subscribe(),
            MachineMessage::Models,
            Some((
                name.to_owned(),
                "the models of this machine's programs: its agents do not see them there",
            )),
        ));
        let (tell, in_front) = tokio::sync::watch::channel(None);
        tokio::spawn(crate::presence::follow(self.clone(), link.peer(), tell));
        tokio::spawn(offer(
            link.clone(),
            in_front,
            MachineMessage::InFront,
            Some((
                name.to_owned(),
                "which of its pages are in front here: what they tell rings there",
            )),
        ));
        self.offer_now.notify_one();
        // What was kept for that machine while it was off goes now, in order.
        if let Some(daemon) = self.daemon() {
            let machine: String = key.iter().map(|byte| format!("{byte:02x}")).collect();
            crate::across::modes_again(&daemon, &machine);
            crate::across::stops_again(&daemon, &machine);
            crate::across::send_kept(&daemon, &machine);
            // And what became of the calls it did not answer.
            crate::across::ask_about(&daemon, &machine);
            // What its led sessions asked the user while it was off, told once.
            crate::across::relinked(&daemon, &machine);
        }
        // Where the user is, and what of this machine's it was told of, for as long as it lasts.
        tokio::spawn(crate::rings_across::say_where(self.clone(), link.clone()));
        tokio::spawn(crate::rings_across::keep_told(self.clone(), link.clone()));
        // The ghosts of its sessions, kept current while this link is the machine's.
        tokio::spawn(crate::ghost::follow(
            self.clone(),
            link.clone(),
            name.to_owned(),
            generation,
        ));
        tokio::spawn(serve(self.clone(), link, name, generation));
    }

    /// A link that could not be made, or that ended: the machine's state, said once in the log.
    fn failed(&self, key: [u8; 32], name: &str, error: &LinkError) {
        let reason = self.said(error);
        let state = error.state();
        let changed = {
            let mut seen = self.seen.lock().unwrap();
            let seen = seen.entry(key).or_insert_with(Seen::new);
            if seen.reason.as_deref() != Some(reason.as_str()) {
                eprintln!("flottille daemon: no link to {name}: {reason}");
            }
            let changed = seen.state != state || seen.reason.as_deref() != Some(reason.as_str());
            seen.set(state, Some(reason.clone()));
            if let LinkError::NeedsUpdate(refusal) = error {
                seen.build = Some(refusal.build());
            }
            seen.dialling = false;
            seen.next_try = Instant::now() + seen.wait;
            seen.wait = (seen.wait * 2).min(LONGEST_WAIT);
            changed
        };
        // No link is made or ended: the clients that watch learn it only from this, once a change.
        if changed {
            (self.emit)(
                "remote.machine_changed",
                json!({"name": name, "state": state.to_string(), "reason": reason}),
            );
        }
    }

    /// `remote.machines`: this machine, and the others as it sees them, with their roles and what
    /// the runners offer, this machine's looked at now; with `project`, the runners that would
    /// take a session of it on `agent` too (`offered`). It reads files and checks the list: called
    /// on a blocking thread.
    fn machines(&self, project: Option<&str>, agent: Option<&str>) -> Value {
        let key = self.endpoint.key();
        let listed = self.listed().ok();
        let role_of = |key: &PublicKey| {
            listed
                .as_ref()
                .and_then(|(members, _)| members.by_machine(key))
                .map(|member| member.role)
        };
        let offers = self.offers_here(listed.as_ref());
        let accounts = self
            .daemon()
            .map(|daemon| crate::accounts::to_name(&daemon));
        let this = json!({
            // Its member's name, once it is one: what a client signs a request of this machine's
            // for (`vault.share`).
            "name": listed.as_ref().map(|(_, name)| name),
            "role": role_of(&key),
            "offers": offers,
            "accounts": accounts,
            "key": key,
            "fingerprint": key.fingerprint(),
            "version": number(&self.hello.flottille),
        });
        // Read before the lock is taken: no file is read under it.
        let peers = self.peers().machines;
        let mut seen = self.seen.lock().unwrap();
        let mut offered = Vec::new();
        if let (Some(project), Some((_, name)), Some(offers)) = (project, &listed, &offers)
            && offers.refusal(name, project, agent).is_none()
        {
            offered.push(name.clone());
        }
        let machines: Vec<Value> = peers
            .into_iter()
            .map(|peer| {
                let seen = seen.entry(*peer.key.as_bytes()).or_insert_with(Seen::new);
                if let Some(project) = project
                    && seen.link.is_some()
                    && let Some(offers) = &seen.offers
                    && offers.refusal(&peer.name, project, agent).is_none()
                {
                    offered.push(peer.name.clone());
                }
                json!({
                    "name": peer.name,
                    "key": peer.key,
                    "fingerprint": peer.key.fingerprint(),
                    "role": role_of(&peer.key),
                    "offers": seen.offers,
                    // As it last said them over this link: `null` from a machine of before.
                    "accounts": seen.accounts.as_ref().map(|list| &list.accounts),
                    "state": seen.state.to_string(),
                    "since": seen.since,
                    "reason": seen.reason,
                    // The live link, through the hub, and whether this machine dialled it.
                    "reached": seen.link.as_ref().map(|(_, _, dialled)| {
                        json!({"address": "the hub", "dialled": dialled})
                    }),
                    // Its build, as it last said it: one of another build is said as such, linked,
                    // off or refused for its protocol (`docs/remote.md`, "The version").
                    "version": seen.build.as_deref().map(number),
                    "behind": seen
                        .build
                        .as_deref()
                        .and_then(|theirs| behind(theirs, &self.hello.flottille)),
                })
            })
            .collect();
        drop(seen);
        let hub = self
            .control
            .get()
            .map_or(Value::Null, |control| control.seen());
        let proposed = self
            .daemon
            .get()
            .and_then(std::sync::Weak::upgrade)
            .map_or(Value::Null, |daemon| crate::hub_session::proposed(&daemon));
        let mut machines = json!({
            "this": this,
            "machines": machines,
            "hub": hub,
            "proposed": proposed,
        });
        // Starting a session from a client: the runners that would take it, this machine first.
        if project.is_some() {
            machines["offered"] = json!(offered);
        }
        machines
    }
}

impl Remote {
    /// What this machine offers now, as `listed` says its member: none unless it is a runner.
    /// It reads the projects' files and the store: called on a blocking thread.
    fn offers_here(
        &self,
        listed: Option<&(flottille_link::Members, String)>,
    ) -> Option<Capabilities> {
        let (members, name) = listed?;
        let runner = members
            .members()
            .iter()
            .any(|member| member.name == *name && member.role == Role::Runner);
        let daemon = self.daemon.get().and_then(std::sync::Weak::upgrade)?;
        runner.then(|| offered(&daemon))
    }

    /// The accounts of this machine's programs, as `listed` says its member: none unless it is a
    /// runner. It reads files and the store: called on a blocking thread.
    fn accounts_here(
        &self,
        listed: Option<&(flottille_link::Members, String)>,
    ) -> Option<flottille_link::AccountList> {
        let (members, name) = listed?;
        let runner = members
            .members()
            .iter()
            .any(|member| member.name == *name && member.role == Role::Runner);
        let daemon = self.daemon().filter(|_| runner)?;
        let mut accounts = crate::accounts::to_name(&daemon);
        accounts.retain(flottille_link::OfferedAccount::fits);
        accounts.truncate(flottille_link::MOST_ACCOUNTS);
        Some(flottille_link::AccountList { accounts })
    }

    /// The models of this machine's programs, under the same conditions.
    fn models_here(
        &self,
        listed: Option<&(flottille_link::Members, String)>,
    ) -> Option<flottille_link::ModelList> {
        let (members, name) = listed?;
        let mut members = members.members().iter();
        let runner = members.any(|member| member.name == *name && member.role == Role::Runner);
        let daemon = self.daemon().filter(|_| runner)?;
        let providers = crate::named_models::here(&daemon);
        Some(flottille_link::ModelList::of(providers))
    }

    /// This machine's live root sessions, light, as `listed` says its member: none unless it is
    /// a runner, and an error when the store cannot be read (what is listed then stays as it was).
    /// It reads the store: called on a blocking thread.
    fn sessions_here(
        &self,
        listed: Option<&(flottille_link::Members, String)>,
    ) -> flottille_core::Result<Option<flottille_link::SessionList>> {
        let Some((members, name)) = listed else {
            return Ok(None);
        };
        let runner = members
            .members()
            .iter()
            .any(|member| member.name == *name && member.role == Role::Runner);
        let Some(daemon) = self.daemon.get().and_then(std::sync::Weak::upgrade) else {
            return Ok(None);
        };
        if !runner {
            return Ok(None);
        }
        try_sessions_of(&daemon).map(Some)
    }

    /// This machine's projects, as `sessions_here` says its sessions. It runs git for each
    /// repository: called on a blocking thread.
    fn projects_here(
        &self,
        listed: Option<&(flottille_link::Members, String)>,
    ) -> Option<flottille_link::ProjectList> {
        let (members, name) = listed?;
        let runner = members
            .members()
            .iter()
            .any(|member| member.name == *name && member.role == Role::Runner);
        let daemon = self.daemon.get().and_then(std::sync::Weak::upgrade)?;
        runner.then(|| projects_of(crate::projects::all(&daemon), &self.addresses))
    }

    /// Whether a machine is linked to this one now.
    fn linked_to_any(&self) -> bool {
        self.seen
            .lock()
            .unwrap()
            .values()
            .any(|seen| seen.link.is_some())
    }

    /// What this machine offers now, kept for the links to send when it changed. Looked at away
    /// from the tasks that take links: the list is checked, the projects' files read.
    async fn offer_if_changed(self: &Arc<Self>) {
        let remote = self.clone();
        let (
            (offers, accounts, models),
            sessions,
            projects,
            pilots,
            routines,
            (bots, looks, faces, cards),
        ) = crate::timings::spawn_blocking(move || {
            let listed = remote.listed().ok();
            // A store that cannot be read says nothing this round: the sessions and their pilots
            // stay as last said, never an empty list that makes every machine forget them.
            let sessions = match remote.sessions_here(listed.as_ref()) {
                Ok(sessions) => Some(sessions),
                Err(error) => {
                    eprintln!("flottille daemon: the sessions could not be listed: {error}");
                    None
                }
            };
            let pilots = sessions.as_ref().map(|sessions| {
                sessions
                    .as_ref()
                    .zip(remote.daemon())
                    .map(|(sessions, daemon)| pilots_of(&daemon, sessions))
            });
            let routines = sessions.as_ref().map(|sessions| {
                sessions
                    .as_ref()
                    .zip(remote.daemon())
                    .map(|(sessions, daemon)| routines_of(&daemon, sessions))
            });
            (
                (
                    remote.offers_here(listed.as_ref()),
                    remote.accounts_here(listed.as_ref()),
                    remote.models_here(listed.as_ref()),
                ),
                sessions,
                remote.projects_here(listed.as_ref()),
                pilots,
                routines,
                remote
                    .daemon()
                    .map(|daemon| {
                        (
                            bots_of(&daemon),
                            looks_of(&daemon),
                            faces_of(&daemon),
                            cards_of(&daemon),
                        )
                    })
                    .unwrap_or_default(),
            )
        })
        .await
        .unwrap_or_default();
        let listens = sessions.as_ref().map(|sessions| {
            let daemon = sessions.as_ref().and_then(|_| self.daemon());
            daemon.map(|daemon| crate::listens::listened_here(&daemon))
        });
        let coming = sessions.as_ref().map(|sessions| {
            let daemon = sessions.as_ref().and_then(|_| self.daemon());
            daemon.map(|daemon| crate::coming::for_others(&daemon))
        });
        let (coming, resting) = match coming {
            Some(said) => {
                let (coming, resting) = said.unzip();
                (Some(coming), Some(resting))
            }
            None => (None, None),
        };
        self.offered.send_if_modified(|current| {
            let changed = *current != offers;
            *current = offers;
            changed
        });
        let daemon = self.daemon().is_some();
        self.takes.send_if_modified(|current| {
            let says = daemon && current.is_none();
            if says {
                *current = Some(flottille_link::Takes::ours());
            }
            says
        });
        self.accounts.send_if_modified(|current| {
            let changed = *current != accounts;
            *current = accounts;
            changed
        });
        self.models.send_if_modified(|current| {
            let changed = *current != models;
            *current = models;
            changed
        });
        if let Some(sessions) = sessions {
            self.sessions.send_if_modified(|current| {
                let changed = *current != sessions;
                *current = sessions;
                changed
            });
        }
        self.projects.send_if_modified(|current| {
            let changed = *current != projects;
            *current = projects;
            changed
        });
        if let Some(pilots) = pilots {
            self.pilots.send_if_modified(|current| {
                let changed = *current != pilots;
                *current = pilots;
                changed
            });
        }
        if let Some(routines) = routines {
            self.routines.send_if_modified(|current| {
                let changed = *current != routines;
                *current = routines;
                changed
            });
        }
        if let Some(listens) = listens {
            self.listens.send_if_modified(|current| {
                let changed = *current != listens;
                *current = listens;
                changed
            });
        }
        if let Some(coming) = coming {
            self.coming.send_if_modified(|current| {
                let changed = *current != coming;
                *current = coming;
                changed
            });
        }
        if let Some(resting) = resting {
            self.resting.send_if_modified(|current| {
                let changed = *current != resting;
                *current = resting;
                changed
            });
        }
        if let Some(bots) = bots.filter(|_| !holding_bots_offer()) {
            self.bots.send_if_modified(|current| {
                let changed = current.as_ref() != Some(&bots);
                *current = Some(bots);
                changed
            });
        }
        if let Some(looks) = looks.filter(|_| !holding_bots_offer()) {
            self.looks.send_if_modified(|current| {
                let changed = current.as_ref() != Some(&looks);
                *current = Some(looks);
                changed
            });
        }
        self.offer_faces(faces);
        if let Some(cards) = cards {
            self.cards.send_if_modified(|current| {
                let changed = current.as_ref() != Some(&cards);
                *current = Some(cards);
                changed
            });
        }
    }

    /// Offers `faces`, the faces of this machine's bots, when they changed.
    fn offer_faces(&self, faces: Option<flottille_link::FaceList>) {
        if let Some(faces) = faces.filter(|_| !holding_bots_offer()) {
            self.faces.send_if_modified(|current| {
                let changed = current.as_ref() != Some(&faces);
                *current = Some(faces);
                changed
            });
        }
    }

    /// Whether the bot `id` of this machine is said in `state` already in the list of bots offered:
    /// a `bot.state` that says the same state changed its face alone.
    fn offered_in(&self, id: &str, state: &str) -> bool {
        self.bots.borrow().as_ref().is_some_and(|list| {
            list.bots
                .iter()
                .any(|bot| bot.id == id && bot.state == state)
        })
    }

    /// Whether the machine of `key` (hexadecimal) is linked to this one now.
    pub(crate) fn linked_now(&self, key: &str) -> bool {
        self.seen.lock().unwrap().iter().any(|(seen, state)| {
            seen.iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
                == key
                && state.link.is_some()
        })
    }

    /// The bots of another machine the machine of key `key` lists, said over its link: kept beside
    /// its sessions under the same conditions as them (`took_sessions`).
    fn took_bots(
        &self,
        key: &PublicKey,
        generation: u64,
        list: flottille_link::BotList,
    ) -> Result<Value, String> {
        let (members, _) = self.listed()?;
        let member = members
            .by_machine(key)
            .ok_or_else(|| "this machine is no member's".to_owned())?;
        if member.role != Role::Runner {
            return Err(format!(
                "{} is a {}: only a runner lists bots",
                member.name,
                member.role.word()
            ));
        }
        list.check()?;
        if !self.on_link(key, generation) {
            return Ok(json!({}));
        }
        let daemon = self
            .daemon()
            .ok_or_else(|| "the daemon is stopping".to_owned())?;
        let machine = hex_of(key);
        let before: Vec<flottille_link::LightBot> = daemon
            .read(|store| store.machine_sessions())
            .unwrap_or_default()
            .into_iter()
            .find(|(kept, ..)| *kept == machine)
            .and_then(|(_, _, kept, _)| serde_json::from_value(kept["bots"].clone()).ok())
            .unwrap_or_default();
        let bots = serde_json::to_value(&list.bots).map_err(|error| error.to_string())?;
        daemon
            .write(|store| {
                store.keep_machine_part(&machine, &member.name, "bots", &bots, now())?;
                Ok(((), None::<flottille_core::protocol::Event>))
            })
            .map_err(|error| error.to_string())?;
        crate::across::bots_listed(&daemon, &machine, &list.bots);
        // The id alone, never the bot: a client of before reads one under `bot` as this machine's.
        let mut said = json!({"machine": member.name});
        if let Some(bot) = one_bot_changed(&before, &list.bots) {
            said["bot"] = bot.into();
        }
        let _ = daemon.emit("bot.updated", said);
        Ok(json!({}))
    }

    /// What the faces of the bots of the machine of key `key` wear, said over its link: kept beside
    /// its bots under the same conditions as them (`took_bots`).
    fn took_looks(
        &self,
        key: &PublicKey,
        generation: u64,
        list: flottille_link::LookList,
    ) -> Result<Value, String> {
        let (members, _) = self.listed()?;
        let member = members
            .by_machine(key)
            .ok_or_else(|| "this machine is no member's".to_owned())?;
        if member.role != Role::Runner {
            return Err(format!(
                "{} is a {}: only a runner lists looks",
                member.name,
                member.role.word()
            ));
        }
        list.check()?;
        if !self.on_link(key, generation) {
            return Ok(json!({}));
        }
        let daemon = self
            .daemon()
            .ok_or_else(|| "the daemon is stopping".to_owned())?;
        let machine = hex_of(key);
        let looks = serde_json::to_value(&list.looks).map_err(|error| error.to_string())?;
        let same = daemon
            .read(|store| store.machine_sessions())
            .unwrap_or_default()
            .iter()
            .any(|(kept, _, list, _)| *kept == machine && list["looks"] == looks);
        // Said again at each link: nothing changed for a client then.
        if same {
            return Ok(json!({}));
        }
        daemon
            .write(|store| {
                store.keep_machine_part(&machine, &member.name, "looks", &looks, now())?;
                Ok(((), None::<flottille_core::protocol::Event>))
            })
            .map_err(|error| error.to_string())?;
        let _ = daemon.emit("bot.updated", json!({"machine": member.name}));
        Ok(json!({}))
    }

    /// The cards of the bots of the machine of key `key`, said over its link: kept beside its bots
    /// under the same conditions as them (`took_bots`), for this machine's bots alone.
    fn took_cards(
        &self,
        key: &PublicKey,
        generation: u64,
        list: flottille_link::CardList,
    ) -> Result<Value, String> {
        let (members, _) = self.listed()?;
        let member = members
            .by_machine(key)
            .ok_or_else(|| "this machine is no member's".to_owned())?;
        if member.role != Role::Runner {
            return Err(format!(
                "{} is a {}: only a runner lists bots",
                member.name,
                member.role.word()
            ));
        }
        list.check()?;
        if !self.on_link(key, generation) {
            return Ok(json!({}));
        }
        let daemon = self
            .daemon()
            .ok_or_else(|| "the daemon is stopping".to_owned())?;
        let cards = serde_json::to_value(&list.cards).map_err(|error| error.to_string())?;
        daemon
            .write(|store| {
                store.keep_machine_part(&hex_of(key), &member.name, "cards", &cards, now())?;
                Ok(((), None::<flottille_core::protocol::Event>))
            })
            .map_err(|error| error.to_string())?;
        Ok(json!({}))
    }

    /// The faces of the bots of the machine of key `key`, said over its link: kept beside its bots
    /// under the same conditions as them (`took_bots`), each one that changed said as its
    /// `bot.state`, with that machine's name, so that a client changes that face alone.
    fn took_faces(
        &self,
        key: &PublicKey,
        generation: u64,
        list: flottille_link::FaceList,
    ) -> Result<Value, String> {
        let (members, _) = self.listed()?;
        let member = members
            .by_machine(key)
            .ok_or_else(|| "this machine is no member's".to_owned())?;
        if member.role != Role::Runner {
            return Err(format!(
                "{} is a {}: only a runner lists faces",
                member.name,
                member.role.word()
            ));
        }
        list.check()?;
        if !self.on_link(key, generation) {
            return Ok(json!({}));
        }
        let daemon = self
            .daemon()
            .ok_or_else(|| "the daemon is stopping".to_owned())?;
        let machine = hex_of(key);
        let kept = daemon
            .read(|store| store.machine_sessions())
            .unwrap_or_default()
            .into_iter()
            .find(|(kept, ..)| *kept == machine)
            .map(|(_, _, list, _)| list)
            .unwrap_or_default();
        let before: Vec<flottille_link::LightFace> =
            serde_json::from_value(kept["faces"].clone()).unwrap_or_default();
        let bots: Vec<flottille_link::LightBot> =
            serde_json::from_value(kept["bots"].clone()).unwrap_or_default();
        let faces = serde_json::to_value(&list.faces).map_err(|error| error.to_string())?;
        daemon
            .write(|store| {
                store.keep_machine_part(&machine, &member.name, "faces", &faces, now())?;
                Ok(((), None::<flottille_core::protocol::Event>))
            })
            .map_err(|error| error.to_string())?;
        for face in list.faces.iter().filter(|face| !before.contains(face)) {
            let state = bots
                .iter()
                .find(|bot| bot.id == face.bot)
                .map_or("at_rest", |bot| bot.state.as_str());
            // What it waits for is in the list of bots, which a client then reads again.
            let was = before.iter().find(|was| was.bot == face.bot);
            let waits = was.and_then(|was| was.quota.as_ref()) != face.quota.as_ref();
            let _ = daemon.emit(
                "bot.state",
                json!({"bot": face.bot, "machine": member.name, "state": state,
                    "expression": face.expression, "unread_since": face.unread_since,
                    "last": face.last, "quota_changed": waits}),
            );
        }
        Ok(json!({}))
    }

    /// What a bot's face plays, said by the machine of key `key`: of its own bot, or of one of this
    /// machine's (`reactions.rs`).
    fn took_reaction(
        &self,
        key: &PublicKey,
        said: &flottille_link::BotReaction,
    ) -> Result<Value, String> {
        let (members, _) = self.listed()?;
        let member = members
            .by_machine(key)
            .filter(|member| member.role == Role::Runner)
            .ok_or_else(|| "only a runner has bots".to_owned())?;
        said.check()?;
        let daemon = self
            .daemon()
            .ok_or_else(|| "the daemon is stopping".to_owned())?;
        crate::reactions::told(&daemon, &member.name, said)?;
        Ok(json!({}))
    }

    /// The links there are now to the machine of key `machine` (hexadecimal), or to every machine.
    pub(crate) fn links_to(&self, machine: Option<&str>) -> Vec<Link> {
        let peers = self.peers().machines;
        let seen = self.seen.lock().unwrap();
        peers
            .iter()
            .filter(|peer| machine.is_none_or(|machine| hex_of(&peer.key) == machine))
            .filter_map(|peer| Some(seen.get(peer.key.as_bytes())?.link.as_ref()?.1.clone()))
            .collect()
    }

    /// What the machine of `key` offers, said over its link of `generation`: kept when its member
    /// is a runner and the offer within its bounds; refused otherwise, with why. It checks the
    /// list: called on a blocking thread.
    fn took_offers(
        &self,
        key: &PublicKey,
        generation: u64,
        offers: Capabilities,
    ) -> Result<Value, String> {
        let (members, _) = self.listed()?;
        let member = members
            .by_machine(key)
            .ok_or_else(|| "this machine is no member's".to_owned())?;
        if member.role != Role::Runner {
            return Err(format!(
                "{} is a {}: only a runner offers",
                member.name,
                member.role.word()
            ));
        }
        offers.check()?;
        self.keep_offers(key, generation, offers);
        Ok(json!({}))
    }

    /// The accounts of the machine of `key`, said over its link of `generation`: kept under the same
    /// conditions as its offer (`took_offers`). It checks the list: called on a blocking thread.
    fn took_accounts(
        &self,
        key: &PublicKey,
        generation: u64,
        list: flottille_link::AccountList,
    ) -> Result<Value, String> {
        let (members, _) = self.listed()?;
        let member = members
            .by_machine(key)
            .ok_or_else(|| "this machine is no member's".to_owned())?;
        if member.role != Role::Runner {
            return Err(format!(
                "{} is a {}: only a runner has accounts to run on",
                member.name,
                member.role.word()
            ));
        }
        list.check()?;
        if let Some(seen) = self.seen.lock().unwrap().get_mut(key.as_bytes())
            && seen
                .link
                .as_ref()
                .is_some_and(|(at, _, _)| *at == generation)
        {
            seen.accounts = Some(list);
        }
        Ok(json!({}))
    }

    /// The models of the machine of `key`, kept as its accounts are (`took_accounts`).
    fn took_models(
        &self,
        key: &PublicKey,
        generation: u64,
        list: flottille_link::ModelList,
    ) -> Result<Value, String> {
        let (members, _) = self.listed()?;
        let member = members
            .by_machine(key)
            .ok_or_else(|| "this machine is no member's".to_owned())?;
        if member.role != Role::Runner {
            return Err(format!(
                "{} is a {}: only a runner has models to run on",
                member.name,
                member.role.word()
            ));
        }
        list.check()?;
        if let Some(seen) = self.seen.lock().unwrap().get_mut(key.as_bytes())
            && seen
                .link
                .as_ref()
                .is_some_and(|(at, _, _)| *at == generation)
        {
            seen.models = Some(list);
        }
        Ok(json!({}))
    }

    /// This machine's live root sessions as it lists them to the others, from now on: none
    /// while its member is no runner.
    pub(crate) fn listed_sessions(
        &self,
    ) -> tokio::sync::watch::Receiver<Option<flottille_link::SessionList>> {
        self.sessions.subscribe()
    }

    /// Whether the link of `generation` is the one kept for the machine of `key`.
    pub(crate) fn on_link(&self, key: &PublicKey, generation: u64) -> bool {
        self.seen
            .lock()
            .unwrap()
            .get(key.as_bytes())
            .is_some_and(|seen| {
                seen.link
                    .as_ref()
                    .is_some_and(|(at, _, _)| *at == generation)
            })
    }

    /// Keeps what the machine of `key` offers, when its link of `generation` is the one kept: a
    /// link replaced since says nothing of the machine any more.
    fn keep_offers(&self, key: &PublicKey, generation: u64, offers: Capabilities) {
        let changed = match self.seen.lock().unwrap().get_mut(key.as_bytes()) {
            Some(seen)
                if seen
                    .link
                    .as_ref()
                    .is_some_and(|(at, _, _)| *at == generation) =>
            {
                seen.offers.replace(offers.clone()) != Some(offers)
            }
            _ => false,
        };
        if changed && let Some(name) = self.name_of(key) {
            (self.emit)("remote.machine_changed", json!({"name": name}));
        }
    }
}

/// How often, while a link is up, what this machine offers is looked at again for what no event
/// says: a login file that appeared or went.
const OFFER_POLL: Duration = Duration::from_secs(30);

/// [`OFFER_POLL`], or, in a test build, `FLOTTILLE_TEST_OFFER_MS`: a test sees a login file
/// within a moment.
fn offer_poll() -> Duration {
    if cfg!(debug_assertions)
        && let Some(ms) = std::env::var("FLOTTILLE_TEST_OFFER_MS")
            .ok()
            .and_then(|ms| ms.parse().ok())
    {
        return Duration::from_millis(ms);
    }
    OFFER_POLL
}

/// Whether what this machine offers, or its list of sessions, may have changed with the event
/// `name`: a project added, edited or removed, a provider changed, a session that started,
/// ended, was written to, answered or asked, or whose answer was taken back; never what an agent
/// streams during a turn.
fn moves_offer(name: &str) -> bool {
    (name.starts_with("agent.")
        && !matches!(
            name,
            "agent.message"
                | "agent.thought"
                | "agent.tool_call"
                | "agent.tool_served"
                | "agent.usage"
                | "agent.plan"
        ))
        || name.starts_with("approval.")
        // A bot made, changed, removed, or its state: its light row on the other machines, which
        // are told nothing of those this one hides.
        || (name.starts_with("bot.") && name != "bot.hidden_changed")
        || name.starts_with("project.")
        || name.starts_with("provider.")
        // A run that starts, ends or is opened changes what the routines hold.
        || name.starts_with("routine.")
        // A project's private words, and its workspaces' branches, are in `words`.
        || matches!(
            name,
            "memory.settings_changed"
                | "workspace.created"
                | "workspace.removed"
                | "delivery.withdrawn"
        )
        || matches!(
            name,
            "agent.created"
                | "agent.ended"
                | "agent.failed"
                | "agent.died"
                | "agent.resumed"
                | "agent.replaced"
        )
}

/// Keeps what this machine offers (`docs/remote.md`, "Roles"), looked at when a link is made,
/// after an event that may change it (`moves_offer`) and every `OFFER_POLL`; never while no
/// machine is linked to this one.
async fn keep_offering(remote: Arc<Remote>, mut stopping: tokio::sync::watch::Receiver<bool>) {
    let mut live = remote
        .daemon
        .get()
        .and_then(std::sync::Weak::upgrade)
        .and_then(|daemon| daemon.live());
    let mut poll = tokio::time::interval(offer_poll());
    poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = remote.offer_now.notified() => {}
            _ = poll.tick() => {}
            moved = moved(&remote, &mut live) => match moved {
                Moved::Nothing => continue,
                // A face alone: its own message, the lists not read again.
                Moved::Face => {
                    if remote.linked_to_any() {
                        let faces = remote.daemon().and_then(|daemon| faces_of(&daemon));
                        remote.offer_faces(faces);
                    }
                    continue;
                }
                Moved::Offer => {}
            },
            _ = stopping.wait_for(|stopping| *stopping) => return,
        }
        if remote.linked_to_any() {
            remote.offer_if_changed().await;
        }
    }
}

/// What an event of the daemon's changes of what this machine offers.
enum Moved {
    Nothing,
    /// The face of one of its bots, alone.
    Face,
    /// What it offers or one of its lists, maybe.
    Offer,
}

/// The next event of the daemon's: what it may change of what this machine offers. Events missed
/// may change anything; once the daemon stops, no event comes.
async fn moved(
    remote: &Remote,
    live: &mut Option<tokio::sync::broadcast::Receiver<flottille_protocol::Event>>,
) -> Moved {
    let Some(events) = live else {
        return std::future::pending().await;
    };
    match events.recv().await {
        // A bot of another machine moves nothing here; one of this machine in the state it is
        // listed in changed its face alone.
        Ok(event) if event.name == "bot.state" => {
            if !event.data["machine"].is_null() {
                Moved::Nothing
            } else if remote.offered_in(
                event.data["bot"].as_str().unwrap_or_default(),
                event.data["state"].as_str().unwrap_or_default(),
            ) {
                Moved::Face
            } else {
                Moved::Offer
            }
        }
        Ok(event) if moves_offer(&event.name) => Moved::Offer,
        Ok(_) => Moved::Nothing,
        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => Moved::Offer,
        Err(tokio::sync::broadcast::error::RecvError::Closed) => {
            *live = None;
            Moved::Nothing
        }
    }
}

/// What this machine offers (`docs/remote.md`, "Roles"): each project with its children cap
/// minus the children that run or are being launched, and each provider enabled, installed (its
/// program on `PATH`, or a test's override) and signed in where Flottille can see it: its login
/// file present, checked by its metadata only and never opened, or its sign-in variable set,
/// never read.
pub(crate) fn offered(daemon: &Daemon) -> Capabilities {
    let launching = daemon.launching.lock().unwrap().clone();
    let projects = crate::projects::all(daemon)
        .into_iter()
        .map(|project| {
            let running = daemon
                .read(|store| store.live_children(&project.name))
                // A store that cannot say takes nothing.
                .unwrap_or(usize::MAX)
                .saturating_add(launching.get(&project.name).copied().unwrap_or(0));
            let slots = usize::from(project.max_children).saturating_sub(running);
            Offered {
                name: project.name,
                slots: u32::try_from(slots).unwrap_or(u32::MAX),
            }
        })
        .collect();
    let agents = flottille_core::provider::Settings::load(&daemon.paths)
        .map(|settings| {
            crate::providers::checks(&daemon.paths, &settings, crate::providers::Version::Skip)
                .into_iter()
                .filter(|check| {
                    (check.program.is_some() || check.overridden.is_some())
                        && check.ready()
                        && (check.login_present || check.api_key.is_some())
                })
                .map(|check| check.provider.name.to_owned())
                .collect()
        })
        .unwrap_or_default();
    Capabilities { projects, agents }
}

/// This machine's live root sessions, light (`docs/remote.md`, "One list of every machine"):
/// each one's id, title, project, state and last exchange, and the session of the agent that
/// leads it here; never its conversation. Those of the latest exchange when there are more than
/// a list holds. Or why the agents could not be read: an empty list is no answer of a store that
/// failed, since the machines that follow this list would drop every session they keep of it.
pub(crate) fn try_sessions_of(
    daemon: &Daemon,
) -> flottille_core::Result<flottille_link::SessionList> {
    Ok(sessions_among(daemon, crate::projects::usable_names(daemon).as_ref())?.0)
}

/// [`try_sessions_of`], of the projects `projects` (all of them when the files could not be read).
/// The live agents are read, the whole history only when a live agent's parent or pilot ended,
/// and the launches of the sessions in one query. With the title each is shown with here.
fn sessions_among(
    daemon: &Daemon,
    projects: Option<&HashSet<String>>,
) -> flottille_core::Result<(flottille_link::SessionList, HashMap<String, String>)> {
    use flottille_core::agent::AgentState;
    let mut live = daemon.read(|store| store.live_agents())?;
    // A bot's helpers are no session: no machine lists them.
    crate::bots::without_bot_children(daemon, &mut live);
    let ids: HashSet<&str> = live.iter().map(|agent| agent.id.as_str()).collect();
    let ended_above = live.iter().any(|agent| {
        agent
            .parent_here()
            .is_some_and(|parent| !ids.contains(parent))
            || agent
                .launched_by
                .as_deref()
                .filter(|pilot| agent.led && !crate::across::is_stand_in(pilot))
                .is_some_and(|pilot| !ids.contains(pilot))
    });
    drop(ids);
    let agents = if ended_above {
        let mut agents = daemon.read(|store| store.agents())?;
        crate::bots::without_bot_children(daemon, &mut agents);
        agents
    } else {
        live
    };
    let parents: HashMap<&str, Option<&str>> = agents
        .iter()
        .map(|agent| (agent.id.as_str(), agent.parent_here()))
        .collect();
    fn root<'a>(parents: &HashMap<&'a str, Option<&'a str>>, mut id: &'a str) -> &'a str {
        while let Some(Some(parent)) = parents.get(id) {
            id = parent;
        }
        id
    }
    let root_of = |id: &str| root(&parents, id).to_owned();
    // The trees where a turn runs, by their root.
    let busy: HashSet<String> = agents
        .iter()
        .filter(|agent| matches!(agent.state, AgentState::Working | AgentState::Starting))
        .map(|agent| root_of(&agent.id))
        .collect();
    // The trees a request held for the user waits in, by their root: a launch held for the user
    // among them, as the session's own window says it (`needs_user`), and those whose agent asked
    // for a vault entry, as the window counts them.
    let mut held: HashSet<String> = daemon
        .read(|store| store.pending_requests(flottille_core::approval::USER))
        .unwrap_or_default()
        .iter()
        .map(|request| root_of(&request.agent))
        .collect();
    held.extend(
        daemon
            .read(crate::vault::asking)
            .unwrap_or_default()
            .iter()
            .map(|agent| root_of(agent)),
    );
    // Only the projects this machine's own window shows, those whose file can be used: a session
    // of a project whose file is gone or has a typo is shown by no window here, and the machine
    // it is listed on could not act on it. It is listed again once the file is back. A folder
    // that cannot be read says nothing of any project: then none is left out.
    let roots: Vec<&flottille_core::agent::Agent> = agents
        .iter()
        .filter(|agent| {
            agent.parent_here().is_none()
                && !agent.state.is_final()
                && projects.is_none_or(|known| known.contains(&agent.project))
        })
        .collect();
    // A child an agent of another machine launched here is that agent's, no session to list.
    let children = remote_children(daemon, &roots)?;
    let titles = crate::titles::shown(daemon, roots.iter().copied())?;
    let mut sessions: Vec<flottille_link::LightSession> = roots
        .into_iter()
        .filter(|agent| !children.contains(&agent.id))
        .map(|agent| {
            let title = agent
                .title
                .as_ref()
                .or_else(|| titles.get(&agent.id))
                .map_or("", String::as_str);
            let busy = busy.contains(&agent.id);
            // A question to its pilot is the pilot's to answer, not the user's.
            let state = if crate::tree::asks_the_user(daemon, agent) || held.contains(&agent.id) {
                "needs you"
            } else if busy {
                "running"
            } else {
                "idle"
            };
            flottille_link::LightSession {
                id: agent.id.clone(),
                // The title it was launched with too, by which the agents of another machine name
                // it: how it is shown there, its ghost says (`with_ghosts`).
                title: shown_text(title, flottille_link::TITLE_LIMIT),
                project: agent.project.clone(),
                state: state.to_owned(),
                exchanged_at: agent.exchanged_at.unwrap_or(agent.created_at),
                created_at: agent.created_at,
                pilot: agent
                    .launched_by
                    .as_deref()
                    .filter(|_| agent.led)
                    // A pilot of another machine is no session of this one's list.
                    .filter(|pilot| !crate::across::is_stand_in(pilot))
                    .filter(|pilot| parents.contains_key(pilot))
                    .map(root_of),
            }
        })
        .collect();
    sessions.sort_by(|a, b| b.exchanged_at.cmp(&a.exchanged_at).then(a.id.cmp(&b.id)));
    sessions.truncate(flottille_link::MOST_SESSIONS);
    Ok((flottille_link::SessionList { sessions }, titles))
}

/// Those of `roots` an agent of another machine launched here as its child, as
/// `across::remote_child` says it of one: their launches read in one query.
fn remote_children(
    daemon: &Daemon,
    roots: &[&flottille_core::agent::Agent],
) -> flottille_core::Result<HashSet<String>> {
    let ids: Vec<String> = roots.iter().map(|agent| agent.id.clone()).collect();
    let launches = daemon.read(|store| {
        store.launches(
            "in",
            None,
            flottille_core::store::LaunchFilter::Agents(&ids),
        )
    })?;
    // A refused launch started nothing, as `across::remote_child` reads one agent's.
    let launches = launches
        .into_iter()
        .filter(|launch| launch.state != "refused")
        .collect();
    Ok(first_launches(launches)
        .into_iter()
        .filter(|(_, launch)| launch.kind == "child")
        .map(|(agent, _)| agent)
        .collect())
}

/// The first of `launches` of each agent, as a launch of one agent alone reads it.
fn first_launches(
    launches: Vec<flottille_core::store::Launch>,
) -> HashMap<String, flottille_core::store::Launch> {
    let mut first = HashMap::new();
    for launch in launches {
        if let Some(agent) = launch.agent.clone() {
            first.entry(agent).or_insert(launch);
        }
    }
    first
}

/// The most subscriptions a listed session carries of its tree, the first as `subscription.list`
/// gives them: a tree follows one thing per session it leads, pull request or run it waits for, a
/// few dozens for a busy pilot, and a list of [`flottille_link::MOST_SESSIONS`] stays bounded.
const MOST_FOLLOWED: usize = 100;

/// Each session of another machine's list with what its ghost holds of its line and of what its
/// tree follows (`line`, `subscriptions`, `sub_agents`), as that machine's `agent.list` and
/// `subscription.list` say them: its row there says its place, its subject, its runs, whom it
/// waits on (`blocked`), its usage limit (`quota`), the last run it followed that ended (`run`) and whether the user keeps
/// it open (`pinned`) from them, as a row of this machine does from its own (`docs/remote.md`, "Machines are one"). Only the
/// fields the window reads are carried: who leads it there (a stand-in of this machine's pilot)
/// stays the list's to say. Of its tree, only the sub-agents that follow something, and those
/// between them and it, so that the window finds whose each subscription is. `shown_title` is the
/// title its machine shows it with, when it is not the one listed. One with no ghost yet has none.
fn with_ghosts(sessions: &mut [Value], views: &[(String, Value)]) {
    for session in sessions {
        let Some(id) = session["id"].as_str().map(str::to_owned) else {
            continue;
        };
        let Some((_, view)) = views.iter().find(|(ghost, _)| *ghost == id) else {
            continue;
        };
        let tree = || {
            let entries = view["tree"].as_array().into_iter().flatten();
            entries.map(|entry| &entry["agent"])
        };
        let Some(line) = tree().find(|agent| agent["id"] == id.as_str()) else {
            continue;
        };
        let subscriptions: Vec<Value> = view["subscriptions"]
            .as_array()
            .into_iter()
            .flatten()
            .take(MOST_FOLLOWED)
            .map(|subscription| {
                only(
                    subscription,
                    &[
                        "agent",
                        "source",
                        "target",
                        "events",
                        "expires_at",
                        "paused",
                    ],
                )
            })
            .collect();
        let parents: HashMap<&str, &str> = tree()
            .filter_map(|agent| Some((agent["id"].as_str()?, agent["parent"].as_str()?)))
            .collect();
        let mut sub_agents = BTreeMap::new();
        for subscription in &subscriptions {
            let mut agent = subscription["agent"].as_str().unwrap_or_default();
            while let Some(parent) = parents.get(agent) {
                if sub_agents.insert(agent.to_owned(), *parent).is_some() {
                    break;
                }
                agent = parent;
            }
        }
        session["line"] = only(
            line,
            &[
                "id",
                "bot",
                "workspace",
                "runs_on",
                "subject",
                "blocked",
                "run",
                "browsers",
                "pinned",
                "quota",
                "places",
            ],
        );
        // How its machine titles it, unless it was named since the ghost was read.
        if line["title"] == session["title"] {
            shown_as(session, line["shown_title"].as_str());
        }
        session["sub_agents"] = sub_agents
            .into_iter()
            .map(|(id, parent)| json!({"id": id, "parent": parent}))
            .collect();
        session["subscriptions"] = subscriptions.into();
    }
}

/// Says beside the title a session is listed with the one its machine shows it with, when it is
/// another: a session an agent there launched is listed with its launch's.
fn shown_as(session: &mut Value, shown: Option<&str>) {
    let Some(shown) = shown.filter(|shown| !shown.is_empty()) else {
        return;
    };
    let shown = shown_text(shown, flottille_link::TITLE_LIMIT);
    if session["title"] != shown.as_str() {
        session["shown_title"] = shown.into();
    }
}

/// The fields `fields` of `value`, alone.
fn only(value: &Value, fields: &[&str]) -> Value {
    fields
        .iter()
        .map(|field| ((*field).to_owned(), value[*field].clone()))
        .collect::<serde_json::Map<_, _>>()
        .into()
}

/// Whether a test holds a bot's launch or call before it is sent, as one sent just as both
/// machines dial again: in a test build, while the file `FLOTTILLE_TEST_HELD_BOT_SEND_FILE` names
/// exists. Said once in the log.
fn holding_bot_send() -> bool {
    static SAID: std::sync::Once = std::sync::Once::new();
    let held = cfg!(debug_assertions)
        && std::env::var_os("FLOTTILLE_TEST_HELD_BOT_SEND_FILE")
            .is_some_and(|file| std::path::Path::new(&file).exists());
    if held {
        SAID.call_once(|| eprintln!("flottille daemon: holds a bot's send"));
    }
    held
}

/// Whether `message` is a launch or a call of one of this machine's bots: it carries the bot's
/// scope.
fn from_bot(message: &Message) -> bool {
    match message {
        Message::Machine(MachineMessage::Launch(launch)) => launch.bot.is_some(),
        Message::Machine(MachineMessage::Call(call)) => call.bot.is_some(),
        _ => false,
    }
}

/// Whether a test holds back this machine's own offers of its bots (`keep_offering`), so that
/// only the list sent before a bot's launch or call reaches the others: in a test build, while
/// `FLOTTILLE_TEST_HOLD_BOTS_OFFER` is set.
fn holding_bots_offer() -> bool {
    cfg!(debug_assertions) && std::env::var_os("FLOTTILLE_TEST_HOLD_BOTS_OFFER").is_some()
}

/// This machine's bots, light, as the machines it links to show them; `None` when the store cannot
/// be read, which says nothing of them.
pub(crate) fn bots_of(daemon: &Daemon) -> Option<flottille_link::BotList> {
    let bots = daemon.read(|store| store.bots()).ok()?;
    Some(flottille_link::BotList {
        bots: bots
            .iter()
            .map(|bot| flottille_link::LightBot {
                id: bot.id.clone(),
                name: bot.name.clone(),
                look: serde_json::to_string(
                    &bot.look
                        .clone()
                        .with_style(flottille_core::bot::FaceStyle::default()),
                )
                .unwrap_or_default(),
                state: crate::bots::state(daemon, &bot.id).as_str().to_owned(),
                home_of_before: crate::bots::said_to_before(daemon, &bot.scope),
                mode: bot.mode.as_str().to_owned(),
                default: bot.default,
                show_work: bot.show_work,
            })
            .take(flottille_link::MOST_BOTS)
            .collect(),
    })
}

/// What the faces of this machine's bots have beside what `bots_of` says of their look; `None` when
/// the store cannot be read.
fn looks_of(daemon: &Daemon) -> Option<flottille_link::LookList> {
    let bots = daemon.read(|store| store.bots()).ok()?;
    Some(flottille_link::LookList {
        looks: bots
            .iter()
            .take(flottille_link::MOST_BOTS)
            .map(|bot| (bot, bot.look.style()))
            .filter(|(_, style)| *style != flottille_core::bot::FaceStyle::default())
            .map(|(bot, style)| flottille_link::LightLook {
                bot: bot.id.clone(),
                wears: serde_json::to_string(&style).unwrap_or_default(),
            })
            .collect(),
    })
}

/// What the face of each of this machine's bots shows, as its daemon says it (`bot.list`'s
/// `expression`); `None` when the store cannot be read.
pub(crate) fn faces_of(daemon: &Daemon) -> Option<flottille_link::FaceList> {
    daemon.read(|store| store.bots()).ok()?;
    Some(flottille_link::FaceList {
        faces: crate::bots::faces(daemon)
            .into_iter()
            .map(|(bot, face)| flottille_link::LightFace {
                quota: Some(crate::bots::quota(daemon, &bot))
                    .filter(Value::is_object)
                    .map(|quota| quota.to_string()),
                bot,
                expression: face.expression.to_owned(),
                unread_since: face.unread_since,
                last: face.last.map(|last| flottille_link::LightLast {
                    // What is not shown as it is would have the whole list refused.
                    text: (last.text.chars())
                        .filter(|c| !c.is_control() && !flottille_protocol::hidden::invisible(*c))
                        .collect(),
                    at: last.at,
                }),
            })
            .take(flottille_link::MOST_BOTS)
            .collect(),
    })
}

/// What each of this machine's bots is to the user's other bots, as the machines it links to keep
/// it; `None` when the store cannot be read.
fn cards_of(daemon: &Daemon) -> Option<flottille_link::CardList> {
    let bots = daemon.read(|store| store.bots()).ok()?;
    Some(flottille_link::CardList {
        cards: bots
            .iter()
            .map(crate::bot_talk::card)
            .take(flottille_link::MOST_BOTS)
            .collect(),
    })
}

/// A bot of another machine as that machine last listed it.
pub(crate) struct BotElsewhere {
    /// Its machine's key, as hex, and name.
    pub machine: String,
    pub name: String,
    pub linked: bool,
    pub bot: flottille_link::LightBot,
    /// `None` from a machine of before, which says none.
    pub card: Option<flottille_link::LightCard>,
}

/// The bots of the user's other machines, each with its card, for this machine's bots
/// (`docs/bots.md`, "Bots between them").
pub(crate) fn bots_and_cards_elsewhere(daemon: &Daemon) -> Vec<BotElsewhere> {
    let Ok(remote) = remote_of(daemon) else {
        return Vec::new();
    };
    let peers = remote.peers().machines;
    daemon
        .read(|store| store.machine_sessions())
        .unwrap_or_default()
        .into_iter()
        .filter(|(machine, ..)| peers.iter().any(|peer| hex_of(&peer.key) == *machine))
        .flat_map(|(machine, name, list, _)| {
            let linked = remote.linked_now(&machine);
            let bots: Vec<flottille_link::LightBot> =
                serde_json::from_value(list["bots"].clone()).unwrap_or_default();
            let cards: Vec<flottille_link::LightCard> =
                serde_json::from_value(list["cards"].clone()).unwrap_or_default();
            bots.into_iter()
                .map(|bot| BotElsewhere {
                    machine: machine.clone(),
                    name: name.clone(),
                    linked,
                    card: cards.iter().find(|card| card.bot == bot.id).cloned(),
                    bot,
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The user's other machines that say what their bots listen to, each by its key as hex and its
/// name: one of before says nothing, and is sent nothing.
pub(crate) fn listens_elsewhere(
    daemon: &Daemon,
) -> Vec<(String, String, flottille_link::ListenList)> {
    let Ok(remote) = remote_of(daemon) else {
        return Vec::new();
    };
    let peers = remote.peers().machines;
    daemon
        .read(|store| store.machine_sessions())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(machine, _, list, _)| {
            let peer = peers.iter().find(|peer| hex_of(&peer.key) == machine)?;
            let listens = serde_json::from_value(list["listens"].clone()).ok()?;
            Some((machine, peer.name.clone(), listens))
        })
        .collect()
}

/// What another machine said, with its name.
type OnMachine<T> = (String, T);

/// The routines the user's other machines hold for the bot `bot` of this one, each with the name of
/// its machine: the next runs, and those with none.
pub(crate) fn routines_elsewhere(
    daemon: &Daemon,
    bot: &str,
) -> (
    Vec<OnMachine<flottille_link::ComingRun>>,
    Vec<OnMachine<flottille_link::RestingRoutine>>,
) {
    let (mut runs, mut resting) = (Vec::new(), Vec::new());
    let Ok(remote) = remote_of(daemon) else {
        return (runs, resting);
    };
    let own = remote.own_key();
    let peers = remote.peers().machines;
    let kept = daemon
        .read(|store| store.machine_sessions())
        .unwrap_or_default();
    for (machine, _, list, _) in kept {
        let Some(peer) = peers.iter().find(|peer| hex_of(&peer.key) == machine) else {
            continue;
        };
        let said: flottille_link::ComingList =
            serde_json::from_value(list["coming"].clone()).unwrap_or_default();
        let of_bot = |owner: &str, on: &str| owner == bot && on == own;
        let named = said.runs.into_iter().map(|run| (peer.name.clone(), run));
        runs.extend(named.filter(|(_, run)| of_bot(&run.bot, &run.machine)));
        let said: flottille_link::RestingList =
            serde_json::from_value(list["resting"].clone()).unwrap_or_default();
        let named = said
            .routines
            .into_iter()
            .map(|one| (peer.name.clone(), one));
        resting.extend(named.filter(|(_, one)| of_bot(&one.bot, &one.machine)));
    }
    (runs, resting)
}

/// What this machine says of itself to those linked to it may have changed: it is looked at now.
pub(crate) fn offer_again(daemon: &Daemon) {
    if let Ok(remote) = remote_of(daemon) {
        remote.offer_now.notify_one();
    }
}

/// Forgets what the machine of key `machine` said that depends on its build, as a link to it is
/// made: its bots' faces and what it takes. One of this build says them again now.
fn forget_said(daemon: &Daemon, machine: &str) {
    let kept = daemon
        .read(|store| store.machine_sessions())
        .unwrap_or_default()
        .into_iter()
        .find(|(kept, ..)| kept == machine);
    let Some((_, name, list, _)) = kept else {
        return;
    };
    for part in ["faces", "takes"] {
        if !list[part].is_null() {
            let _ = daemon.write(|store| {
                store.keep_machine_part(machine, &name, part, &Value::Null, now())?;
                Ok(((), None::<flottille_core::protocol::Event>))
            });
        }
    }
}

/// Whether the machine of key `machine` said it takes `what`, linked or since it was last: not one
/// of before, nor one that said nothing yet.
pub(crate) fn takes(daemon: &Daemon, machine: &str, what: &str) -> bool {
    daemon
        .read(|store| store.machine_sessions())
        .unwrap_or_default()
        .iter()
        .find(|(kept, ..)| kept == machine)
        .and_then(|(_, _, list, _)| list["takes"].as_array())
        .is_some_and(|takes| takes.iter().any(|taken| taken == what))
}

/// The bots of this machine a session they lead on another machine works for, as that machine's
/// lists last said it, read once for them all: one of its sessions `running` (its tree works, its
/// own agent or a sub-agent), whose pilot is the bot on this machine. A machine not linked says
/// nothing of it.
pub(crate) fn led_running_elsewhere(daemon: &Daemon) -> HashSet<String> {
    let Ok(remote) = remote_of(daemon) else {
        return HashSet::new();
    };
    let Some(this) = crate::across::own_name(daemon) else {
        return HashSet::new();
    };
    let peers = remote.peers().machines;
    let mut working = HashSet::new();
    for (machine, _, list, _) in daemon
        .read(|store| store.machine_sessions())
        .unwrap_or_default()
    {
        if !peers.iter().any(|peer| hex_of(&peer.key) == machine) || !remote.linked_now(&machine) {
            continue;
        }
        let sessions: Vec<flottille_link::LightSession> =
            serde_json::from_value(list["sessions"].clone()).unwrap_or_default();
        let pilots: Vec<flottille_link::LightPilot> =
            serde_json::from_value(list["pilots"].clone()).unwrap_or_default();
        working.extend(
            pilots
                .into_iter()
                .filter(|pilot| pilot.machine == this)
                .filter(|pilot| {
                    sessions
                        .iter()
                        .any(|session| session.id == pilot.session && session.state == "running")
                })
                .map(|pilot| pilot.pilot),
        );
    }
    working
}

/// The bots other machines listed, as `bot.list` shows them: each with its machine's name, and
/// `offline` while that machine is not linked. What waits for it waits there.
/// The bot of another machine a caller stood in for here (`<id>@<machine's key>`) is, by its name
/// and its machine's name, as that machine's list says it: `None` for any other caller.
pub(crate) fn bot_stood_in(daemon: &Daemon, stand_in: &str) -> Option<(String, String)> {
    let (id, key) = stand_in.split_once('@')?;
    let kept = daemon.read(|store| store.machine_sessions()).ok()?;
    let (_, machine, list, _) = kept.into_iter().find(|(machine, ..)| machine == key)?;
    let listed: Vec<flottille_link::LightBot> =
        serde_json::from_value(list["bots"].clone()).unwrap_or_default();
    listed
        .into_iter()
        .find(|bot| bot.id == id)
        .map(|bot| (bot.name, machine))
}

/// The id of the bot that was made, changed or removed between the lists `before` and `now` of
/// one machine, when it is one bot.
fn one_bot_changed(
    before: &[flottille_link::LightBot],
    now: &[flottille_link::LightBot],
) -> Option<String> {
    let gone = before
        .iter()
        .filter(|was| !now.iter().any(|bot| bot.id == was.id));
    let mut changed = now.iter().filter(|bot| !before.contains(bot)).chain(gone);
    let one = changed.next()?;
    changed.next().is_none().then(|| one.id.clone())
}

pub(crate) fn bots_elsewhere(daemon: &Daemon) -> Vec<Value> {
    let Ok(remote) = remote_of(daemon) else {
        return Vec::new();
    };
    let peers = remote.peers().machines;
    let kept = daemon
        .read(|store| store.machine_sessions())
        .unwrap_or_default();
    let mut bots = Vec::new();
    for (machine, name, list, _) in kept {
        if !peers.iter().any(|peer| hex_of(&peer.key) == machine) {
            continue;
        }
        let linked = remote.linked_now(&machine);
        let listed: Vec<flottille_link::LightBot> =
            serde_json::from_value(list["bots"].clone()).unwrap_or_default();
        let faces: Vec<flottille_link::LightFace> =
            serde_json::from_value(list["faces"].clone()).unwrap_or_default();
        let looks: Vec<flottille_link::LightLook> =
            serde_json::from_value(list["looks"].clone()).unwrap_or_default();
        for bot in listed {
            let mut look: Value = serde_json::from_str(&bot.look).unwrap_or_default();
            // What its face wears came apart, but for a machine of before, whose faces wear nothing.
            if let Some(face) = look.get_mut("face").and_then(Value::as_object_mut)
                && let Some(worn) = looks.iter().find(|look| look.bot == bot.id)
                && let Ok(Value::Object(wears)) = serde_json::from_str(&worn.wears)
            {
                for (key, value) in wears {
                    face.entry(key).or_insert(value);
                }
            }
            // Null for a look of a machine of after, which this one does not know.
            let appearance = serde_json::from_value::<flottille_core::bot::Look>(look.clone())
                .map_or(Value::Null, |look| look.appearance());
            let state = if linked {
                bot.state.as_str()
            } else {
                "offline"
            };
            // What its machine says its face shows; offline while it is off. A machine of before
            // says none: a client gives its face by its state and what its bell counts of it.
            let face = faces.iter().find(|face| linked && face.bot == bot.id);
            let expression = match linked {
                true => face.map_or(Value::Null, |face| face.expression.as_str().into()),
                false => "offline".into(),
            };
            bots.push(json!({
                "id": bot.id,
                "name": bot.name,
                "look": look,
                "appearance": appearance,
                "state": state,
                "expression": expression,
                "unread_since": face.and_then(|face| face.unread_since),
                // What it said is as true while its machine is off.
                "last": (faces.iter())
                    .find(|face| face.bot == bot.id)
                    .and_then(|face| face.last.as_ref()),
                "quota": face
                    .and_then(|face| serde_json::from_str(face.quota.as_deref()?).ok())
                    .unwrap_or(Value::Null),
                "mode": bot.mode,
                "machine": name,
                "default": bot.default,
                "show_work": bot.show_work,
            }));
        }
    }
    bots
}

/// The pilots of another machine of the led sessions of `list`, this machine's: each session led by
/// an agent of another machine stood in for here, as `agent.list` says it (`launched_from`), by
/// that machine's name and the agent's id there. Its window draws such a session under its pilot,
/// and every other machine's does from this (`docs/remote.md`, "One list of every machine").
pub(crate) fn pilots_of(
    daemon: &Daemon,
    list: &flottille_link::SessionList,
) -> flottille_link::PilotList {
    // The sessions and their launches read in one query each, not one of each per session.
    let ids: Vec<String> = list
        .sessions
        .iter()
        .map(|session| session.id.clone())
        .collect();
    let (agents, launches) = daemon
        .read(|store| {
            Ok((
                store.agents_of(&ids)?,
                store.launches(
                    "in",
                    None,
                    flottille_core::store::LaunchFilter::Agents(&ids),
                )?,
            ))
        })
        .unwrap_or_default();
    let agents: HashMap<String, flottille_core::agent::Agent> = agents
        .into_iter()
        .map(|agent| (agent.id.clone(), agent))
        .collect();
    let launches = first_launches(launches);
    let pilots = list
        .sessions
        .iter()
        .filter_map(|session| {
            let agent = agents.get(&session.id)?;
            let stand_in = agent.launched_by.as_deref().filter(|_| agent.led)?;
            // As `launches::launched_from` says it of one agent.
            let launch = launches.get(&agent.id)?;
            let (caller, machine, kind) = (
                launch.caller.clone(),
                launch.asked["from"]
                    .as_str()
                    .unwrap_or("another machine")
                    .to_owned(),
                launch.kind.clone(),
            );
            // Still led, by that agent: a session detached is the user's, under no row.
            (kind == "led" && stand_in.split_once('@').map(|(id, _)| id) == Some(caller.as_str()))
                .then_some(flottille_link::LightPilot {
                    session: session.id.clone(),
                    machine,
                    pilot: caller,
                })
        })
        // What would make the other machine refuse the list is not sent: that session stays a
        // root there.
        .filter(|pilot| {
            flottille_link::PilotList {
                pilots: vec![pilot.clone()],
            }
            .check()
            .is_ok()
        })
        .collect();
    flottille_link::PilotList { pilots }
}

/// What this machine's routines hold for the user (#1893): the sessions of `list` that are
/// routines' runs the user did not write to, and each project's runs under way and results not
/// opened, as `routine.list` says them to a window of this machine.
pub(crate) fn routines_of(
    daemon: &Daemon,
    list: &flottille_link::SessionList,
) -> flottille_link::RoutineList {
    let ids: Vec<String> = list
        .sessions
        .iter()
        .map(|session| session.id.clone())
        .collect();
    let sessions = daemon
        .read(|store| store.agents_of(&ids))
        .unwrap_or_default()
        .into_iter()
        .filter(|agent| agent.routine.is_some())
        .map(|agent| agent.id)
        .collect();
    let projects = crate::routines::waiting(daemon)
        .into_iter()
        .map(|(name, waiting)| flottille_link::LightRoutines {
            name,
            running: waiting.running,
            results: waiting.results,
        })
        .collect();
    let list = flottille_link::RoutineList { sessions, projects };
    // A list the other machine would refuse is not sent: its runs stay rows there.
    match list.check() {
        Ok(()) => list,
        Err(_) => flottille_link::RoutineList::default(),
    }
}

/// Says on each session of a list whether it is a routine's run the user did not write to
/// (`routine`), which no window makes a row of their sessions.
fn with_runs(sessions: &mut [Value], runs: &[String]) {
    for session in sessions {
        let run = session["id"]
            .as_str()
            .is_some_and(|id| runs.iter().any(|run| run == id));
        session["routine"] = json!(run);
    }
}

/// Says beside each session of the list of the machine `name` its pilot of another machine, as
/// that machine said it (`pilot_elsewhere`, `{machine, agent}`, or `null`): a pilot is said only
/// of a session of that same list, and only on a member machine other than `name`. Where it
/// draws the row is the window's to judge.
fn with_pilots(
    sessions: &mut [Value],
    pilots: &[flottille_link::LightPilot],
    name: &str,
    members: &[String],
) {
    for session in sessions {
        let pilot = pilots
            .iter()
            .find(|pilot| session["id"].as_str() == Some(pilot.session.as_str()))
            .filter(|pilot| pilot.machine != name && members.contains(&pilot.machine))
            .map(|pilot| json!({"machine": pilot.machine, "agent": pilot.pilot}));
        session["pilot_elsewhere"] = pilot.unwrap_or(Value::Null);
    }
}

/// This machine's projects as a list shows them: each one's name and the remotes of its
/// repositories, normalised, so that another machine can tell it holds the same project
/// (`docs/remote.md`, "One list of every machine"). A repository with no remote says nothing, and
/// its project then matches none. It runs `git remote get-url` for each repository whose address
/// is not kept: called on a blocking thread.
fn projects_of(
    projects: Vec<flottille_core::project::Project>,
    addresses: &Addresses,
) -> flottille_link::ProjectList {
    let mut kept = addresses.kept.lock().unwrap();
    let mut asked = HashMap::new();
    let mut projects: Vec<flottille_link::LightProject> = projects
        .into_iter()
        .map(|project| {
            let remotes: Vec<Option<String>> = project
                .repositories
                .iter()
                .map(|repository| {
                    let folder = match repository.path.as_str() {
                        "." => project.folder.clone(),
                        path => project.folder.join(path),
                    };
                    let key = (git_config_stamp(&folder), repository.remote.clone(), folder);
                    let address = match kept.remove(&key).or_else(|| asked.get(&key).cloned()) {
                        Some(address) => address,
                        None => {
                            addresses
                                .asked
                                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            repository_url(&key.2, &key.1)
                        }
                    };
                    asked.insert(key, address.clone());
                    address
                })
                .collect();
            flottille_link::LightProject {
                name: shown_text(&project.name, 64),
                remotes: flottille_core::remote_key::project_key(
                    remotes.iter().map(Option::as_deref),
                )
                .unwrap_or_default(),
            }
        })
        .collect();
    // Only the repositories asked now are kept: a project removed or changed leaves its own.
    *kept = asked;
    projects.sort_by(|a, b| a.name.cmp(&b.name));
    projects.truncate(flottille_link::MOST_PROJECTS);
    flottille_link::ProjectList { projects }
}

/// The projects of `list` with their remotes as this machine compares and shows them, this
/// machine's and another's alike (`remote_key::folded`). What is told to another machine is not:
/// one of before compares what it is told as it is.
fn compared(mut list: flottille_link::ProjectList) -> flottille_link::ProjectList {
    for project in &mut list.projects {
        project.remotes = flottille_core::remote_key::folded(std::mem::take(&mut project.remotes));
    }
    list
}

/// The addresses of the projects' repositories as `git remote get-url` last said them (#1742): a
/// list asked every few seconds spawns no git while no project, and no repository's remotes,
/// changed.
#[derive(Default)]
struct Addresses {
    /// Each repository's address, by what asks it.
    kept: Mutex<HashMap<Asked, Option<String>>>,
    /// How many times git was asked.
    asked: std::sync::atomic::AtomicUsize,
}

/// A repository's address as git is asked it: the stamp of the file the repository keeps its
/// remotes in, the remote's name and the repository's folder.
type Asked = (Option<Stamp>, String, PathBuf);

/// The stamp of the file the repository in `folder` keeps its remotes in: its `.git/config`; for a
/// `.git` file (a worktree, a submodule), the `config` of the folder its `gitdir:` leads to, or of
/// that folder's `commondir` (a worktree's main repository), else the `.git` file's own.
fn git_config_stamp(folder: &Path) -> Option<Stamp> {
    let git = folder.join(".git");
    if git.is_dir() {
        return stamp(&git.join("config"));
    }
    let gitdir = std::fs::read_to_string(&git)
        .ok()
        .and_then(|text| Some(folder.join(text.strip_prefix("gitdir:")?.trim())));
    let Some(gitdir) = gitdir else {
        return stamp(&git);
    };
    let common = match std::fs::read_to_string(gitdir.join("commondir")) {
        Ok(common) => gitdir.join(common.trim()),
        Err(_) => gitdir,
    };
    stamp(&common.join("config"))
}

/// The address the remote `remote` of the repository in `folder` leads to, when it has one; never
/// read for a folder that is not its own repository (git would answer for the one around it).
fn repository_url(folder: &Path, remote: &str) -> Option<String> {
    if !folder.join(".git").exists() {
        return None;
    }
    let output = crate::git::blocking(
        crate::git::own(),
        folder,
        &["remote", "get-url", "--end-of-options", remote],
    )
    .and_then(|mut git| crate::children::spawn_std(&mut git))
    .and_then(std::process::Child::wait_with_output)
    .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// `text` as another machine may show it: its first `most` characters, without a control
/// character.
fn shown_text(text: &str, most: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(most)
        .collect()
}

/// The first wait before an offer the other machine did not take is sent again; it doubles up to
/// `OFFER_RETRY_MOST`.
const OFFER_RETRY: Duration = Duration::from_secs(1);
const OFFER_RETRY_MOST: Duration = Duration::from_secs(60);

/// Sends a machine what this one offers (or its list of sessions) when the link is made, then
/// each time it changes, in order, until the link ends, as the message `message` makes. One it
/// did not take is sent again, waiting longer each time.
///
/// `older` names the machine, and what it does not take, when the message is one a machine of
/// before does not know: its refusal of the kind (`UNKNOWN_MESSAGE`) is said once, as that machine
/// running an older Flottille, and ends the offer on this link, rather than being sent again for
/// ever. The link and the other messages go on.
async fn offer<T: Clone>(
    link: Link,
    mut offered: tokio::sync::watch::Receiver<Option<T>>,
    message: fn(T) -> MachineMessage,
    older: Option<(String, &'static str)>,
) {
    let mut wait = OFFER_RETRY;
    loop {
        let offers = offered.borrow_and_update().clone();
        let mut again = None;
        if let Some(offers) = offers {
            let sent = link.send(&Message::Machine(message(offers))).await;
            match sent {
                Ok(_) => wait = OFFER_RETRY,
                Err(flottille_link::LinkError::Declined { reason, .. })
                    if older.is_some() && reason == flottille_link::UNKNOWN_MESSAGE =>
                {
                    let (name, what) = older.unwrap_or_default();
                    eprintln!(
                        "flottille daemon: {name} runs an older Flottille, which does not take \
                         {what} until it is updated (flottille update)"
                    );
                    return;
                }
                Err(_) => {
                    again = Some(wait);
                    wait = (wait * 2).min(OFFER_RETRY_MOST);
                }
            }
        }
        let retry = async {
            match again {
                Some(wait) => tokio::time::sleep(wait).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            changed = offered.changed() => if changed.is_err() { return },
            _ = link.closed() => return,
            _ = retry => {}
        }
    }
}

/// The machines that dial this one: kept when trusted, refused otherwise.
async fn accept(remote: Arc<Remote>) {
    // A test makes both machines take a link they are dialled on late, so that they dial each
    // other at once: in a test build only.
    let late = cfg!(debug_assertions)
        .then(|| std::env::var("FLOTTILLE_TEST_LINK_ACCEPT_DELAY_MS").ok())
        .flatten()
        .and_then(|text| text.parse().ok())
        .map(Duration::from_millis);
    while let Some(accepting) = remote.endpoint.accept().await {
        let key = accepting.peer();
        // A key the list kept does not trust is refused now, whatever comes: a machine the next
        // list adds dials again. Only one it trusts waits, so that no one piles up waiting links.
        if remote.trusted(&key).is_none() {
            remote.say_refused(&key);
            accepting.refuse(NOT_TRUSTED);
            continue;
        }
        let remote = remote.clone();
        tokio::spawn(async move {
            // Judged by the hub's list, not by the one kept, while one is on its way: one link of
            // a key waits at most.
            if remote.holding() {
                let Some(_waiting) = Waiting::of(&remote, &key) else {
                    accepting.refuse(WAITS_ALREADY);
                    return;
                };
                remote.hub_heard().await;
            }
            let Some(peer) = remote.trusted(&key) else {
                remote.say_refused(&key);
                accepting.refuse(NOT_TRUSTED);
                return;
            };
            let traffic = accepting.traffic();
            match accepting.handshake(&remote.hello, &peer.name).await {
                Ok(link) if traffic == Traffic::Machine => {
                    if let Some(late) = late {
                        tokio::time::sleep(late).await;
                    }
                    remote.linked(link, peer.name, false)
                }
                Ok(link) => serve_clients(remote, link, peer.name).await,
                Err(error) => remote.failed(*key.as_bytes(), &peer.name, &error),
            }
        });
    }
}

/// Why a second link of a machine whose first one waits for the hub's list is refused.
const WAITS_ALREADY: &str = "a link from this machine waits already for the hub's list";

/// A key whose link waits for the hub's list, until the link is judged.
struct Waiting<'a> {
    remote: &'a Remote,
    key: [u8; 32],
}

impl<'a> Waiting<'a> {
    /// `None` when a link of `key` waits already.
    fn of(remote: &'a Remote, key: &PublicKey) -> Option<Waiting<'a>> {
        let key = *key.as_bytes();
        let first = remote.waiting.lock().unwrap().insert(key);
        // Made only for the first: the guard of another would let the first one's key go.
        first.then(|| Waiting { remote, key })
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.remote.waiting.lock().unwrap().remove(&self.key);
    }
}

/// What another machine sends on a machine link.
async fn serve(remote: Arc<Remote>, link: Link, name: String, generation: u64) {
    while let Some(received) = link.next().await {
        match received.message() {
            // A machine of the previous version tells its addresses on every link: ignored.
            Message::Machine(MachineMessage::Addresses(_)) => received.answer(Ok(json!({}))),
            Message::Machine(MachineMessage::Capabilities(offers)) => {
                // The list is checked, its signatures too: away from the tasks that take links.
                let (taking, key, offers) = (remote.clone(), link.peer(), offers.clone());
                let answer = crate::timings::spawn_blocking(move || {
                    taking.took_offers(&key, generation, offers)
                })
                .await
                .unwrap_or_else(|_| Err("the offer could not be taken".to_owned()));
                if let Err(why) = &answer {
                    eprintln!("flottille daemon: what {name} offers was not taken: {why}");
                }
                received.answer(answer);
            }
            Message::Machine(MachineMessage::Sessions(list)) => {
                // The list is checked, the store written: away from the tasks that take links.
                let (taking, key, list) = (remote.clone(), link.peer(), list.clone());
                let answer = crate::timings::spawn_blocking(move || {
                    taking.took_sessions(&key, generation, list)
                })
                .await
                .unwrap_or_else(|_| Err("the list could not be taken".to_owned()));
                if let Err(why) = &answer {
                    eprintln!("flottille daemon: the sessions {name} lists were not kept: {why}");
                }
                received.answer(answer);
            }
            Message::Machine(MachineMessage::Projects(list)) => {
                let (taking, key, list) = (remote.clone(), link.peer(), list.clone());
                let answer = crate::timings::spawn_blocking(move || {
                    taking.took_projects(&key, generation, list)
                })
                .await
                .unwrap_or_else(|_| Err("the projects could not be taken".to_owned()));
                if let Err(why) = &answer {
                    eprintln!("flottille daemon: the projects {name} lists were not kept: {why}");
                }
                received.answer(answer);
            }
            Message::Machine(MachineMessage::Pilots(list)) => {
                let (taking, key, list) = (remote.clone(), link.peer(), list.clone());
                let answer = crate::timings::spawn_blocking(move || {
                    taking.took_pilots(&key, generation, list)
                })
                .await
                .unwrap_or_else(|_| {
                    Err("the parents of its sessions could not be taken".to_owned())
                });
                if let Err(why) = &answer {
                    eprintln!("flottille daemon: the parents {name} lists were not kept: {why}");
                }
                received.answer(answer);
            }
            Message::Machine(MachineMessage::Bots(list)) => {
                let (taking, key, list) = (remote.clone(), link.peer(), list.clone());
                let answer = crate::timings::spawn_blocking(move || {
                    taking.took_bots(&key, generation, list)
                })
                .await
                .unwrap_or_else(|_| Err("the bots could not be taken".to_owned()));
                if let Err(why) = &answer {
                    eprintln!("flottille daemon: the bots {name} lists were not kept: {why}");
                }
                received.answer(answer);
            }
            Message::Machine(MachineMessage::Looks(list)) => {
                let (taking, key, list) = (remote.clone(), link.peer(), list.clone());
                let answer = crate::timings::spawn_blocking(move || {
                    taking.took_looks(&key, generation, list)
                })
                .await
                .unwrap_or_else(|_| Err("the looks could not be taken".to_owned()));
                if let Err(why) = &answer {
                    eprintln!("flottille daemon: the looks {name} lists were not kept: {why}");
                }
                received.answer(answer);
            }
            Message::Machine(MachineMessage::Faces(list)) => {
                let (taking, key, list) = (remote.clone(), link.peer(), list.clone());
                let answer = crate::timings::spawn_blocking(move || {
                    taking.took_faces(&key, generation, list)
                })
                .await
                .unwrap_or_else(|_| Err("the faces could not be taken".to_owned()));
                if let Err(why) = &answer {
                    eprintln!("flottille daemon: the faces {name} lists were not kept: {why}");
                }
                received.answer(answer);
            }
            Message::Machine(MachineMessage::Reaction(said)) => {
                let (taking, key, said) = (remote.clone(), link.peer(), said.clone());
                let runtime = tokio::runtime::Handle::current();
                let answer = crate::timings::spawn_blocking(move || {
                    let _runtime = runtime.enter();
                    taking.took_reaction(&key, &said)
                })
                .await
                .unwrap_or_else(|_| Err("the reaction could not be taken".to_owned()));
                received.answer(answer);
            }
            Message::Machine(MachineMessage::Cards(list)) => {
                let (taking, key, list) = (remote.clone(), link.peer(), list.clone());
                let answer = crate::timings::spawn_blocking(move || {
                    taking.took_cards(&key, generation, list)
                })
                .await
                .unwrap_or_else(|_| Err("the cards could not be taken".to_owned()));
                if let Err(why) = &answer {
                    eprintln!("flottille daemon: the cards {name} lists were not kept: {why}");
                }
                received.answer(answer);
            }
            Message::Machine(MachineMessage::Routines(list)) => {
                let (taking, key, list) = (remote.clone(), link.peer(), list.clone());
                let answer = crate::timings::spawn_blocking(move || {
                    taking.took_routines(&key, generation, list)
                })
                .await
                .unwrap_or_else(|_| Err("the routines could not be taken".to_owned()));
                if let Err(why) = &answer {
                    eprintln!("flottille daemon: the routines {name} lists were not kept: {why}");
                }
                received.answer(answer);
            }
            Message::Machine(MachineMessage::Listens(list)) => {
                let (taking, key, list) = (remote.clone(), link.peer(), list.clone());
                let answer = crate::timings::spawn_blocking(move || {
                    taking.took_listens(&key, generation, list)
                })
                .await
                .unwrap_or_else(|_| Err("what bots listen to could not be taken".to_owned()));
                match (&answer, remote.daemon()) {
                    (Ok(_), Some(daemon)) => crate::listens::refresh(&daemon),
                    (Err(why), _) => eprintln!(
                        "flottille daemon: what the bots of {name} listen to was not kept: {why}"
                    ),
                    _ => {}
                }
                received.answer(answer);
            }
            Message::Machine(MachineMessage::Accounts(list)) => {
                let (taking, key, list) = (remote.clone(), link.peer(), list.clone());
                let answer = crate::timings::spawn_blocking(move || {
                    taking.took_accounts(&key, generation, list)
                })
                .await
                .unwrap_or_else(|_| Err("the accounts could not be taken".to_owned()));
                if let Err(why) = &answer {
                    eprintln!("flottille daemon: the accounts of {name} were not kept: {why}");
                }
                received.answer(answer);
            }
            Message::Machine(MachineMessage::Models(list)) => {
                let (taking, key, list) = (remote.clone(), link.peer(), list.clone());
                let answer = crate::timings::spawn_blocking(move || {
                    taking.took_models(&key, generation, list)
                })
                .await
                .unwrap_or_else(|_| Err("the models could not be taken".to_owned()));
                if let Err(why) = &answer {
                    eprintln!("flottille daemon: the models of {name} were not kept: {why}");
                }
                received.answer(answer);
            }
            Message::Machine(MachineMessage::Coming(list)) => {
                let (taking, key, list) = (remote.clone(), link.peer(), list.clone());
                let answer = crate::timings::spawn_blocking(move || {
                    taking.took_coming(&key, generation, list)
                })
                .await
                .unwrap_or_else(|_| Err("what is coming could not be taken".to_owned()));
                if let Err(why) = &answer {
                    eprintln!(
                        "flottille daemon: the routines {name} runs for bots here were not kept: \
                         {why}"
                    );
                }
                received.answer(answer);
            }
            Message::Machine(MachineMessage::Resting(list)) => {
                let (taking, key, list) = (remote.clone(), link.peer(), list.clone());
                let answer = crate::timings::spawn_blocking(move || {
                    taking.took_resting(&key, generation, list)
                })
                .await
                .unwrap_or_else(|_| Err("the routines at rest could not be taken".to_owned()));
                if let Err(why) = &answer {
                    eprintln!(
                        "flottille daemon: the routines at rest {name} holds for bots here were \
                         not kept: {why}"
                    );
                }
                received.answer(answer);
            }
            Message::Machine(MachineMessage::Takes(takes)) => {
                let (taking, key, takes) = (remote.clone(), link.peer(), takes.clone());
                let answer = crate::timings::spawn_blocking(move || {
                    taking.took_takes(&key, generation, takes)
                })
                .await
                .unwrap_or_else(|_| Err("what it takes could not be kept".to_owned()));
                if let Err(why) = &answer {
                    eprintln!("flottille daemon: what {name} takes was not kept: {why}");
                }
                received.answer(answer);
            }
            Message::Machine(MachineMessage::Announced(announced)) => {
                let (remote, announced, peer) =
                    (remote.clone(), (**announced).clone(), link.peer());
                tokio::spawn(async move {
                    let answered = crate::listens::serve(&remote, &peer, announced).await;
                    received.answer(crate::across::answer_of(answered, "an announced event"));
                });
            }
            Message::Machine(MachineMessage::InFront(front)) => {
                let (taking, key, front) = (remote.clone(), link.peer(), front.clone());
                let answer = crate::timings::spawn_blocking(move || {
                    taking.took_in_front(&key, generation, front)
                })
                .await
                .unwrap_or_else(|_| Err("what is in front could not be taken".to_owned()));
                if let Err(why) = &answer {
                    eprintln!("flottille daemon: what {name} has in front was not kept: {why}");
                }
                received.answer(answer);
            }
            // Only the clean check of a global entry read them (removed, #2629): a machine of a
            // release that has it still sends its own.
            Message::Machine(MachineMessage::Words(_)) => received.answer(Ok(json!({}))),
            // In a task of its own: a desktop may take seconds to answer.
            Message::Machine(MachineMessage::Ring(ring)) => {
                let (remote, ring, peer) = (remote.clone(), ring.clone(), link.peer());
                tokio::spawn(async move {
                    let answered = crate::rings_across::serve(&remote, peer, ring).await;
                    received.answer(answered);
                });
            }
            // In a task of its own: the session's stop may take a moment.
            Message::Machine(MachineMessage::Close(request)) => {
                let (remote, request, peer) = (remote.clone(), (**request).clone(), link.peer());
                tokio::spawn(async move {
                    let answered = remote.closed(&peer, request).await;
                    received.answer(crate::across::answer_of(answered, "a close"));
                });
            }
            // In a task of its own: the message is served as any request of the user's.
            Message::Machine(MachineMessage::Write(request)) => {
                let (remote, request, peer) = (remote.clone(), (**request).clone(), link.peer());
                tokio::spawn(async move {
                    let answered = remote.written(&peer, request).await;
                    crate::across::held_while("FLOTTILLE_TEST_HELD_WRITE_FILE").await;
                    received.answer(crate::across::answer_of(answered, "a message"));
                });
            }
            // Each in a task of its own: a bundle offered is read back on this same link.
            Message::Machine(MachineMessage::Git(git)) => {
                let git = git.clone();
                tokio::spawn(crate::travel::serve(
                    remote.clone(),
                    link.clone(),
                    received,
                    git,
                ));
            }
            Message::Machine(MachineMessage::Share(share)) => {
                let (remote, share, peer) = (remote.clone(), share.clone(), link.peer());
                tokio::spawn(async move {
                    let answered = remote.shared(&peer, share).await;
                    received.answer(answered);
                });
            }
            Message::Machine(MachineMessage::VaultRenamed(renamed)) => {
                let (remote, renamed, peer) = (remote.clone(), renamed.clone(), link.peer());
                tokio::spawn(async move {
                    let answered = remote.vault_renamed(&peer, renamed).await;
                    received.answer(answered);
                });
            }
            Message::Machine(MachineMessage::ShareConnection(share)) => {
                let (remote, share, peer) = (remote.clone(), share.clone(), link.peer());
                tokio::spawn(async move {
                    let answered = remote.shared_connection(&peer, share).await;
                    received.answer(answered);
                });
            }
            // In a task of its own: the judge may take seconds.
            Message::Machine(MachineMessage::Launch(asked)) => {
                let asked = asked.clone();
                tokio::spawn(crate::launches::serve(
                    remote.clone(),
                    link.peer(),
                    received,
                    asked,
                ));
            }
            Message::Machine(MachineMessage::Deliver(deliver)) => {
                let deliver = deliver.clone();
                tokio::spawn(crate::across::serve_deliver(
                    remote.clone(),
                    link.peer(),
                    received,
                    deliver,
                ));
            }
            // Served for as long as its stream lasts.
            Message::Machine(MachineMessage::Ghost(ask)) => {
                let ask = ask.clone();
                tokio::spawn(crate::ghost::serve(
                    remote.clone(),
                    name.clone(),
                    link.peer(),
                    received,
                    ask,
                ));
            }
            Message::Machine(MachineMessage::Call(call)) => {
                let call = call.clone();
                tokio::spawn(crate::across::serve_call(
                    remote.clone(),
                    link.peer(),
                    received,
                    call,
                ));
            }
            // Kept apart by the link's protocol name: a client's request on a machine link is
            // refused before it gets here (`Link::next`).
            Message::Client(_) => received.answer(Err(
                "a client's request is not taken on a machine link".into(),
            )),
        }
    }
    let why = link.closed().await;
    if remote.lost(&link, &name, generation, why)
        && let Some(daemon) = remote.daemon()
    {
        // What the sessions it started here asked of its agents goes to the user at once.
        let machine: String = link
            .peer()
            .as_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        crate::across::unlinked(&daemon, &machine, &name);
        // What it rang here can be answered no more: it leaves this screen.
        tokio::spawn(crate::rings_across::unlinked(remote.clone(), link.peer()));
        // A session a bot of this machine leads there says nothing any more: their faces.
        crate::bots::say_states(&daemon);
    }
}

impl Remote {
    /// The link `link` of `generation` to `name` ended: whether it was the machine's link then.
    fn lost(&self, link: &Link, name: &str, generation: u64, why: String) -> bool {
        let mut seen = self.seen.lock().unwrap();
        let Some(seen) = seen.get_mut(link.peer().as_bytes()) else {
            return false;
        };
        if !seen
            .link
            .as_ref()
            .is_some_and(|(at, _, _)| *at == generation)
        {
            return false;
        }
        eprintln!("flottille daemon: the link to {name} ended: {why}");
        (self.emit)(
            "remote.disconnected",
            json!({"name": name, "fingerprint": link.peer().fingerprint(), "reason": why}),
        );
        seen.link = None;
        seen.offers = None;
        seen.accounts = None;
        seen.models = None;
        seen.in_front.clear();
        if let Some(client) = seen.client.take() {
            client.close(&why);
        }
        seen.set(PeerState::Offline, Some(why));
        seen.next_try = Instant::now();
        true
    }
}

impl Remote {
    /// The live root sessions the machine of `key` lists, said over its link: kept in place of
    /// those it said before when its member is a runner and the list within its bounds; refused
    /// otherwise, with why. It checks the list and writes the store: called on a blocking thread.
    fn took_sessions(
        &self,
        key: &PublicKey,
        generation: u64,
        list: flottille_link::SessionList,
    ) -> Result<Value, String> {
        let (members, _) = self.listed()?;
        let member = members
            .by_machine(key)
            .ok_or_else(|| "this machine is no member's".to_owned())?;
        if member.role != Role::Runner {
            return Err(format!(
                "{} is a {}: only a runner lists sessions",
                member.name,
                member.role.word()
            ));
        }
        list.check()?;
        // A link replaced since says nothing of the machine any more.
        if !self.on_link(key, generation) {
            return Ok(json!({}));
        }
        let daemon = self
            .daemon()
            .ok_or_else(|| "the daemon is stopping".to_owned())?;
        let machine = hex_of(key);
        let list = serde_json::to_value(&list).map_err(|error| error.to_string())?;
        daemon
            .write(|store| {
                store
                    .keep_machine_sessions(&machine, &member.name, &list, now())
                    .map(|()| ((), None))
            })
            .map_err(|error| error.to_string())?;
        self.kept_for(key);
        (self.emit)("remote.sessions", json!({"name": member.name}));
        // A session one of this machine's bots leads there may have started or stopped working.
        crate::bots::say_states(&daemon);
        Ok(json!({}))
    }

    /// The projects the machine of key `key` lists, said over its link: kept beside its sessions
    /// under the same conditions as them (`took_sessions`).
    fn took_projects(
        &self,
        key: &PublicKey,
        generation: u64,
        list: flottille_link::ProjectList,
    ) -> Result<Value, String> {
        let (members, _) = self.listed()?;
        let member = members
            .by_machine(key)
            .ok_or_else(|| "this machine is no member's".to_owned())?;
        if member.role != Role::Runner {
            return Err(format!(
                "{} is a {}: only a runner lists projects",
                member.name,
                member.role.word()
            ));
        }
        list.check()?;
        if !self.on_link(key, generation) {
            return Ok(json!({}));
        }
        let daemon = self
            .daemon()
            .ok_or_else(|| "the daemon is stopping".to_owned())?;
        let machine = hex_of(key);
        let projects =
            serde_json::to_value(compared(list).projects).map_err(|error| error.to_string())?;
        daemon
            .write(|store| {
                store
                    .keep_machine_projects(&machine, &member.name, &projects, now())
                    .map(|()| ((), None))
            })
            .map_err(|error| error.to_string())?;
        // A bot whose scope covers one of them may gain or lose the forge and the tracker.
        crate::mcp::projects_elsewhere_changed(&daemon);
        self.kept_for(key);
        (self.emit)("remote.sessions", json!({"name": member.name}));
        Ok(json!({}))
    }

    /// The pilots of another machine of the led sessions the machine of key `key` lists, said over
    /// its link: kept beside its sessions under the same conditions as them (`took_sessions`).
    /// `remote.sessions` says each beside its session, never anywhere else.
    fn took_pilots(
        &self,
        key: &PublicKey,
        generation: u64,
        list: flottille_link::PilotList,
    ) -> Result<Value, String> {
        let (members, _) = self.listed()?;
        let member = members
            .by_machine(key)
            .ok_or_else(|| "this machine is no member's".to_owned())?;
        if member.role != Role::Runner {
            return Err(format!(
                "{} is a {}: only a runner lists parents",
                member.name,
                member.role.word()
            ));
        }
        list.check()?;
        if !self.on_link(key, generation) {
            return Ok(json!({}));
        }
        let daemon = self
            .daemon()
            .ok_or_else(|| "the daemon is stopping".to_owned())?;
        let machine = hex_of(key);
        let pilots = serde_json::to_value(&list.pilots).map_err(|error| error.to_string())?;
        daemon
            .write(|store| {
                store
                    .keep_machine_part(&machine, &member.name, "pilots", &pilots, now())
                    .map(|()| ((), None))
            })
            .map_err(|error| error.to_string())?;
        self.kept_for(key);
        (self.emit)("remote.sessions", json!({"name": member.name}));
        // One of this machine's bots may lead a session of that list.
        crate::bots::say_states(&daemon);
        Ok(json!({}))
    }

    /// What the routines of the machine of key `key` hold, said over its link: kept beside its
    /// sessions under the same conditions as them (`took_sessions`). `remote.sessions` says it
    /// on each session and each project of that machine, never anywhere else.
    fn took_routines(
        &self,
        key: &PublicKey,
        generation: u64,
        list: flottille_link::RoutineList,
    ) -> Result<Value, String> {
        let (members, _) = self.listed()?;
        let member = members
            .by_machine(key)
            .ok_or_else(|| "this machine is no member's".to_owned())?;
        if member.role != Role::Runner {
            return Err(format!(
                "{} is a {}: only a runner lists routines",
                member.name,
                member.role.word()
            ));
        }
        list.check()?;
        if !self.on_link(key, generation) {
            return Ok(json!({}));
        }
        let daemon = self
            .daemon()
            .ok_or_else(|| "the daemon is stopping".to_owned())?;
        let machine = hex_of(key);
        let routines = serde_json::to_value(&list).map_err(|error| error.to_string())?;
        daemon
            .write(|store| {
                store
                    .keep_machine_part(&machine, &member.name, "routines", &routines, now())
                    .map(|()| ((), None))
            })
            .map_err(|error| error.to_string())?;
        self.kept_for(key);
        (self.emit)("remote.sessions", json!({"name": member.name}));
        Ok(json!({}))
    }

    /// The next runs of the routines the machine of key `key` holds for bots of others, said over
    /// its link: kept beside its sessions under the same conditions as them (`took_sessions`).
    fn took_coming(
        &self,
        key: &PublicKey,
        generation: u64,
        list: flottille_link::ComingList,
    ) -> Result<Value, String> {
        list.check()?;
        let coming = serde_json::to_value(&list).map_err(|error| error.to_string())?;
        self.took_routines_part(key, generation, "coming", &coming)
    }

    /// Those with no next run, kept as [`took_coming`](Self::took_coming) keeps the others.
    fn took_resting(
        &self,
        key: &PublicKey,
        generation: u64,
        list: flottille_link::RestingList,
    ) -> Result<Value, String> {
        list.check()?;
        let resting = serde_json::to_value(&list).map_err(|error| error.to_string())?;
        self.took_routines_part(key, generation, "resting", &resting)
    }

    fn took_routines_part(
        &self,
        key: &PublicKey,
        generation: u64,
        part: &str,
        said: &Value,
    ) -> Result<Value, String> {
        let (members, _) = self.listed()?;
        let member = members
            .by_machine(key)
            .ok_or_else(|| "this machine is no member's".to_owned())?;
        if member.role != Role::Runner {
            return Err(format!(
                "{} is a {}: only a runner has routines",
                member.name,
                member.role.word()
            ));
        }
        if !self.on_link(key, generation) {
            return Ok(json!({}));
        }
        let daemon = self
            .daemon()
            .ok_or_else(|| "the daemon is stopping".to_owned())?;
        daemon
            .write(|store| {
                store
                    .keep_machine_part(&hex_of(key), &member.name, part, said, now())
                    .map(|()| ((), None))
            })
            .map_err(|error| error.to_string())?;
        self.kept_for(key);
        (self.emit)("remote.sessions", json!({"name": member.name}));
        Ok(json!({}))
    }

    /// What the machine of key `key` takes, said over its link: kept beside its sessions, while it
    /// is off too ([`takes`]).
    fn took_takes(
        &self,
        key: &PublicKey,
        generation: u64,
        takes: flottille_link::Takes,
    ) -> Result<Value, String> {
        let (members, _) = self.listed()?;
        let member = members
            .by_machine(key)
            .ok_or_else(|| "this machine is no member's".to_owned())?;
        takes.check()?;
        if !self.on_link(key, generation) {
            return Ok(json!({}));
        }
        let daemon = self
            .daemon()
            .ok_or_else(|| "the daemon is stopping".to_owned())?;
        let takes = json!(takes.names);
        daemon
            .write(|store| {
                store
                    .keep_machine_part(&hex_of(key), &member.name, "takes", &takes, now())
                    .map(|()| ((), None))
            })
            .map_err(|error| error.to_string())?;
        Ok(json!({}))
    }

    /// What the bots of the machine of key `key` listen to, said over its link: kept beside its
    /// sessions under the same conditions as them (`took_sessions`), read when a program announces
    /// something here. It checks the list: called on a blocking thread.
    fn took_listens(
        &self,
        key: &PublicKey,
        generation: u64,
        list: flottille_link::ListenList,
    ) -> Result<Value, String> {
        let (members, _) = self.listed()?;
        let member = members
            .by_machine(key)
            .ok_or_else(|| "this machine is no member's".to_owned())?;
        if member.role != Role::Runner {
            return Err(format!(
                "{} is a {}: only a runner has bots that listen",
                member.name,
                member.role.word()
            ));
        }
        list.check()?;
        if !self.on_link(key, generation) {
            return Ok(json!({}));
        }
        let daemon = self
            .daemon()
            .ok_or_else(|| "the daemon is stopping".to_owned())?;
        let listens = serde_json::to_value(&list).map_err(|error| error.to_string())?;
        daemon
            .write(|store| {
                store
                    .keep_machine_part(&hex_of(key), &member.name, "listens", &listens, now())
                    .map(|()| ((), None))
            })
            .map_err(|error| error.to_string())?;
        self.kept_for(key);
        Ok(json!({}))
    }

    /// What the machine of `key` has in front of this one's, said over its link: kept while that
    /// link lasts; those that come in front are seen, as in a window of this machine. A viewer marks nothing read here (`notifications.read` is no viewer's): nothing
    /// is kept of it. It checks the list: called on a blocking thread.
    fn took_in_front(
        &self,
        key: &PublicKey,
        generation: u64,
        front: flottille_link::InFront,
    ) -> Result<Value, String> {
        let (members, _) = self.listed()?;
        let member = members
            .by_machine(key)
            .ok_or_else(|| "this machine is no member's".to_owned())?;
        front.check()?;
        let sessions = match member.role {
            Role::Viewer => Vec::new(),
            Role::Runner | Role::Controller => front.sessions,
        };
        let mut came = Vec::new();
        if let Some(seen) = self.seen.lock().unwrap().get_mut(key.as_bytes())
            && seen
                .link
                .as_ref()
                .is_some_and(|(at, _, _)| *at == generation)
        {
            came = sessions.clone();
            came.retain(|session| !seen.in_front.contains(session));
            seen.in_front = sessions;
        }
        if let Some(daemon) = self.daemon() {
            crate::presence::seen(&daemon, &came);
        }
        Ok(json!({}))
    }

    /// This machine's sessions and bots whose page is in front on another, each with that
    /// machine's name: none of a machine that became a viewer since it said so.
    pub(crate) fn in_front(&self) -> Vec<(String, String)> {
        let peers = self.peers().machines;
        let said: Vec<(Peer, Vec<String>)> = {
            let seen = self.seen.lock().unwrap();
            peers
                .into_iter()
                .filter_map(|peer| {
                    let sessions = seen.get(peer.key.as_bytes())?.in_front.clone();
                    (!sessions.is_empty()).then_some((peer, sessions))
                })
                .collect()
        };
        // The member list is checked only when something is in front.
        if said.is_empty() {
            return Vec::new();
        }
        let Ok((members, _)) = self.listed() else {
            return Vec::new();
        };
        said.into_iter()
            .filter(|(peer, _)| {
                members
                    .by_machine(&peer.key)
                    .is_some_and(|member| member.role != Role::Viewer)
            })
            .flat_map(|(peer, sessions)| {
                sessions
                    .into_iter()
                    .map(move |session| (peer.name.clone(), session))
            })
            .collect()
    }

    /// The machines linked now that ring for this one, each with its link: not a viewer, on which
    /// nothing is answered nor read, nor one of before (`rings_not_there`). It checks the member
    /// list: called on a blocking thread.
    pub(crate) fn ringing(&self) -> Vec<(PublicKey, Link)> {
        let peers = self.peers().machines;
        let linked: Vec<(PublicKey, Link)> = {
            let seen = self.seen.lock().unwrap();
            peers
                .into_iter()
                .filter_map(|peer| {
                    let seen = seen
                        .get(peer.key.as_bytes())
                        .filter(|seen| !seen.rings_not)?;
                    Some((peer.key, seen.link.as_ref()?.1.clone()))
                })
                .collect()
        };
        // The member list is checked only when another machine is linked.
        if linked.is_empty() {
            return Vec::new();
        }
        let Ok((members, _)) = self.listed() else {
            return Vec::new();
        };
        linked
            .into_iter()
            .filter(|(key, _)| {
                members
                    .by_machine(key)
                    .is_some_and(|member| member.role != Role::Viewer)
            })
            .collect()
    }

    /// The user's other machines on which this one may ring, linked now or not: neither a viewer nor
    /// a phone, nor one of before that refused to on this link. It checks the member list: called on a blocking thread.
    pub(crate) fn may_ring(&self) -> Vec<PublicKey> {
        let Ok((members, own)) = self.listed() else {
            return Vec::new();
        };
        let phone = |key| (self.control.get()).is_some_and(|control| control.is_phone(key));
        let others = members.members().iter();
        others
            .filter(|one| one.name != own && one.role != Role::Viewer && !phone(&one.key))
            .filter_map(|one| one.machine)
            .filter(|key| {
                let seen = self.seen.lock().unwrap();
                !(seen.get(key.as_bytes()))
                    .is_some_and(|seen| seen.link.is_some() && seen.rings_not)
            })
            .collect()
    }

    /// The machine of `key` refused to ring for this one, as a machine of before does: it is not
    /// asked again on this link, and the log says it once.
    pub(crate) fn rings_not_there(&self, key: &PublicKey) {
        let name = self.name_of(key).unwrap_or_default();
        if let Some(seen) = self.seen.lock().unwrap().get_mut(key.as_bytes())
            && !std::mem::replace(&mut seen.rings_not, true)
        {
            eprintln!(
                "flottille daemon: {name} runs an older Flottille, which shows no \
                 notification of this machine until it is updated (flottille update)"
            );
        }
    }

    /// The machine link to the machine of `key`; why there is none, otherwise.
    pub(crate) fn link_of(&self, key: &PublicKey) -> Result<Link, String> {
        let peer = self
            .trusted(key)
            .ok_or_else(|| "its machine is no longer one of yours".to_owned())?;
        self.machine_link(&peer)
    }

    /// The user's close of a session of this machine, kept by the machine of `from` while this one
    /// was off (`docs/remote.md`, "One list of every machine"): checked (`kept_close`), then
    /// served as that device's `agent.stop`, once: a close sent again, or played by a member that
    /// saw it signed, is answered and does nothing, as is one of a session started or resumed
    /// after it was signed. A session ended already, or no longer here, is answered as closed.
    /// A device this machine's member list does not hold may be one it has not heard of yet: that
    /// refusal is for now.
    async fn closed(
        self: &Arc<Self>,
        from: &PublicKey,
        request: flottille_link::Request,
    ) -> Result<Value, crate::across::Refused> {
        use crate::across::Refused;
        let Some(daemon) = self.daemon() else {
            return Err(Refused::Now("the daemon is stopping".to_owned()));
        };
        let checking = (self.clone(), request.clone());
        let (member, agent) = crate::timings::spawn_blocking(move || {
            let (remote, request) = checking;
            let (members, name) = remote.listed().map_err(Refused::Now)?;
            if members.get(&request.signed.device).is_none() {
                return Err(Refused::Now(
                    "the close is not signed by a member this machine knows yet".to_owned(),
                ));
            }
            flottille_link::kept_close(&request, &name, &members, wall_now())
                .map_err(|error| Refused::Never(error.to_string()))
        })
        .await
        .map_err(|_| Refused::Now("the close could not be checked".to_owned()))??;
        let over = |daemon: &Daemon| {
            daemon
                .read(|store| store.agent(&agent))
                .ok()
                .flatten()
                .is_none_or(|found| found.state.is_final())
        };
        let signed_at = request.signed.at;
        let since = |daemon: &Daemon| {
            daemon
                .read(|store| {
                    let started = store
                        .agent(&agent)?
                        .is_none_or(|found| found.created_at > signed_at);
                    let resumed = store
                        .last_agent_events(&agent, "agent.resumed", 1)?
                        .first()
                        .is_some_and(|event| event.at > signed_at);
                    Ok(started || resumed)
                })
                .unwrap_or(false)
        };
        if over(&daemon)
            || since(&daemon)
            || !self.closes.lock().unwrap().serve(&request, wall_now())
        {
            return Ok(json!({}));
        }
        let from = self.name_of(from).unwrap_or_default();
        let accepted = flottille_link::Accepted {
            device: member,
            id: request.id.clone(),
            method: "agent.stop".to_owned(),
            params: json!({"agent": agent}),
        };
        let signed = serde_json::to_string(&request).unwrap_or_default();
        let mut serving = match self.start(accepted, signed, &from, None).await {
            Ok(serving) => serving,
            Err(refused) => {
                self.closes.lock().unwrap().release(&request);
                return Err(Refused::Never(
                    serde_json::to_value(&*refused)
                        .ok()
                        .and_then(|answer| answer["error"]["message"].as_str().map(str::to_owned))
                        .unwrap_or_else(|| "the close could not be served".to_owned()),
                ));
            }
        };
        let line = serving.lines.next_line().await.ok().flatten();
        let answer: Value = line
            .as_deref()
            .and_then(|line| serde_json::from_str(line).ok())
            .unwrap_or_default();
        if answer["error"].is_null() && line.is_some() || over(&daemon) {
            return Ok(json!({}));
        }
        self.closes.lock().unwrap().release(&request);
        Err(Refused::Never(
            answer["error"]["message"]
                .as_str()
                .map_or_else(|| "the close was not answered".to_owned(), str::to_owned),
        ))
    }
}

impl Remote {
    /// What the user wrote to a session or a bot of this machine while it was off, kept by
    /// another machine and sent now (`docs/remote.md`, "Machines are one"): served once, as the
    /// method it was signed as, through the very path a request of theirs takes.
    async fn written(
        self: &Arc<Self>,
        from: &PublicKey,
        request: flottille_link::Request,
    ) -> Result<Value, crate::across::Refused> {
        use crate::across::Refused;
        let Some(daemon) = self.daemon() else {
            return Err(Refused::Now("the daemon is stopping".to_owned()));
        };
        let checking = (self.clone(), request.clone());
        let member = crate::timings::spawn_blocking(move || {
            let (remote, request) = checking;
            let (members, name) = remote.listed().map_err(Refused::Now)?;
            if members.get(&request.signed.device).is_none() {
                return Err(Refused::Now(
                    "the message is not signed by a member this machine knows yet".to_owned(),
                ));
            }
            flottille_link::kept_write(&request, &name, &members, wall_now())
                .map_err(|error| Refused::Never(error.to_string()))
        })
        .await
        .map_err(|_| Refused::Now("the message could not be checked".to_owned()))??;
        // One at a time, then once: served before this daemon started, it is in the store with
        // what it changed, and is answered what it was.
        let Some(_writing) = Writing::of(self, &request) else {
            return Err(Refused::Now("the message is being served".to_owned()));
        };
        let served = flottille_core::store::Served {
            nonce: crate::across::hex(&request.signed.nonce.0),
            until: request
                .signed
                .at
                .saturating_add(flottille_link::CLOSE_LASTS.as_millis() as u64),
        };
        let known = || {
            daemon
                .read(|store| store.served_write(&served.nonce))
                .map_err(|error| Refused::Now(format!("the store cannot be read: {error}")))
        };
        match known()? {
            Some(Some(why)) => return Err(Refused::Never(why)),
            Some(None) => return Ok(json!({})),
            None => {}
        }
        // Kept beside what it changed, which its own events marked: what changed nothing, and what
        // was refused, is served too.
        let answered = |refused: Option<&str>| {
            let kept = daemon.write(|store| {
                store
                    .answered_write(&served, refused)
                    .map(|()| ((), None::<flottille_core::protocol::Event>))
            });
            if let Err(error) = kept {
                eprintln!("flottille daemon: a message served cannot be kept as such: {error}");
            }
        };
        let from = self.name_of(from).unwrap_or_default();
        let accepted = flottille_link::Accepted {
            device: member,
            id: request.id.clone(),
            method: request.signed.method.clone(),
            params: serde_json::from_str(&request.signed.params).unwrap_or_default(),
        };
        let signed = serde_json::to_string(&request).unwrap_or_default();
        let mut serving = match self
            .start(accepted, signed, &from, Some(served.clone()))
            .await
        {
            Ok(serving) => serving,
            Err(refused) => {
                // It never reached the daemon.
                return Err(Refused::Now(
                    serde_json::to_value(&*refused)
                        .ok()
                        .and_then(|answer| answer["error"]["message"].as_str().map(str::to_owned))
                        .unwrap_or_else(|| "the message could not be served".to_owned()),
                ));
            }
        };
        let line = serving.lines.next_line().await.ok().flatten();
        crate::across::held_while("FLOTTILLE_TEST_HELD_MARK_FILE").await;
        let answer: Value = line
            .as_deref()
            .and_then(|line| serde_json::from_str(line).ok())
            .unwrap_or_default();
        if answer["error"].is_null() && line.is_some() {
            answered(None);
            return Ok(json!({}));
        }
        let why = answer["error"]["message"]
            .as_str()
            .map_or_else(|| "the message was not answered".to_owned(), str::to_owned);
        // This daemon stopped as it served it, or could not do it now: no refusal, and the mark says
        // whether it was done.
        if line.is_some() && answer["error"]["code"] != "unavailable" {
            answered(Some(&why));
            return Err(Refused::Never(why));
        }
        match known()? {
            Some(_) => Ok(json!({})),
            None => Err(Refused::Now(why)),
        }
    }
}

/// A message kept by another machine, while it is served.
struct Writing<'a> {
    remote: &'a Remote,
    nonce: [u8; 16],
}

impl Writing<'_> {
    /// None when it is being served already.
    fn of<'a>(remote: &'a Remote, request: &flottille_link::Request) -> Option<Writing<'a>> {
        let nonce = request.signed.nonce.0;
        let new = remote.writes.lock().unwrap().insert(nonce);
        new.then(|| Writing { remote, nonce })
    }
}

impl Drop for Writing<'_> {
    fn drop(&mut self) {
        self.remote.writes.lock().unwrap().remove(&self.nonce);
    }
}

impl Remote {
    /// Forgets the list of each machine that is no runner among the members any more (removed, or
    /// added again as another role): what it told before is no one's to show. Left as it is when
    /// the member list cannot be read now.
    fn unlist(&self, daemon: &Arc<Daemon>) {
        let Ok((members, _)) = self.listed() else {
            return;
        };
        let runners: Vec<String> = members
            .members()
            .iter()
            .filter(|member| member.role == Role::Runner)
            .filter_map(|member| member.machine.as_ref().map(hex_of))
            .collect();
        self.unlist_but(daemon, runners);
    }

    /// After a list or a ghost of the machine of key `key` was kept: when it is no runner by the
    /// member list now, the list changed while it was kept, after a cut that may have missed it,
    /// and the next `remote.sessions` cuts again.
    pub(crate) fn kept_for(&self, key: &PublicKey) {
        let runner = self.listed().is_ok_and(|(members, _)| {
            members
                .by_machine(key)
                .is_some_and(|member| member.role == Role::Runner)
        });
        if !runner {
            *self.unlisted.lock().unwrap() = None;
        }
    }

    /// Forgets the list of each machine but `runners`, once for the same runners: a list is kept
    /// only of a runner (`took_sessions`), so nothing is left to forget until they change.
    fn unlist_but(&self, daemon: &Daemon, runners: Vec<String>) {
        let mut unlisted = self.unlisted.lock().unwrap();
        if unlisted.as_ref() == Some(&runners) {
            return;
        }
        let cut = daemon.write(|store| {
            store
                .forget_machine_sessions_except(&runners)
                .map(|()| ((), None))
        });
        if cut.is_ok() {
            *unlisted = Some(runners);
        }
    }

    /// The keys of the other machines the member list trusts; none while the list was never read
    /// whole (a broken file at the start), which is not a list of nobody.
    pub(crate) fn trusted_keys(&self) -> Option<Vec<PublicKey>> {
        let peers = self.peers();
        let whole = self.peers.lock().unwrap().whole;
        whole.then(|| peers.machines.into_iter().map(|peer| peer.key).collect())
    }

    /// The live root sessions each other machine of the user's last listed, without those whose
    /// close waits to be sent: each with its machine's key, as hex, and name, and whether it is
    /// one of the user's (`tree::users_session`): no agent leads it, of its machine (`pilot`, a
    /// bot being none of its list's) or of another (`pilots`), but a bot. It reads the store.
    pub(crate) fn sessions_elsewhere(
        &self,
        daemon: &Daemon,
    ) -> Vec<(String, String, flottille_link::LightSession, bool)> {
        let closing = crate::across::closing(daemon);
        let kept = daemon
            .read(|store| store.machine_sessions())
            .unwrap_or_default();
        let peers = self.peers().machines;
        let kept: Vec<_> = kept
            .into_iter()
            .filter(|(machine, _, _, _)| peers.iter().any(|peer| hex_of(&peer.key) == *machine))
            .collect();
        let this = crate::across::own_name(daemon);
        // Whether the agent `pilot` of the machine named `machine` is a bot, as this machine knows
        // its own and each other one's list says its bots.
        let is_bot = |machine: &str, pilot: &str| match this.as_deref() == Some(machine) {
            true => crate::bots::is_bot(daemon, pilot),
            false => kept.iter().any(|(_, name, list, _)| {
                name == machine
                    && serde_json::from_value::<Vec<flottille_link::LightBot>>(list["bots"].clone())
                        .unwrap_or_default()
                        .iter()
                        .any(|bot| bot.id == pilot)
            }),
        };
        kept.iter()
            .flat_map(|(machine, name, list, _)| {
                // The list kept may hold more than its sessions (its machine's projects).
                let sessions: Vec<flottille_link::LightSession> =
                    serde_json::from_value(list["sessions"].clone()).unwrap_or_default();
                let pilots: Vec<flottille_link::LightPilot> =
                    serde_json::from_value(list["pilots"].clone()).unwrap_or_default();
                sessions
                    .into_iter()
                    .filter(|session| !closing.contains(&(machine.clone(), session.id.clone())))
                    .map(|session| {
                        let users = session.pilot.is_none()
                            && pilots
                                .iter()
                                .find(|pilot| pilot.session == session.id)
                                .is_none_or(|pilot| is_bot(&pilot.machine, &pilot.pilot));
                        (machine.clone(), name.clone(), session, users)
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// Each other machine's list as it last told it (its sessions, projects and pilots), of
    /// the machines among the user's now, as `sessions_elsewhere` reads them.
    pub(crate) fn lists_elsewhere(&self, daemon: &Daemon) -> Vec<Value> {
        let kept = daemon
            .read(|store| store.machine_sessions())
            .unwrap_or_default();
        let peers = self.peers().machines;
        kept.into_iter()
            .filter(|(machine, _, _, _)| peers.iter().any(|peer| hex_of(&peer.key) == *machine))
            .map(|(_, _, list, _)| list)
            .collect()
    }

    /// The remotes this machine's project `project` is told apart by; git is asked for those of a
    /// repository only once they may have changed. Called on a blocking thread.
    pub(crate) fn remotes_of(&self, daemon: &Daemon, project: &str) -> Vec<String> {
        let usable = crate::projects::usable(daemon).unwrap_or_default();
        compared(projects_of(usable, &self.addresses))
            .projects
            .into_iter()
            .find(|listed| listed.name == project)
            .map(|listed| listed.remotes)
            .unwrap_or_default()
    }

    /// The other machines whose list holds a project named `project`.
    pub(crate) fn holders_of(&self, daemon: &Daemon, project: &str) -> Vec<Holder> {
        let kept = daemon
            .read(|store| store.machine_sessions())
            .unwrap_or_default();
        self.peers()
            .machines
            .into_iter()
            .filter_map(|peer| {
                let key = hex_of(&peer.key);
                let (_, _, list, _) = kept.iter().find(|(machine, ..)| *machine == key)?;
                let listed = list["projects"]
                    .as_array()?
                    .iter()
                    .find(|listed| listed["name"] == project)?;
                Some(Holder {
                    linked: self.link_to(&peer.name).is_ok(),
                    key,
                    name: peer.name,
                    remotes: serde_json::from_value(listed["remotes"].clone()).unwrap_or_default(),
                })
            })
            .collect()
    }

    /// `remote.sessions`: this machine's live root sessions, and each other machine's as it last
    /// listed them, without those whose close waits to be sent. It reads the store: called on a
    /// blocking thread.
    fn lists(&self, daemon: &Arc<Daemon>) -> Result<Value, String> {
        self.unlist(daemon);
        let closing = crate::across::closing(daemon);
        let kept = daemon
            .read(|store| store.machine_sessions())
            .map_err(|error| error.to_string())?;
        let peers = self.peers().machines;
        let members: Vec<String> = self
            .listed()
            .map(|(members, _)| members.members().iter().map(|m| m.name.clone()).collect())
            .unwrap_or_default();
        let machines: Vec<Value> = kept
            .into_iter()
            // A machine no longer among the user's lists nothing.
            .filter(|(machine, _, _, _)| peers.iter().any(|peer| hex_of(&peer.key) == *machine))
            .map(|(machine, name, mut list, at)| {
                let pilots: Vec<flottille_link::LightPilot> =
                    serde_json::from_value(list["pilots"].clone()).unwrap_or_default();
                let routines: flottille_link::RoutineList =
                    serde_json::from_value(list["routines"].clone()).unwrap_or_default();
                let views = daemon
                    .read(|store| store.ghost_views(&machine))
                    .unwrap_or_default();
                if let Some(sessions) = list["sessions"].as_array_mut() {
                    sessions.retain(|session| {
                        !closing.contains(&(
                            machine.clone(),
                            session["id"].as_str().unwrap_or_default().to_owned(),
                        ))
                    });
                    with_pilots(sessions, &pilots, &name, &members);
                    with_ghosts(sessions, &views);
                    with_runs(sessions, &routines.sessions);
                }
                json!({
                    "name": name,
                    "sessions": list["sessions"],
                    "projects": list["projects"],
                    "routines": routines.projects,
                    "at": at,
                })
            })
            .collect();
        // The projects' files read once, for the sessions and the projects alike.
        let usable = crate::projects::usable(daemon);
        let names = usable.as_ref().map(|projects| {
            projects
                .iter()
                .map(|project| project.name.clone())
                .collect()
        });
        let (listed, titles) = sessions_among(daemon, names.as_ref()).unwrap_or_default();
        let mut this = serde_json::to_value(&listed.sessions).map_err(|error| error.to_string())?;
        let routines = routines_of(daemon, &listed);
        if let Some(sessions) = this.as_array_mut() {
            if let Ok((_, own)) = self.listed() {
                with_pilots(sessions, &pilots_of(daemon, &listed).pilots, &own, &members);
            }
            with_runs(sessions, &routines.sessions);
            for session in sessions {
                let shown = session["id"]
                    .as_str()
                    .and_then(|id| titles.get(id))
                    .cloned();
                shown_as(session, shown.as_deref());
            }
        }
        let projects = compared(projects_of(usable.unwrap_or_default(), &self.addresses));
        let projects =
            serde_json::to_value(projects.projects).map_err(|error| error.to_string())?;
        Ok(
            json!({"this": this, "projects": projects, "this_routines": routines.projects,
            "machines": machines}),
        )
    }

    /// `remote.close`: keeps the user's close of a session of another machine (`agent.stop`,
    /// signed by their device for that machine), stored before it is sent, then sent once that
    /// machine is linked, now or when it links again. It reads the peers and writes the store:
    /// called on a blocking thread.
    fn keep_close(
        &self,
        daemon: &Arc<Daemon>,
        request: flottille_link::Request,
    ) -> Result<Value, String> {
        let own = self.listed().ok().map(|(_, name)| name);
        if own.as_deref() == Some(request.machine.as_str()) {
            return Err(format!(
                "the close is for {}, this machine: only a close for another machine is kept",
                request.machine
            ));
        }
        if request.signed.method != "agent.stop" {
            return Err(format!(
                "only a close is kept for another machine: agent.stop, not {}",
                request.signed.method.chars().take(64).collect::<String>()
            ));
        }
        let params: Value = serde_json::from_str(&request.signed.params).unwrap_or_default();
        let agent = params["agent"]
            .as_str()
            .filter(|agent| {
                !agent.is_empty()
                    && agent.len() <= 64
                    && agent
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            })
            .ok_or_else(|| "the close names no session".to_owned())?
            .to_owned();
        let peer = self
            .peers()
            .machines
            .into_iter()
            .find(|peer| peer.name == request.machine)
            .ok_or_else(|| {
                format!(
                    "{} is no machine of the user's",
                    request.machine.chars().take(64).collect::<String>()
                )
            })?;
        crate::across::keep_close(daemon, &hex_of(&peer.key), &peer.name, &agent, request)?;
        (self.emit)("remote.sessions", json!({"name": peer.name}));
        Ok(json!({}))
    }
}

/// A key as the outbox and the copies of the lists name its machine.
pub(crate) fn hex_of(key: &PublicKey) -> String {
    key.as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A client link: each request of the user's another machine carried, checked and served as one
/// of a local client's, its answer, then the events of a subscription, sent back on its stream.
async fn serve_clients(remote: Arc<Remote>, link: Link, from: String) {
    while let Some(received) = link.next().await {
        // A machine removed from the list since its link came in carries nothing more.
        if remote.trusted(&link.peer()).is_none() {
            received.answer(Err(REMOVED.to_owned()));
            link.close(REMOVED);
            break;
        }
        // A connection of a tunnel opened for this link's machine (`docs/remote.md`, "Tunnels").
        let received = match received.take_tunnel() {
            Ok((tunnel, stream)) => {
                tokio::spawn(crate::tunnel::connection(
                    remote.clone(),
                    link.peer(),
                    tunnel,
                    stream,
                ));
                continue;
            }
            Err(received) => *received,
        };
        let Message::Client(request) = received.message().clone() else {
            // Kept apart by the link's protocol name: refused before it gets here.
            received.answer(Err(
                "a machine's message is not taken on a client link".into()
            ));
            continue;
        };
        let (remote, from, link) = (remote.clone(), from.clone(), link.clone());
        let every_face = knows_every_face(&link.theirs().flottille);
        tokio::spawn(async move {
            let mut answer = received.stream();
            let mut lists = remote.lists.subscribe();
            let gone = answer.gone();
            tokio::pin!(gone);
            let accepted = match remote.accept(&request) {
                Ok(accepted) => accepted,
                Err(refused) => {
                    let _ = answer.send(&message_bytes(&refused)).await;
                    answer.end().await;
                    return;
                }
            };
            // A tunnel is held open by its request, which its own module serves.
            if accepted.method.starts_with("tunnel.") {
                crate::tunnel::serve(&remote, &link, accepted, &mut answer, &from).await;
                answer.end().await;
                return;
            }
            let method = accepted.method.clone();
            match remote
                .start(accepted, request.to_string(), &from, None)
                .await
            {
                Err(refused) => {
                    let _ = answer.send(&message_bytes(&refused)).await;
                }
                Ok(mut serving) => loop {
                    let line = tokio::select! {
                        line = serving.lines.next_line() => line,
                        _ = &mut gone => break,
                        // A device removed from the list is served no more of its watch.
                        changed = lists.changed(), if !serving.once => {
                            if changed.is_err() || !remote.still_member(&serving.device).await {
                                break;
                            }
                            continue;
                        }
                    };
                    let Ok(Some(line)) = line else { break };
                    let line = match every_face {
                        true => line,
                        false => with_faces_of_before(line),
                    };
                    let Some(line) = fitting(line, &method) else {
                        continue;
                    };
                    if !answer.send(line.as_bytes()).await || serving.once {
                        break;
                    }
                },
            }
            answer.end().await;
        });
    }
}

/// A request served for another machine's client: what its connection writes, line by line.
struct Serving {
    lines: tokio::io::Lines<tokio::io::BufReader<tokio::net::unix::OwnedReadHalf>>,
    /// Held while it is served: the connection ends when it is let go.
    _write: tokio::net::unix::OwnedWriteHalf,
    /// Its answer is the only line: anything but a watch that was answered.
    once: bool,
    /// The device a watch is served for: the log says when it ends, which is how a watch that
    /// outlived its client is seen.
    watch_of: Option<String>,
    /// The key of the device that signed it.
    device: PublicKey,
}

impl Drop for Serving {
    fn drop(&mut self) {
        if let Some(device) = &self.watch_of {
            eprintln!("flottille daemon: the watch asked by {device} ended");
        }
    }
}

/// A line of the answer to `method` as it crosses the link: one that does not fit a frame (a
/// single event or agent past what a page holds, `fits`) is its request's error, which says so,
/// so that the read fails alone; an event of a watch that does not fit is sent cut, with how much
/// is left out (#2217).
fn fitting(line: String, method: &str) -> Option<String> {
    if line.len() < flottille_link::FRAME_LIMIT {
        return Some(line);
    }
    let size = line.len();
    match serde_json::from_str::<flottille_core::protocol::Message>(&line) {
        Ok(message) if message.event.is_none() => {
            let refused = flottille_core::protocol::Message::error(
                message.id,
                flottille_protocol::code::UNAVAILABLE,
                format!(
                    "{method}: its answer is {size} bytes, more than a link to another machine \
                     carries ({} bytes)",
                    flottille_link::FRAME_LIMIT
                ),
            );
            String::from_utf8(message_bytes(&refused)).ok()
        }
        Ok(mut message) => {
            let event = message.event.as_mut()?;
            if !crate::fits::cut(event, crate::fits::PAGE_BYTES) {
                eprintln!(
                    "flottille daemon: an event of {size} bytes of {method} does not fit a link: \
                     left out"
                );
                return None;
            }
            String::from_utf8(message_bytes(&message)).ok()
        }
        Err(_) => {
            eprintln!(
                "flottille daemon: a line of {size} bytes of {method} does not fit a link: left out"
            );
            None
        }
    }
}

fn message_bytes(message: &flottille_core::protocol::Message) -> Vec<u8> {
    serde_json::to_vec(message).expect("a message is JSON")
}

impl Remote {
    /// The machine link to `peer`; why there is none, otherwise.
    fn machine_link(&self, peer: &Peer) -> Result<Link, String> {
        let machine = &peer.name;
        let seen = self.seen.lock().unwrap();
        match seen.get(peer.key.as_bytes()) {
            Some(Seen {
                link: Some((_, link, _)),
                ..
            }) => Ok(link.clone()),
            Some(seen) if seen.state == PeerState::NeedsUpdate => Err(format!(
                "{machine} needs an update: {}",
                seen.reason.clone().unwrap_or_default()
            )),
            // With the hub down, why: links go through it.
            Some(seen) => Err(match self.hub_down() {
                Some(why) => format!(
                    "{machine} is offline since {}: {why}",
                    time_of_day(seen.since)
                ),
                None => format!("{machine} is offline since {}", time_of_day(seen.since)),
            }),
            None => Err(format!("{machine} is offline")),
        }
    }

    /// Sends `message` on `link`, a machine link this machine holds. When the two machines
    /// dialled each other at once and `link` is the one let go (`linked`), the message goes on
    /// the link kept, once, if it is known not to have been served: it was never written whole
    /// on `link`, or the other machine turned it away unserved. It waits `WAIT_KEPT` at most for
    /// that link, said then as a machine that cannot be reached now. One that may
    /// have been served (its link cut once it was written, by a machine of before) is not sent
    /// again, and its failure is said as any other.
    pub(crate) async fn send(&self, link: &Link, message: &Message) -> Result<Value, LinkError> {
        let sent = self.sent(link, message, false);
        crate::timings::waiting(crate::timings::Part::Machine, sent).await
    }

    /// Sends `message` as `send` does, a message served twice to no harm (a launch's offer of
    /// code): one cut with its link, let go for another once it was written, goes on the link
    /// kept too.
    pub(crate) async fn send_again(
        &self,
        link: &Link,
        message: &Message,
    ) -> Result<Value, LinkError> {
        let sent = self.sent(link, message, true);
        crate::timings::waiting(crate::timings::Part::Machine, sent).await
    }

    async fn sent(&self, link: &Link, message: &Message, again: bool) -> Result<Value, LinkError> {
        while from_bot(message) && holding_bot_send() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let failed = match self.with_bots(link, message).await {
            Err(failed) if unserved_for_another(&failed) => failed,
            Err(failed @ LinkError::Closed(_))
                if again && link.closed_for().as_deref() == Some(LINKED_ALREADY) =>
            {
                failed
            }
            sent => return sent,
        };
        match self.kept_instead_of(link).await {
            Some(kept) => self.with_bots(&kept, message).await,
            None => Err(failed),
        }
    }

    /// Sends `message` on `link`, after this machine's list of bots when it is a bot's launch or
    /// call. The other machine names a bot by that list, which its own offer may not have brought
    /// yet: a session a bot launches there works for it from its start, as on one machine, only
    /// if the list comes first. Sent on the same link and answered once kept, so it is there
    /// before the launch or the call is read; on every link the message goes on, since a link let
    /// go turns the list away as it does the message. A machine that does not take it is told the
    /// rest as before.
    async fn with_bots(&self, link: &Link, message: &Message) -> Result<Value, LinkError> {
        if from_bot(message)
            && let Some(bots) = self.daemon().and_then(|daemon| bots_of(&daemon))
        {
            let _ = link
                .send(&Message::Machine(MachineMessage::Bots(bots)))
                .await;
        }
        link.send(message).await
    }

    /// The link to ask a stream again on, from its start (a bundle's bytes), when `link` was let
    /// go for another and turned it away unserved (`error`): the link kept instead, waited for as
    /// `send` does. None for any other failure: a stream cut part way is not asked again, since
    /// the request it serves rode on `link` and was cut with it.
    pub(crate) async fn kept_after(&self, link: &Link, error: &LinkError) -> Option<Link> {
        if !unserved_for_another(error) {
            return None;
        }
        self.kept_instead_of(link).await
    }

    /// The link to `link`'s machine kept instead of it: waited for `WAIT_KEPT` at most, since the
    /// other machine may have chosen before this one had both links.
    async fn kept_instead_of(&self, link: &Link) -> Option<Link> {
        let until = tokio::time::Instant::now() + WAIT_KEPT;
        loop {
            let relinked = self.relinked.notified();
            tokio::pin!(relinked);
            relinked.as_mut().enable();
            let kept = self
                .seen
                .lock()
                .unwrap()
                .get(link.peer().as_bytes())
                .and_then(|seen| seen.link.as_ref())
                .map(|(_, kept, _)| kept.clone())
                .filter(|kept| !kept.same(link));
            if kept.is_some() {
                return kept;
            }
            tokio::time::timeout_at(until, relinked).await.ok()?;
        }
    }

    /// The machine link to the machine named `machine`, and its key.
    pub(crate) fn link_to(&self, machine: &str) -> Result<(Link, PublicKey), String> {
        let peer = self
            .peers()
            .machines
            .into_iter()
            .find(|peer| peer.name == machine)
            .ok_or_else(|| {
                format!(
                    "no machine of the user's is named {}",
                    machine.chars().take(64).collect::<String>().escape_debug()
                )
            })?;
        Ok((self.machine_link(&peer)?, peer.key))
    }

    /// The role of the member whose machine is `key`, by the checked member list; none when it
    /// is no member's, or there is no list. Code travels from a runner's or a controller's
    /// machine: `flottille_link::runs_agents` says runner alone, so travel checks the role here.
    pub(crate) fn role_of(&self, key: &PublicKey) -> Option<flottille_link::Role> {
        let (members, _) = self.listed().ok()?;
        members.by_machine(key).map(|member| member.role)
    }

    /// The machines of the user's runners this one is linked to, each key with its name: those
    /// that may hold a stand-in of an agent of this machine.
    pub(crate) fn runners(&self) -> Vec<(PublicKey, String)> {
        self.peers()
            .machines
            .into_iter()
            .filter(|peer| self.role_of(&peer.key) == Some(flottille_link::Role::Runner))
            .map(|peer| (peer.key, peer.name))
            .collect()
    }

    /// The name of the machine of `key`, while this one trusts it.
    pub(crate) fn name_of(&self, key: &PublicKey) -> Option<String> {
        self.trusted(key).map(|peer| peer.name)
    }

    /// Emits an event of the daemon's (`docs/events.md`).
    pub(crate) fn emit(&self, name: &str, data: Value) {
        (self.emit)(name, data);
    }

    /// The daemon, unless it is stopping.
    pub(crate) fn daemon(&self) -> Option<Arc<Daemon>> {
        self.daemon.get().and_then(std::sync::Weak::upgrade)
    }

    /// What each machine linked to this one offers, by its name: only a runner's is kept.
    pub(crate) fn offers(&self) -> Vec<(String, Capabilities)> {
        let peers = self.peers().machines;
        let seen = self.seen.lock().unwrap();
        peers
            .into_iter()
            .filter_map(|peer| {
                let offers = seen.get(peer.key.as_bytes())?.offers.clone()?;
                Some((peer.name, offers))
            })
            .collect()
    }

    /// The accounts of the machine named `machine`, as it last said them: none for one of before.
    pub(crate) fn accounts_of(&self, machine: &str) -> Vec<flottille_link::OfferedAccount> {
        let peers = self.peers().machines;
        let peer = peers.into_iter().find(|peer| peer.name == machine);
        let seen = self.seen.lock().unwrap();
        peer.and_then(|peer| seen.get(peer.key.as_bytes())?.accounts.clone())
            .map(|list| list.accounts)
            .unwrap_or_default()
    }

    /// The models of each program of the machine named `machine`, the same.
    pub(crate) fn models_of(&self, machine: &str) -> Vec<flottille_link::OfferedModels> {
        let peers = self.peers().machines;
        let peer = peers.into_iter().find(|peer| peer.name == machine);
        let seen = self.seen.lock().unwrap();
        peer.and_then(|peer| seen.get(peer.key.as_bytes())?.models.clone())
            .map(|list| list.providers)
            .unwrap_or_default()
    }

    /// The checked member list this machine keeps, and its own member's name. It reads a file:
    /// not under a lock.
    pub(crate) fn members(&self) -> Result<(flottille_link::Members, String), String> {
        self.listed()
    }

    /// The checked member list this machine keeps, and its own member's name.
    pub(crate) fn listed(&self) -> Result<(flottille_link::Members, String), String> {
        let control = self
            .control
            .get()
            .ok_or_else(|| "the link is not up".to_owned())?;
        let (_, members) = control.checked()?;
        let name = members
            .by_machine(&self.endpoint.key())
            .map(|member| member.name.clone())
            .ok_or_else(|| "this machine is no member's".to_owned())?;
        Ok((members, name))
    }

    /// This machine's own key, as the ids of its agents stood in for elsewhere hold it.
    pub(crate) fn own_key(&self) -> String {
        hex_of(&self.endpoint.key())
    }

    /// `request`, as a link or a client of this machine carried it from the machine `from`:
    /// checked (`accept`), then served on a connection of its own (`start`).
    async fn serve(
        &self,
        request: &Value,
        from: &str,
    ) -> Result<Serving, Box<flottille_core::protocol::Message>> {
        let accepted = self.accept(request)?;
        self.start(accepted, request.to_string(), from, None).await
    }

    /// `request` as a link or a client of this machine carried it, checked
    /// (`flottille_link::Requests`): the refusal, as an answer, otherwise.
    pub(crate) fn accept(
        &self,
        request: &Value,
    ) -> Result<flottille_link::Accepted, Box<flottille_core::protocol::Message>> {
        use flottille_core::protocol::Message as Answer;
        let id = request["id"].as_str().map(str::to_owned);
        let refused =
            |why: String| Answer::error(id.clone(), flottille_protocol::code::REFUSED, why);
        let (members, name) = self
            .listed()
            .map_err(|why| refused(format!("refused: {why}")))?;
        let text = request.to_string();
        let accepted = self
            .requests
            .lock()
            .unwrap()
            .check(&text, &name, &members, SystemTime::now())
            .map_err(|error| refused(error.to_string()))?;
        if local_as_before(&accepted.method) {
            let error = flottille_link::refused_as_local(&accepted.method);
            return Err(Box::new(refused(error.to_string())));
        }
        Ok(accepted)
    }

    /// A request `accept` took, served on a connection of its own as one of a local client's, the
    /// member that signed it named in the log and in the events its serving emits; `signed` is the
    /// request as it was signed, which a method that carries the user's consent further sends on;
    /// `served` what marks it in the store, when it is served once.
    async fn start(
        &self,
        accepted: flottille_link::Accepted,
        signed: String,
        from: &str,
        served: Option<flottille_core::store::Served>,
    ) -> Result<Serving, Box<flottille_core::protocol::Message>> {
        use flottille_core::protocol::Message as Answer;
        let id = Some(accepted.id.clone());
        let daemon = self
            .daemon
            .get()
            .and_then(std::sync::Weak::upgrade)
            .ok_or_else(|| {
                Box::new(Answer::error(
                    id.clone(),
                    "unavailable",
                    "the daemon is stopping",
                ))
            })?;
        let unavailable = |error: std::io::Error| {
            Box::new(Answer::error(id.clone(), "unavailable", error.to_string()))
        };
        let (ours, theirs) = tokio::net::UnixStream::pair().map_err(unavailable)?;
        eprintln!(
            "flottille daemon: {} asked by {} from {from}",
            accepted.method, accepted.device.name
        );
        // The key of the member that signed it, its public half: never the device's own key.
        let flottille_link::Member { key: signer, .. } = accepted.device;
        tokio::spawn(crate::daemon::served_for(
            daemon,
            theirs,
            crate::daemon::Asked {
                device: accepted.device.name.clone(),
                key: signer,
                signed,
                served,
            },
        ));
        let (read, mut write) = ours.into_split();
        let once = accepted.method != "events.watch";
        let mut line = serde_json::to_vec(&flottille_core::protocol::Request {
            id: accepted.id,
            method: accepted.method,
            params: accepted.params,
        })
        .expect("a request is JSON");
        line.push(b'\n');
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
        write.write_all(&line).await.map_err(unavailable)?;
        Ok(Serving {
            lines: tokio::io::BufReader::new(read).lines(),
            _write: write,
            once,
            watch_of: (!once).then(|| accepted.device.name.clone()),
            device: signer,
        })
    }

    /// Whether the device of `key` is a member of the list this machine checked: a list that
    /// cannot be checked says no.
    pub(crate) async fn still_member(self: &Arc<Self>, key: &PublicKey) -> bool {
        let (remote, key) = (self.clone(), *key);
        crate::timings::spawn_blocking(move || {
            remote
                .listed()
                .is_ok_and(|(members, _)| members.members().iter().any(|member| member.key == key))
        })
        .await
        .unwrap_or(false)
    }

    /// The client link to `peer`, dialled when there is none.
    async fn client_link(&self, peer: &Peer) -> Result<Link, LinkError> {
        let kept = self
            .seen
            .lock()
            .unwrap()
            .get(peer.key.as_bytes())
            .and_then(|seen| seen.client.clone());
        if let Some(link) = kept {
            return Ok(link);
        }
        let link = self
            .endpoint
            .connect(peer.key, Traffic::Client, &self.hello, &peer.name)
            .await?;
        let trusted = self.trusted(&peer.key).is_some();
        let mut seen = self.seen.lock().unwrap();
        // Judged again under the lock `trust_machines` cuts the links under, as a machine link is
        // (`linked`): a removal that came while this link was dialled would miss it.
        if !trusted || !self.trusted_kept(&peer.key) {
            link.close(REMOVED);
            return Err(LinkError::Closed(format!("{}: {REMOVED}", peer.name)));
        }
        // Kept even for a machine not seen yet, so that a removal that comes next cuts it.
        seen.entry(*peer.key.as_bytes())
            .or_insert_with(Seen::new)
            .client = Some(link.clone());
        Ok(link)
    }

    /// Forgets the client link to `peer`, one that failed: the next request dials again.
    fn drop_client(&self, peer: &Peer) {
        if let Some(seen) = self.seen.lock().unwrap().get_mut(peer.key.as_bytes())
            && let Some(link) = seen.client.take()
        {
            link.close("it failed");
        }
    }
}

impl Remote {
    /// A vault entry the user shared, as the machine `peer` sent it: taken only with the user's
    /// own request, which this machine checks itself as it checks any request of a device (a
    /// machine alone shares nothing): `vault.share` of that very entry with this machine, signed
    /// for the machine that sent it, within its time, and never twice.
    /// The user's request `request` a share from the machine `peer` carries, checked as any
    /// request of a device: signed by a member's device for the machine that sent it, within its
    /// time, never seen, its role allowing it; `method`, aimed at this machine; and from a
    /// runner's or a controller's machine. The sender's name, this machine's, and the request.
    fn share_checked(
        &self,
        peer: &PublicKey,
        request: &Value,
        method: &str,
        what: &str,
    ) -> Result<(String, String, flottille_link::Accepted), String> {
        let (members, name) = self.listed().map_err(|why| format!("refused: {why}"))?;
        let sender = members
            .by_machine(peer)
            .ok_or_else(|| "refused: this machine is no member's".to_owned())?;
        let from = sender.name.clone();
        // As code (`travel`): a viewer's machine sends nothing the user decided, whoever signed.
        if sender.role == Role::Viewer {
            return Err(format!(
                "refused: {from} is a viewer's machine: only a runner's or a controller's \
                 machine shares {what}"
            ));
        }
        let accepted = self
            .requests
            .lock()
            .unwrap()
            .check(&request.to_string(), &from, &members, SystemTime::now())
            .map_err(|error| error.to_string())?;
        if accepted.method != method {
            return Err(format!(
                "refused: {} is not the user's share of {what}",
                accepted.method
            ));
        }
        if accepted.params["machine"].as_str() != Some(name.as_str()) {
            return Err(format!(
                "refused: the user shared it with {}, not with {name}",
                accepted.params["machine"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .take(64)
                    .collect::<String>()
                    .escape_debug()
            ));
        }
        Ok((from, name, accepted))
    }

    /// A connection the user shared, as the machine `peer` sent it: taken only with the user's
    /// own request, checked here as `shared` checks a vault entry's: `connection.share` of that
    /// very connection with this machine, and with these entries, signed for the machine that
    /// sent it, within its time, and never twice.
    async fn shared_connection(
        &self,
        peer: &PublicKey,
        share: ConnectionShare,
    ) -> Result<Value, String> {
        let (from, name, accepted) =
            self.share_checked(peer, &share.request, "connection.share", "a connection")?;
        let shown = |value: &Value| {
            value
                .as_str()
                .unwrap_or_default()
                .chars()
                .take(64)
                .collect::<String>()
                .escape_debug()
                .to_string()
        };
        if accepted.params["name"] != share.connection["name"]
            || !share.connection["name"].is_string()
        {
            return Err(format!(
                "refused: the user shared {}, not {}",
                shown(&accepted.params["name"]),
                shown(&share.connection["name"])
            ));
        }
        let consented: Vec<&str> = accepted.params["entries"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let sent: Vec<&str> = share
            .entries
            .iter()
            .map(|copy| copy.entry["name"].as_str().unwrap_or_default())
            .collect();
        if consented != sent {
            return Err(
                "refused: the vault entries sent are not the ones the user shared".to_owned(),
            );
        }
        let daemon = self
            .daemon
            .get()
            .and_then(std::sync::Weak::upgrade)
            .ok_or_else(|| "the daemon is stopping".to_owned())?;
        crate::extensions::receive_connection(
            &daemon,
            &share.connection,
            &share.entries,
            &from,
            &name,
        )
        .await?;
        Ok(json!({"name": share.connection["name"]}))
    }

    /// The user renamed a vault entry of the machine `peer`: the copy of it that machine shared
    /// with this one, if this one holds it, is renamed here through the user's own rename.
    async fn vault_renamed(
        &self,
        peer: &PublicKey,
        renamed: flottille_link::VaultRenamed,
    ) -> Result<Value, String> {
        let (members, _) = self.listed().map_err(|why| format!("refused: {why}"))?;
        let from = members
            .by_machine(peer)
            .map(|member| member.name.clone())
            .ok_or_else(|| "refused: this machine is no member's".to_owned())?;
        let daemon = self
            .daemon
            .get()
            .and_then(std::sync::Weak::upgrade)
            .ok_or_else(|| "the daemon is stopping".to_owned())?;
        crate::vault::copy_renamed(&daemon, &renamed.from, &renamed.to, &from).await?;
        Ok(json!({}))
    }

    async fn shared(&self, peer: &PublicKey, share: Share) -> Result<Value, String> {
        let (from, _, accepted) =
            self.share_checked(peer, &share.request, "vault.share", "a vault entry")?;
        let shown = |value: &Value| {
            value
                .as_str()
                .unwrap_or_default()
                .chars()
                .take(64)
                .collect::<String>()
                .escape_debug()
                .to_string()
        };
        if accepted.params["name"] != share.entry["name"] || !share.entry["name"].is_string() {
            return Err(format!(
                "refused: the user shared {}, not {}",
                shown(&accepted.params["name"]),
                shown(&share.entry["name"])
            ));
        }
        let daemon = self
            .daemon
            .get()
            .and_then(std::sync::Weak::upgrade)
            .ok_or_else(|| "the daemon is stopping".to_owned())?;
        crate::vault::receive(&daemon, &share.entry, &share.secret.0, &from).await?;
        Ok(json!({"name": share.entry["name"]}))
    }
}

/// Sends the vault entry the user shared, `share`, to their machine `machine`, a runner, which
/// checks the user's signature it carries and keeps it: what it answered, or why it is refused.
pub(crate) async fn share(daemon: &Daemon, machine: &str, share: Share) -> Result<(), String> {
    let (remote, link) = runner_link(daemon, machine, "a vault entry")?;
    remote
        .send(&link, &Message::Machine(MachineMessage::Share(share)))
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// Tells each other runner machine of the user's that the user renamed this machine's vault entry
/// `from` to `to`, for the copy of it it may hold: kept until it is taken, sent when that machine
/// is linked (`across::keep_vault_renamed`).
pub(crate) fn vault_renamed(daemon: &Arc<Daemon>, from: &str, to: &str) {
    let Ok(remote) = remote_of(daemon) else {
        return;
    };
    for (key, name) in remote.runners() {
        if let Err(why) = crate::across::keep_vault_renamed(daemon, &hex_of(&key), &name, from, to)
        {
            eprintln!(
                "flottille daemon: {name} is not told the vault entry {from} is named {to}: {why}"
            );
        }
    }
}

/// The machine link to the user's runner `machine`, which `what` is shared with.
fn runner_link(daemon: &Daemon, machine: &str, what: &str) -> Result<(Arc<Remote>, Link), String> {
    let remote = remote_of(daemon).map_err(|failure| failure.message)?;
    let (members, _) = remote.listed()?;
    let Some(peer) = remote
        .peers()
        .machines
        .into_iter()
        .find(|peer| peer.name == machine)
    else {
        return Err(format!(
            "no machine of the user's is named {}",
            machine.chars().take(64).collect::<String>().escape_debug()
        ));
    };
    if members
        .by_machine(&peer.key)
        .is_none_or(|member| member.role != flottille_link::Role::Runner)
    {
        return Err(format!(
            "{machine} runs no agent: {what} is shared with a runner"
        ));
    }
    let link = remote.machine_link(&peer)?;
    Ok((remote, link))
}

/// Sends the connection the user shared, `share`, to their machine `machine`, a runner, which
/// checks the user's signature it carries and declares it: why it is refused, otherwise nothing.
pub(crate) async fn share_connection(
    daemon: &Daemon,
    machine: &str,
    share: ConnectionShare,
) -> Result<(), String> {
    let (remote, link) = runner_link(daemon, machine, "a connection")?;
    remote
        .send(
            &link,
            &Message::Machine(MachineMessage::ShareConnection(share)),
        )
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// `since`, milliseconds since the Unix epoch, as the time of day it was here (`22:14`).
fn time_of_day(since: u64) -> String {
    jiff::Timestamp::from_millisecond(since as i64)
        .map(|at| {
            at.to_zoned(jiff::tz::TimeZone::system())
                .strftime("%H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

/// The request carried, when it is a message the user wrote ([`flottille_link::KEPT_WRITES`])
/// with no upload of its own: what is kept for a machine that is off.
fn kept_write(request: &Value) -> Option<flottille_link::Request> {
    let request: flottille_link::Request = serde_json::from_value(request.clone()).ok()?;
    let params: Value = serde_json::from_str(&request.signed.params).ok()?;
    (flottille_link::KEPT_WRITES.contains(&request.signed.method.as_str())
        && params["upload"].is_null())
    .then_some(request)
}

/// A request a client of this machine signed for the machine it names (`docs/remote.md`,
/// "Requests from another machine's clients"), written on `out` as its answer then, for a watch,
/// the events that came back. Carried as it is: this daemon holds no device key, and the
/// machine it is for checks it. One for this machine is checked and served here the same way.
/// What the user writes to a machine that is off (a message) waits here and is sent once it is
/// back; anything else it sends there is refused. `true` when a watch the
/// other machine answered ended with its link: the connection is to end, so that its client
/// resumes it after the last event it saw.
pub(crate) async fn forward(
    daemon: Arc<Daemon>,
    request: Value,
    out: tokio::sync::mpsc::Sender<flottille_core::protocol::Message>,
) -> bool {
    use flottille_core::protocol::Message as Answer;
    let id = request["id"].as_str().map(str::to_owned);
    let error = |code: &str, why: String| Answer::error(id.clone(), code, why);
    let send = |answer: Answer| {
        let out = out.clone();
        async move { out.send(answer).await.is_ok() }
    };
    let Some(machine) = request["machine"].as_str().map(str::to_owned) else {
        send(error(
            flottille_protocol::code::INVALID_REQUEST,
            "`machine` is the name of one of the user's machines".to_owned(),
        ))
        .await;
        return false;
    };
    let method = request["signed"]["method"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let watch = method == "events.watch";
    let remote = match remote_of(&daemon) {
        Ok(remote) => remote,
        Err(failure) => {
            send(failure.answer(id.clone())).await;
            return false;
        }
    };
    if remote.listed().is_ok_and(|(_, name)| name == machine) {
        // This machine, by its name: checked as another machine would check it.
        let mut serving = match remote.serve(&request, &machine).await {
            Ok(serving) => serving,
            Err(refused) => {
                send(*refused).await;
                return false;
            }
        };
        while let Ok(Some(line)) = serving.lines.next_line().await {
            let Ok(message) = serde_json::from_str::<Answer>(&line) else {
                continue;
            };
            if !send(message).await || serving.once {
                break;
            }
        }
        // A watch that ended here ends its connection, as one of another machine does: its
        // client watches again after its last event (#2143).
        return watch;
    }
    // A launch aimed at a machine that runs no agent is refused here, as there.
    if let Ok((members, _)) = remote.listed()
        && let Err(why) = flottille_link::runs_agents(
            &members,
            &machine,
            request["signed"]["method"].as_str().unwrap_or_default(),
        )
    {
        send(error(flottille_protocol::code::REFUSED, why.to_string())).await;
        return false;
    }
    let Some(peer) = remote
        .peers()
        .machines
        .into_iter()
        .find(|peer| peer.name == machine)
    else {
        send(error(
            flottille_protocol::code::NOT_FOUND,
            format!(
                "no machine of the user's is named {}",
                machine.chars().take(64).collect::<String>().escape_debug()
            ),
        ))
        .await;
        return false;
    };
    if let Err(offline) = remote.machine_link(&peer) {
        // What the user writes to a machine that is off waits here, sent once it is back
        // (`docs/remote.md`, "Machines are one"). Its pictures travel before it, which they
        // cannot now: one that names an upload is refused, as before.
        if let Some(kept) = kept_write(&request) {
            let waits =
                match crate::across::keep_write(&daemon, &hex_of(&peer.key), &peer.name, kept) {
                    Ok(()) => {
                        Answer::result(id.clone().unwrap_or_default(), json!({"waits": offline}))
                    }
                    Err(why) => error("unavailable", format!("{offline}: {why}")),
                };
            send(waits).await;
            return false;
        }
        send(error("unavailable", offline)).await;
        return false;
    }
    let message = Message::Client(request.clone());
    // A client link kept may be gone unnoticed: dialled again once.
    let mut tries = 0;
    let (mut answers, link) = loop {
        tries += 1;
        let asked = match remote.client_link(&peer).await {
            Ok(link) => link
                .ask(&message)
                .await
                .map(|answers| (answers, link))
                .inspect_err(|_| remote.drop_client(&peer)),
            Err(error) => Err(error),
        };
        match asked {
            Ok(asked) => break asked,
            Err(_) if tries < 2 => continue,
            Err(why) => {
                send(error("unavailable", remote.said(&why))).await;
                return false;
            }
        }
    };
    // A tunnel stays open after its answer, and listens here: its own module carries it.
    if request["signed"]["method"] == "tunnel.open" {
        crate::tunnel::carry(&remote, &request, &machine, link, answers, &out).await;
        return false;
    }
    let mut answered = false;
    loop {
        match answers.next().await {
            Some(Ok(value)) => {
                let Ok(mut message) = serde_json::from_value::<Answer>(value) else {
                    continue;
                };
                // Only this request's answer, or a watch's events: nothing under another id.
                let ours = match &message.id {
                    Some(given) => Some(given) == id.as_ref() && !answered,
                    None => answered && watch && message.event.is_some(),
                };
                if !ours {
                    continue;
                }
                let failed = message.error.is_some();
                if let Some(error) = &mut message.error
                    && flottille_protocol::updates(&method)
                    && error.message == flottille_link::refused_as_local(&method).to_string()
                {
                    // A machine of before is updated by its own clients alone.
                    error.message = format!(
                        "{machine} runs Flottille {}, which is not updated from another machine: \
                         run `flottille update` on {machine}",
                        number(&link.theirs().flottille)
                    );
                }
                answered = true;
                if !send(message).await || failed || !watch {
                    return false;
                }
            }
            Some(Err(LinkError::Declined { reason, .. })) => {
                send(error(flottille_protocol::code::REFUSED, reason)).await;
                return false;
            }
            Some(Err(why)) if !answered => {
                send(error("unavailable", why.to_string())).await;
                return false;
            }
            Some(Err(_)) | None if answered => return true,
            Some(Err(_)) | None => {
                send(error(
                    "unavailable",
                    format!("the link to {machine} ended before it answered"),
                ))
                .await;
                return false;
            }
        }
    }
}

/// Every round, and whenever the hub says another list of the members online: dials each machine
/// trusted and not linked whose turn has come, and lets go of the links of those gone from it.
async fn dial(remote: Arc<Remote>, mut stopping: tokio::sync::watch::Receiver<bool>) {
    let mut round = tokio::time::interval(ROUND);
    loop {
        tokio::select! {
            _ = round.tick() => {}
            // A machine that stops and starts again is off the hub for less than a round.
            _ = remote.endpoint.online_changed() => {}
            _ = stopping.wait_for(|stopping| *stopping) => return,
        }
        if remote.holding() {
            continue;
        }
        for line in remote.refused_lines(None, Instant::now()) {
            eprintln!("flottille daemon: {line}");
        }
        let peers = remote.peers().machines;
        // Every link goes through the hub: a machine it no longer says online has none, though the
        // close it sent may have been lost with its session. Its link is let go now, not when it
        // times out, so that the link it makes again is not refused for the dead one.
        let online = remote.endpoint.online();
        let mut due = Vec::new();
        {
            let mut seen = remote.seen.lock().unwrap();
            for (key, seen) in seen.iter_mut() {
                if online.iter().any(|member| member.as_bytes() == key) {
                    continue;
                }
                if let Some((_, link, _)) = &seen.link {
                    link.close(GONE_FROM_HUB);
                }
                if let Some(client) = seen.client.take() {
                    client.close(GONE_FROM_HUB);
                }
            }
            // A machine no longer trusted is let go, once its link ended and said so.
            seen.retain(|key, seen| {
                let trusted = peers.iter().any(|peer| peer.key.as_bytes() == key);
                if !trusted && let Some((_, link, _)) = &seen.link {
                    link.close(NOT_TRUSTED);
                    return true;
                }
                trusted
            });
            for peer in &peers {
                let seen = seen.entry(*peer.key.as_bytes()).or_insert_with(Seen::new);
                let due_now = !seen.dialling && seen.next_try <= Instant::now();
                // The test's file is taken only by a dial that goes out now.
                let again = due_now
                    && seen.link.as_ref().is_some_and(|(_, _, dialled)| *dialled)
                    && dialling_again();
                if due_now && (seen.link.is_none() || again) {
                    seen.dialling = true;
                    due.push(peer.clone());
                }
            }
        }
        for peer in due {
            tokio::spawn(dial_one(remote.clone(), peer));
        }
    }
}

/// Whether a test has this machine dial again a machine it is linked to by a link it dialled, as
/// one does whose link is gone unnoticed: in a test build, once each time the file
/// `FLOTTILLE_TEST_DIAL_AGAIN_FILE` names is made, which it removes.
fn dialling_again() -> bool {
    cfg!(debug_assertions)
        && std::env::var_os("FLOTTILLE_TEST_DIAL_AGAIN_FILE")
            .is_some_and(|file| std::fs::remove_file(file).is_ok())
}

async fn dial_one(remote: Arc<Remote>, peer: Peer) {
    let key = *peer.key.as_bytes();
    let made = remote
        .endpoint
        .connect(peer.key, Traffic::Machine, &remote.hello, &peer.name)
        .await;
    match made {
        Ok(link) => {
            if let Some(seen) = remote.seen.lock().unwrap().get_mut(&key) {
                seen.dialling = false;
            }
            remote.linked(link, peer.name, true);
        }
        Err(error) => remote.failed(key, &peer.name, &error),
    }
}

/// What a JSON file of the key folder holds: nothing when it is missing; why, when it cannot be
/// read or is not what it should be.
fn read_json<T: Default + for<'de> Deserialize<'de>>(file: &Path) -> Result<T, String> {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(T::default()),
        Err(error) => return Err(error.to_string()),
    };
    serde_json::from_str(&text).map_err(|error| error.to_string())
}

/// Writes a JSON file of the key folder whole: a temporary file, the user's only, renamed into
/// place.
pub(crate) fn write_json(file: &Path, value: &impl Serialize) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let temporary = file.with_extension("json.new");
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&temporary)?;
    out.write_all(serde_json::to_string_pretty(value)?.as_bytes())?;
    out.sync_all()?;
    std::fs::rename(&temporary, file)
}

/// A file's inode, size and time it was modified.
type Stamp = (u64, u64, Option<SystemTime>);

/// What says a file changed: its inode, size and time it was modified; `None` when it is missing.
fn stamp(file: &Path) -> Option<Stamp> {
    use std::os::unix::fs::MetadataExt;
    let metadata = std::fs::metadata(file).ok()?;
    Some((metadata.ino(), metadata.len(), metadata.modified().ok()))
}

/// The link's methods (`docs/protocol.md`, "Remote").
pub async fn call(daemon: Arc<Daemon>, method: &str, params: Value) -> Result<Value, Failure> {
    // Said of this machine, on or off: before a link is needed.
    if matches!(method, "remote.settings" | "remote.configure") {
        return crate::remote_config::call(daemon, method, params).await;
    }
    // Read from this machine's store alone: a ghost opens while its machine, or the link, is off.
    if method == "remote.ghost" {
        let params = if params.is_null() { json!({}) } else { params };
        return crate::timings::spawn_blocking(move || crate::ghost::read(&daemon, params))
            .await
            .map_err(|_| {
                Failure::new(
                    flottille_protocol::code::UNAVAILABLE,
                    "the ghost could not be read",
                )
            })?;
    }
    let remote = remote_of(&daemon)?;
    let params = if params.is_null() { json!({}) } else { params };
    match method {
        "remote.machines" => {
            let project = params["project"].as_str().map(str::to_owned);
            let agent = params["agent"].as_str().map(str::to_owned);
            crate::timings::spawn_blocking(move || {
                remote.machines(project.as_deref(), agent.as_deref())
            })
            .await
            .map_err(|_| {
                Failure::new(
                    flottille_protocol::code::UNAVAILABLE,
                    "the machines could not be read",
                )
            })
        }
        "remote.launches" => crate::across::launched(&daemon)
            .map_err(|why| Failure::new(flottille_protocol::code::UNAVAILABLE, why)),
        "remote.sessions" => {
            let (reading, daemon) = (remote.clone(), daemon.clone());
            crate::timings::spawn_blocking(move || reading.lists(&daemon))
                .await
                .map_err(|_| {
                    Failure::new(
                        flottille_protocol::code::UNAVAILABLE,
                        "the lists could not be read",
                    )
                })?
                .map_err(|why| Failure::new(flottille_protocol::code::UNAVAILABLE, why))
        }
        "remote.close" => {
            let request: flottille_link::Request = param(&params, "request")?;
            let keeping = (remote.clone(), daemon.clone());
            crate::timings::spawn_blocking(move || {
                let (remote, daemon) = keeping;
                remote.keep_close(&daemon, request)
            })
            .await
            .map_err(|_| {
                Failure::new(
                    flottille_protocol::code::UNAVAILABLE,
                    "the close could not be kept",
                )
            })?
            .map_err(Failure::refused)
        }
        "remote.members" => control_of(&remote)?.members().map_err(Failure::refused),
        "remote.change" => {
            let change: flottille_link::Change = param(&params, "change")?;
            control_of(&remote)?
                .change(change)
                .await
                .map_err(Failure::refused)
        }
        "remote.pair" => {
            let code: String = param(&params, "code")?;
            let proposed: flottille_link::Proposed = param(&params, "proposed")?;
            let replace = params["replace"] == json!(true);
            control_of(&remote)?
                .pair(&code, proposed, replace)
                .await
                .map_err(Failure::refused)
        }
        "remote.declare" => {
            let change: flottille_link::Change = param(&params, "change")?;
            control_of(&remote)?
                .declare(change)
                .await
                .map_err(Failure::refused)
        }
        _ => Err(Failure::new(
            flottille_protocol::code::UNKNOWN_METHOD,
            format!("unknown method `{method}`"),
        )),
    }
}

/// The parameter `name` of a method, as `T`.
fn param<T: for<'de> Deserialize<'de>>(params: &Value, name: &str) -> Result<T, Failure> {
    serde_json::from_value(params.get(name).cloned().unwrap_or(Value::Null)).map_err(|error| {
        Failure::new(
            flottille_protocol::code::INVALID_PARAMS,
            format!("{name}: {error}"),
        )
    })
}

fn control_of(remote: &Remote) -> Result<Arc<crate::hub_session::Control>, Failure> {
    remote
        .control
        .get()
        .cloned()
        .ok_or_else(|| Failure::new(flottille_protocol::code::UNAVAILABLE, "the link is not up"))
}

/// Each other machine's list as it last told it, of the machines among the user's now; none
/// while remote is off or its link is not up.
pub(crate) fn lists_elsewhere(daemon: &Daemon) -> Vec<Value> {
    remote_of(daemon)
        .map(|remote| remote.lists_elsewhere(daemon))
        .unwrap_or_default()
}

/// A machine whose list holds a project of a given name.
pub(crate) struct Holder {
    /// Its key, as hex.
    pub(crate) key: String,
    pub(crate) name: String,
    /// The remotes the project is told apart by ([`flottille_link::LightProject`]).
    pub(crate) remotes: Vec<String>,
    pub(crate) linked: bool,
}

/// Another of the user's machines that runs agents, as it last listed what it has: what `done` asks
/// for its part.
pub(crate) struct Elsewhere {
    pub(crate) name: String,
    /// Why it cannot be reached now; none while it is linked.
    pub(crate) off: Option<String>,
    /// Its projects, each with the remotes it is told apart by.
    pub(crate) projects: Vec<(String, Vec<String>)>,
    pub(crate) has_bots: bool,
}

/// The other machines that run agents, with their projects; none while remote is off or its link
/// is not up. It reads the store.
pub(crate) fn projects_elsewhere(daemon: &Daemon) -> Vec<Elsewhere> {
    let Ok(remote) = remote_of(daemon) else {
        return Vec::new();
    };
    let kept = daemon
        .read(|store| store.machine_sessions())
        .unwrap_or_default();
    remote
        .runners()
        .into_iter()
        .map(|(key, name)| {
            let key = hex_of(&key);
            let list = kept
                .iter()
                .find(|(machine, ..)| *machine == key)
                .map(|(_, _, list, _)| list);
            let listed = list.and_then(|list| list["projects"].as_array());
            Elsewhere {
                off: remote.link_to(&name).err(),
                projects: listed
                    .into_iter()
                    .flatten()
                    .filter_map(|project| {
                        Some((
                            project["name"].as_str()?.to_owned(),
                            serde_json::from_value(project["remotes"].clone()).unwrap_or_default(),
                        ))
                    })
                    .collect(),
                has_bots: list
                    .and_then(|list| list["bots"].as_array())
                    .is_some_and(|bots| !bots.is_empty()),
                name,
            }
        })
        .collect()
}

/// The remotes `project` is told apart by, as the lists of the other machines are kept to be
/// compared. It runs git: called on a blocking thread.
pub(crate) fn remotes_here(project: &flottille_core::project::Project) -> Vec<String> {
    compared(projects_of(vec![project.clone()], &Addresses::default()))
        .projects
        .pop()
        .map(|listed| listed.remotes)
        .unwrap_or_default()
}

/// The other machines whose list holds a project named `project`; none while remote is off or its
/// link is not up.
pub(crate) fn holders_of(daemon: &Daemon, project: &str) -> Vec<Holder> {
    remote_of(daemon)
        .map(|remote| remote.holders_of(daemon, project))
        .unwrap_or_default()
}

pub(crate) fn remote_of(daemon: &Daemon) -> Result<Arc<Remote>, Failure> {
    match daemon.link() {
        None => Err(Failure::refused(crate::remote_config::OFF)),
        Some(Err(why)) => Err(Failure::new(
            flottille_protocol::code::UNAVAILABLE,
            format!("the link is not up: {why}"),
        )),
        Some(Ok(remote)) => Ok(remote.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_taken_back_is_said_to_the_other_machines_at_once() {
        assert!(moves_offer("agent.answered"));
        assert!(moves_offer("delivery.withdrawn"));
        assert!(!moves_offer("delivery.sent"));
    }

    #[test]
    fn a_listed_session_carries_only_what_is_read_of_what_its_tree_follows() {
        let follows = |id: usize, agent: &str| {
            json!({"id": format!("s{id}"), "agent": agent, "source": "run", "kind": "run",
                "named": "run 900", "target": {"forge": "github", "run": 900}, "events": [],
                "from": "anyone", "created_at": 1, "expires_at": 2, "paused": false})
        };
        // `c1`, a sub-agent of the listed `a1`, follows; `c2` follows nothing.
        let mut subscriptions = vec![follows(0, "c1")];
        subscriptions.extend((1..150).map(|id| follows(id, "a1")));
        let view = json!({
            "tree": [
                {"agent": {"id": "a1", "parent": null, "workspace": "export", "title": "T"}},
                {"agent": {"id": "c1", "parent": "a1", "title": "Watcher"}},
                {"agent": {"id": "c2", "parent": "a1", "title": "Reader"}},
            ],
            "subscriptions": subscriptions,
        });
        let mut sessions = vec![json!({"id": "a1"})];
        with_ghosts(&mut sessions, &[("a1".to_owned(), view)]);

        // The sub-agent that follows, under its session; nothing else of the tree.
        assert_eq!(
            sessions[0]["sub_agents"],
            json!([{"id": "c1", "parent": "a1"}])
        );
        let carried = sessions[0]["subscriptions"].as_array().unwrap();
        assert_eq!(carried.len(), 100, "a hundred of a tree at most");
        assert_eq!(
            carried[0],
            json!({"agent": "c1", "source": "run",
                "target": {"forge": "github", "run": 900}, "events": [], "expires_at": 2,
                "paused": false})
        );
    }

    #[test]
    fn a_listed_session_says_the_title_its_machine_shows_it_with() {
        let said = |listed: &str, line: Value| {
            let view = json!({"tree": [{"agent": line}], "subscriptions": []});
            let mut sessions = vec![json!({"id": "a1", "title": listed})];
            with_ghosts(&mut sessions, &[("a1".to_owned(), view)]);
            sessions[0]["shown_title"].clone()
        };
        let line = json!({"id": "a1", "title": "Docs", "shown_title": "Write the guide"});
        assert_eq!(said("Docs", line.clone()), "Write the guide");
        // Named since its ghost was read: the list is the newer.
        assert_eq!(said("The guide", line), Value::Null);
        // The same one, or a machine of before: nothing beside the title listed.
        let same = json!({"id": "a1", "title": "Docs", "shown_title": "Docs"});
        assert_eq!(said("Docs", same), Value::Null);
        let before = json!({"id": "a1", "title": "Docs"});
        assert_eq!(said("Docs", before), Value::Null);
    }

    #[test]
    fn what_a_bot_waits_for_is_sent_to_a_machine_that_reads_it_alone() {
        assert!(knows_waits("0.7.7-beta.1") && knows_waits("0.8.0"));
        assert!(!knows_waits("0.7.6"));
        let faces = flottille_link::FaceList {
            faces: vec![flottille_link::LightFace {
                bot: "b1".into(),
                expression: "blocked".into(),
                unread_since: None,
                quota: Some(json!({"reset_at": 1, "resume": true}).to_string()),
                last: None,
            }],
        };
        assert_eq!(faces.check(), Ok(()));
        let sent = serde_json::to_string(&without_waits(faces)).unwrap();
        assert!(!sent.contains("quota"), "{sent}");
    }

    #[test]
    fn a_bot_s_last_words_are_sent_to_a_machine_that_reads_them_alone() {
        assert!(knows_last_words("0.8.0-beta.1") && !knows_last_words("0.7.9"));
        let faces = flottille_link::FaceList {
            faces: vec![flottille_link::LightFace {
                bot: "b1".into(),
                expression: "awake".into(),
                unread_since: None,
                quota: Some(json!({"reset_at": 1}).to_string()),
                last: Some(flottille_link::LightLast {
                    text: "The tests pass.".into(),
                    at: 7,
                }),
            }],
        };
        assert_eq!(faces.check(), Ok(()));
        let sent = serde_json::to_string(&without_last_words(faces.clone())).unwrap();
        assert!(
            !sent.contains("tests pass") && sent.contains("quota"),
            "{sent}"
        );
        let sent = serde_json::to_string(&before(without_waits(faces))).unwrap();
        assert!(!sent.contains("tests pass"), "{sent}");
    }

    #[test]
    fn a_listed_session_carries_its_blocked_as_its_line_says_it() {
        let blocked = json!({"by": ["Maya"], "why": "review of #12",
            "on": {"kind": "pull_request", "repository": "api", "number": 12}, "since": 7});
        let view = json!({
            "tree": [{"agent": {"id": "a1", "parent": null, "blocked": blocked}}],
            "subscriptions": [],
        });
        let mut sessions = vec![json!({"id": "a1"})];
        with_ghosts(&mut sessions, &[("a1".to_owned(), view)]);
        assert_eq!(sessions[0]["line"]["blocked"], blocked);
    }

    #[test]
    fn the_link_reads_a_peers_file_the_hub_will_write() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(PEERS_FILE);
        let key = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
        std::fs::write(
            &file,
            format!(r#"{{"machines": [{{"name": "server", "key": "{key}"}}]}}"#),
        )
        .unwrap();
        let peers: Peers = read_json(&file).unwrap();
        assert_eq!(peers.machines.len(), 1);
        assert_eq!(peers.machines[0].name, "server");

        // Written back whole, the user's only.
        write_json(&file, &peers).unwrap();
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let again: Peers = read_json(&file).unwrap();
        assert_eq!(again.machines[0].key, peers.machines[0].key);
    }

    #[test]
    fn the_link_reads_nothing_from_a_file_that_is_not_its() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(PEERS_FILE);
        assert!(read_json::<Peers>(&file).unwrap().machines.is_empty());
        std::fs::write(&file, "not json").unwrap();
        assert!(read_json::<Peers>(&file).is_err());
        // A key that is not one is refused with the whole file.
        std::fs::write(&file, r#"{"machines": [{"name": "server", "key": "00"}]}"#).unwrap();
        assert!(read_json::<Peers>(&file).is_err());
    }

    #[test]
    fn the_direct_link_s_addresses_are_taken_out_of_the_key_folder() {
        let dir = tempfile::tempdir().unwrap();
        let key = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
        let (declared, peers) = (dir.path().join(ADDRESSES_FILE), dir.path().join(PEERS_FILE));
        std::fs::write(&declared, r#"{"addresses": ["192.0.2.7"]}"#).unwrap();
        std::fs::write(
            &peers,
            format!(
                r#"{{"machines": [{{"name": "server", "key": "{key}",
                    "addresses": ["192.0.2.8:7447"], "told": ["192.0.2.9:7447"]}}]}}"#
            ),
        )
        .unwrap();
        migrate(dir.path());
        assert!(!declared.exists());
        let kept: Value = read_json::<Option<Value>>(&peers).unwrap().unwrap();
        assert_eq!(kept, json!({"machines": [{"name": "server", "key": key}]}));

        // A folder with none is left as it is, byte for byte.
        let before = std::fs::read(&peers).unwrap();
        let stamped = stamp(&peers);
        migrate(dir.path());
        assert_eq!(std::fs::read(&peers).unwrap(), before);
        assert_eq!(stamp(&peers), stamped);
    }

    /// A daemon's side of the link over a key folder of a test's, linked to nothing; and the keys
    /// of `peers` machines it trusts.
    fn remote_in(folder: &Path, peers: usize) -> (Remote, Vec<PublicKey>) {
        let key = MachineKey::load_or_make(&folder.join("key")).unwrap();
        let keys: Vec<PublicKey> = (0..peers)
            .map(|at| {
                MachineKey::load_or_make(&folder.join(format!("peer-{at}")))
                    .unwrap()
                    .public()
            })
            .collect();
        let peers = Peers {
            machines: keys
                .iter()
                .enumerate()
                .map(|(at, key)| Peer {
                    name: format!("machine-{at}"),
                    key: *key,
                })
                .collect(),
        };
        write_json(&folder.join(PEERS_FILE), &peers).unwrap();
        let endpoint = Endpoint::new(&key).unwrap();
        (
            Remote::new(endpoint, folder.to_owned(), Arc::new(|_: &str, _| {})),
            keys,
        )
    }

    #[test]
    fn a_list_that_changes_one_bot_names_it_and_one_that_changes_several_or_none_does_not() {
        let bot = |id: &str, state: &str| flottille_link::LightBot {
            id: id.into(),
            name: "Ada".into(),
            look: "{\"colour\":\"#4f8cf7\"}".into(),
            state: state.into(),
            home_of_before: String::new(),
            mode: "ask".into(),
            default: false,
            show_work: false,
        };
        let before = [bot("b1", "at_rest"), bot("b2", "at_rest")];
        let named = |now: &[flottille_link::LightBot]| one_bot_changed(&before, now);

        // Changed, made, removed.
        let changed = [bot("b1", "at_rest"), bot("b2", "working")];
        assert_eq!(named(&changed).as_deref(), Some("b2"));
        let made = [before[0].clone(), before[1].clone(), bot("b3", "at_rest")];
        assert_eq!(named(&made).as_deref(), Some("b3"));
        assert_eq!(named(&before[..1]).as_deref(), Some("b2"));

        // None, or several: one changed as another went.
        assert_eq!(named(&before), None);
        assert_eq!(named(&[]), None);
        assert_eq!(named(&[bot("b1", "working")]), None);
    }

    #[tokio::test]
    async fn a_bots_face_alone_moves_its_faces_and_no_list() {
        let dir = tempfile::tempdir().unwrap();
        let (remote, _) = remote_in(dir.path(), 1);
        remote.bots.send_replace(Some(flottille_link::BotList {
            bots: vec![flottille_link::LightBot {
                id: "b1".into(),
                name: "Ada".into(),
                look: "{\"colour\":\"#4f8cf7\"}".into(),
                state: "working".into(),
                home_of_before: String::new(),
                mode: "ask".into(),
                default: false,
                show_work: false,
            }],
        }));
        let (sender, receiver) = tokio::sync::broadcast::channel(8);
        let mut live = Some(receiver);
        let event = |name: &str, data: Value| flottille_protocol::Event {
            seq: 1,
            at: 1,
            name: name.into(),
            data,
        };
        let state = |state: &str| {
            event(
                "bot.state",
                json!({"bot": "b1", "state": state, "expression": "thinking"}),
            )
        };
        // In the state it is listed in: its face alone.
        sender.send(state("working")).unwrap();
        assert!(matches!(moved(&remote, &mut live).await, Moved::Face));
        // Its state changed: the lists are looked at.
        sender.send(state("at_rest")).unwrap();
        assert!(matches!(moved(&remote, &mut live).await, Moved::Offer));
        // A bot of another machine, a thought, a tool call: nothing of this machine's.
        sender
            .send(event(
                "bot.state",
                json!({"bot": "b9", "machine": "laptop", "state": "working", "expression": "busy"}),
            ))
            .unwrap();
        assert!(matches!(moved(&remote, &mut live).await, Moved::Nothing));
        for name in ["agent.thought", "agent.tool_call", "agent.message"] {
            sender.send(event(name, json!({"agent": "b1"}))).unwrap();
            assert!(matches!(moved(&remote, &mut live).await, Moved::Nothing));
        }
    }

    #[test]
    fn a_machine_removed_stays_removed_when_the_peers_file_cannot_be_written() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let (remote, keys) = remote_in(dir.path(), 2);
        remote.peers();
        assert!(remote.trusted(&keys[1]).is_some());

        // A folder that cannot be written (full or read-only disk): the file keeps the old list.
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o500)).unwrap();
        remote.trust_machines(vec![("machine-0".to_owned(), keys[0])]);
        let kept: Vec<PublicKey> = remote.peers().machines.iter().map(|p| p.key).collect();
        let trusted = remote.trusted(&keys[1]).is_some();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();

        assert_eq!(
            kept,
            vec![keys[0]],
            "the machine removed is back by the file"
        );
        assert!(!trusted, "the machine removed is trusted again");
    }

    /// Whether `remote` would let a link go on within `within`.
    async fn released(remote: &Remote, within: Duration) -> bool {
        tokio::time::timeout(within, remote.hub_heard())
            .await
            .is_ok()
    }

    #[tokio::test]
    async fn after_the_hub_session_is_lost_links_wait_for_the_next_list() {
        let dir = tempfile::tempdir().unwrap();
        let (remote, _) = remote_in(dir.path(), 1);
        let remote = Arc::new(remote);
        remote.heard_hub();
        assert!(released(&remote, Duration::from_millis(100)).await);

        // The session is lost, as on a machine that wakes from a suspend: no link is accepted or
        // dialled by the list kept until the hub sends one.
        remote.lost_hub();
        assert!(remote.holding());
        assert!(!released(&remote, Duration::from_millis(500)).await);
        let waiting = tokio::spawn({
            let remote = remote.clone();
            async move { remote.hub_heard().await }
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!waiting.is_finished());
        remote.heard_hub();
        tokio::time::timeout(Duration::from_millis(500), waiting)
            .await
            .expect("the list releases the links at once")
            .unwrap();
        assert!(!remote.holding());
    }

    #[tokio::test]
    async fn a_sleep_between_two_rounds_is_taken_where_the_clocks_are_told() {
        let dir = tempfile::tempdir().unwrap();
        let (remote, _) = remote_in(dir.path(), 1);
        let (wall, steady) = (std::time::SystemTime::now(), std::time::Instant::now());
        let at = |seconds: u64, ran: u64| {
            crate::hub_session::Awake::new(
                wall + Duration::from_secs(seconds),
                steady + Duration::from_secs(ran),
            )
        };
        remote.heard_hub();
        remote.awake_at(at(0, 0));
        // Rounds a second apart: the hub's list is trusted.
        remote.awake_at(at(1, 1));
        assert!(!remote.holding());

        // The clocks told after a suspend, at a round or at a session's start: the stored pair is
        // not overwritten before the sleep is judged, so the links wait for the next list.
        remote.awake_at(at(3601, 2));
        assert!(remote.holding());
    }

    #[tokio::test]
    async fn links_are_released_when_the_hub_sends_no_list_within_the_bound() {
        let dir = tempfile::tempdir().unwrap();
        let (mut remote, _) = remote_in(dir.path(), 1);
        remote.first_list = Duration::from_secs(3);
        // As at start, then after a session lost: held until the bound, then released with no
        // list. The hold starts here, not when the remote was made, so that the wait for it is
        // not what a loaded machine took to make it.
        for _ in 0..2 {
            remote.lost_hub();
            assert!(remote.holding());
            assert!(!released(&remote, Duration::from_millis(100)).await);
            assert!(released(&remote, Duration::from_secs(20)).await);
            assert!(!remote.holding());
        }
    }

    #[tokio::test]
    async fn an_unknown_key_is_refused_at_once_during_a_hold() {
        let dir = tempfile::tempdir().unwrap();
        let (remote, _) = remote_in(dir.path(), 1);
        let key = MachineKey::load_or_make(&dir.path().join("key")).unwrap();
        let stranger = MachineKey::load_or_make(&dir.path().join("stranger")).unwrap();
        let trusted = MachineKey::load_or_make(&dir.path().join("peer-0")).unwrap();
        // Joined as the hub joins its members' sessions, the stranger with them, as a hub that
        // carries a stranger's packets would.
        let ports =
            flottille_link::relays_in_memory(&[key.public(), stranger.public(), trusted.public()]);
        let endpoints: Vec<Endpoint> = [&key, &stranger, &trusted]
            .into_iter()
            .zip(ports)
            .map(|(key, port)| {
                let endpoint = Endpoint::new(key).unwrap();
                endpoint.through(port);
                endpoint
            })
            .collect();
        let mut remote = Remote {
            endpoint: endpoints[0].clone(),
            ..remote
        };
        // A hold far longer than any of the waits below: a link that waits for it is told apart
        // from one refused at once, however loaded the machine is.
        remote.first_list = Duration::from_secs(120);
        let remote = Arc::new(remote);
        remote.peers();
        remote.lost_hub();
        let public = key.public();
        tokio::spawn(accept(remote.clone()));
        let dial = |endpoint: Endpoint| async move {
            endpoint
                .connect(public, Traffic::Machine, &hello(), "this")
                .await
        };

        // A key the list kept does not trust: refused now, not once the hold ends.
        let refused = tokio::time::timeout(Duration::from_secs(5), dial(endpoints[1].clone()))
            .await
            .expect("an unknown key waits for the hold");
        assert!(
            matches!(refused, Err(LinkError::Refused { .. })),
            "{:?}",
            refused.err()
        );

        // A key it trusts waits for the list; a second link of the same key meanwhile does not.
        let waiting = tokio::spawn(dial(endpoints[2].clone()));
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(!waiting.is_finished());
        let again = tokio::time::timeout(Duration::from_secs(5), dial(endpoints[2].clone()))
            .await
            .expect("a second link of a key that waits waits too");
        assert!(
            matches!(again, Err(LinkError::Refused { .. })),
            "{:?}",
            again.err()
        );
        remote.heard_hub();
        let linked = tokio::time::timeout(Duration::from_secs(5), waiting)
            .await
            .expect("the list releases the link waiting")
            .unwrap();
        assert!(linked.is_ok(), "{:?}", linked.err());
    }

    #[tokio::test]
    async fn a_flood_of_fresh_keys_is_said_within_a_budget_and_counted() {
        let dir = tempfile::tempdir().unwrap();
        let (remote, _) = remote_in(dir.path(), 0);
        let keys: Vec<PublicKey> = (0..40)
            .map(|at| {
                MachineKey::load_or_make(&dir.path().join(format!("stranger-{at}")))
                    .unwrap()
                    .public()
            })
            .collect();
        let start = Instant::now();
        let mut said = Vec::new();
        for _ in 0..3 {
            for key in &keys {
                said.extend(remote.refused_lines(Some(key), start));
                assert!(remote.refused.lock().unwrap().said.len() <= MOST_SAID);
            }
        }
        let refusals = said
            .iter()
            .filter(|line| line.starts_with("refused a link"))
            .count();
        assert_eq!(refusals, MOST_SAID, "{said:#?}");
        assert_eq!(said.len(), MOST_SAID + 1, "{said:#?}");
        assert!(said[MOST_SAID].contains("counted, not said"), "{said:#?}");

        // A minute on, the count is said, and the keys may be said again.
        let later = start + SAID_AGAIN;
        assert_eq!(
            remote.refused_lines(None, later),
            ["72 other links were refused in the last minute, from keys not said"]
        );
        assert!(remote.refused_lines(None, later).is_empty());
        assert_eq!(remote.refused_lines(Some(&keys[0]), later).len(), 1);
    }

    /// A link between two machines of a test's, through relay ports joined as the hub joins
    /// them: one end and the other, and the endpoints that hold them.
    async fn linked(folder: &Path) -> ((Endpoint, Endpoint), Link, Link) {
        let ours = MachineKey::load_or_make(&folder.join("ours")).unwrap();
        let theirs = MachineKey::load_or_make(&folder.join("theirs")).unwrap();
        let mut ports =
            flottille_link::relays_in_memory(&[ours.public(), theirs.public()]).into_iter();
        let (dialler, listening) = (
            Endpoint::new(&ours).unwrap(),
            Endpoint::new(&theirs).unwrap(),
        );
        dialler.through(ports.next().unwrap());
        listening.through(ports.next().unwrap());
        let accepting = listening.clone();
        let accepted = tokio::spawn(async move {
            let accepting = accepting.accept().await.unwrap();
            accepting.handshake(&hello(), "ours").await.unwrap()
        });
        let link = dialler
            .connect(theirs.public(), Traffic::Machine, &hello(), "theirs")
            .await
            .unwrap();
        let other = accepted.await.unwrap();
        ((dialler, listening), link, other)
    }

    fn app() -> Capabilities {
        Capabilities {
            projects: vec![Offered {
                name: "app".to_owned(),
                slots: 1,
            }],
            agents: Vec::new(),
        }
    }

    #[tokio::test]
    async fn an_offer_that_was_not_taken_is_sent_again() {
        let dir = tempfile::tempdir().unwrap();
        let (_ends, ours, theirs) = linked(dir.path()).await;
        let (_offered, receiver) = tokio::sync::watch::channel(Some(app()));
        tokio::spawn(offer(ours, receiver, MachineMessage::Capabilities, None));
        let is_offer = |message: &Message| matches!(message, Message::Machine(MachineMessage::Capabilities(offers)) if *offers == app());

        // Refused, as by a machine whose list does not say yet that this one is a runner.
        let first = tokio::time::timeout(Duration::from_secs(5), theirs.next())
            .await
            .unwrap()
            .unwrap();
        assert!(is_offer(first.message()));
        first.answer(Err("not a runner yet".to_owned()));
        let again = tokio::time::timeout(Duration::from_secs(10), theirs.next())
            .await
            .expect("the offer is sent again")
            .unwrap();
        assert!(is_offer(again.message()));
        again.answer(Ok(json!({})));
        // Taken: not sent again.
        assert!(
            tokio::time::timeout(Duration::from_secs(3), theirs.next())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn the_projects_a_machine_of_before_does_not_know_are_not_sent_again() {
        let dir = tempfile::tempdir().unwrap();
        let (_ends, ours, theirs) = linked(dir.path()).await;
        let list = flottille_link::ProjectList {
            projects: vec![flottille_link::LightProject {
                name: "app".to_owned(),
                remotes: vec!["github.com/acme/app".to_owned()],
            }],
        };
        let (offered, receiver) = tokio::sync::watch::channel(Some(list.clone()));
        tokio::spawn(offer(
            ours.clone(),
            receiver,
            MachineMessage::Projects,
            Some(("server".to_owned(), "this machine's projects")),
        ));
        let first = tokio::time::timeout(Duration::from_secs(5), theirs.next())
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(
            first.message(),
            Message::Machine(MachineMessage::Projects(sent)) if *sent == list
        ));
        // As a machine of before answers a kind it does not know.
        first.answer(Err(flottille_link::UNKNOWN_MESSAGE.to_owned()));
        // Neither again at once nor after a change: that machine is told no more of them.
        offered.send_modify(|current| *current = Some(flottille_link::ProjectList::default()));
        assert!(
            tokio::time::timeout(Duration::from_secs(3), theirs.next())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn a_late_offer_of_a_link_replaced_is_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (remote, keys) = remote_in(dir.path(), 1);
        let (_ends, link, _other) = linked(dir.path()).await;
        let key = keys[0];
        let kept = |remote: &Remote| remote.seen.lock().unwrap()[key.as_bytes()].offers.clone();
        remote
            .seen
            .lock()
            .unwrap()
            .entry(*key.as_bytes())
            .or_insert_with(Seen::new)
            .link = Some((2, link, true));

        // The link of generation 1 was replaced by the 2nd: what it said last is not kept.
        remote.keep_offers(&key, 1, app());
        assert_eq!(kept(&remote), None);
        remote.keep_offers(&key, 2, app());
        assert_eq!(kept(&remote), Some(app()));
    }

    /// [`remote_in`], keeping the events it emits.
    #[allow(clippy::type_complexity)]
    fn remote_saying(folder: &Path) -> (Remote, PublicKey, Arc<Mutex<Vec<(String, Value)>>>) {
        let (remote, keys) = remote_in(folder, 1);
        let said: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
        let saying = said.clone();
        let remote = Remote {
            emit: Arc::new(move |name: &str, data| {
                saying.lock().unwrap().push((name.to_owned(), data));
            }),
            ..remote
        };
        (remote, keys[0], said)
    }

    #[test]
    fn why_a_machine_is_not_reached_is_said_once_as_an_event() {
        let dir = tempfile::tempdir().unwrap();
        let (remote, key, said) = remote_saying(dir.path());
        let off = LinkError::Offline("machine-0".to_owned());

        // Each try that fails the same way changes nothing a client shows: said once.
        remote.failed(*key.as_bytes(), "machine-0", &off);
        remote.failed(*key.as_bytes(), "machine-0", &off);
        let reason = off.to_string();
        assert_eq!(
            *said.lock().unwrap(),
            vec![(
                "remote.machine_changed".to_owned(),
                json!({"name": "machine-0", "state": "offline", "reason": reason})
            )]
        );
        remote.failed(
            *key.as_bytes(),
            "machine-0",
            &LinkError::NoHub("hub".into()),
        );
        assert_eq!(said.lock().unwrap().len(), 2, "another reason is said");
    }

    #[tokio::test]
    async fn an_offer_that_changes_is_said_as_an_event() {
        let dir = tempfile::tempdir().unwrap();
        let (remote, key, said) = remote_saying(dir.path());
        let (_ends, link, _other) = linked(dir.path()).await;
        remote
            .seen
            .lock()
            .unwrap()
            .entry(*key.as_bytes())
            .or_insert_with(Seen::new)
            .link = Some((1, link, true));

        remote.keep_offers(&key, 1, app());
        remote.keep_offers(&key, 1, app());
        assert_eq!(
            *said.lock().unwrap(),
            vec![(
                "remote.machine_changed".to_owned(),
                json!({"name": "machine-0"})
            )],
            "an offer said again is no change"
        );
    }

    #[tokio::test]
    async fn a_late_list_of_a_link_replaced_is_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (remote, keys) = remote_in(dir.path(), 1);
        let (_ends, link, _other) = linked(dir.path()).await;
        let key = keys[0];
        remote
            .seen
            .lock()
            .unwrap()
            .entry(*key.as_bytes())
            .or_insert_with(Seen::new)
            .link = Some((2, link, true));

        // The link of generation 1 was replaced by the 2nd: its sessions are not the machine's.
        assert!(!remote.on_link(&key, 1));
        assert!(remote.on_link(&key, 2));
    }

    /// Two machines that dialled each other at once, as the daemon of the one with the higher key
    /// sees them: its `Remote`, holding the link it dialled (`ours`), and the link the other
    /// dialled (`kept`, not linked yet), with the other machine's end of each.
    struct Twice {
        remote: Arc<Remote>,
        _theirs: Endpoint,
        ours: Link,
        theirs_of_ours: Link,
        kept: Link,
        theirs_of_kept: Link,
    }

    async fn dialled_twice(folder: &Path) -> Twice {
        let one = MachineKey::load_or_make(&folder.join("one")).unwrap();
        let two = MachineKey::load_or_make(&folder.join("two")).unwrap();
        // This side holds the higher key: the link the other machine dialled is the one kept.
        let (ours, theirs) = if one.public().as_bytes() > two.public().as_bytes() {
            (one, two)
        } else {
            (two, one)
        };
        write_json(
            &folder.join(PEERS_FILE),
            &Peers {
                machines: vec![Peer {
                    name: "laptop".to_owned(),
                    key: theirs.public(),
                }],
            },
        )
        .unwrap();
        let mut ports =
            flottille_link::relays_in_memory(&[ours.public(), theirs.public()]).into_iter();
        let (here, there) = (
            Endpoint::new(&ours).unwrap(),
            Endpoint::new(&theirs).unwrap(),
        );
        here.through(ports.next().unwrap());
        there.through(ports.next().unwrap());
        let accepting = there.clone();
        let accepted = tokio::spawn(async move {
            let accepting = accepting.accept().await.unwrap();
            accepting.handshake(&hello(), "server").await.unwrap()
        });
        let ours_link = here
            .connect(theirs.public(), Traffic::Machine, &hello(), "laptop")
            .await
            .unwrap();
        let theirs_of_ours = accepted.await.unwrap();
        let accepting = here.clone();
        let accepted = tokio::spawn(async move {
            let accepting = accepting.accept().await.unwrap();
            accepting.handshake(&hello(), "laptop").await.unwrap()
        });
        let theirs_of_kept = there
            .connect(ours.public(), Traffic::Machine, &hello(), "server")
            .await
            .unwrap();
        let kept = accepted.await.unwrap();
        let remote = Arc::new(Remote::new(
            here,
            folder.to_owned(),
            Arc::new(|_: &str, _| {}),
        ));
        Twice {
            remote,
            _theirs: there,
            ours: ours_link,
            theirs_of_ours,
            kept,
            theirs_of_kept,
        }
    }

    /// What the other machine takes on `link`, each answered `{}`: counted.
    fn answering(link: Link) -> Arc<std::sync::atomic::AtomicUsize> {
        let taken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counting = taken.clone();
        tokio::spawn(async move {
            while let Some(received) = link.next().await {
                counting.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                received.answer(Ok(json!({})));
            }
        });
        taken
    }

    fn asked() -> Message {
        Message::Machine(MachineMessage::Capabilities(app()))
    }

    #[tokio::test]
    async fn a_request_on_a_link_closed_for_another_goes_on_the_kept_one() {
        let dir = tempfile::tempdir().unwrap();
        let twice = dialled_twice(dir.path()).await;
        let on_ours = answering(twice.theirs_of_ours.clone());
        let on_kept = answering(twice.theirs_of_kept.clone());
        twice
            .remote
            .linked(twice.ours.clone(), "laptop".to_owned(), true);
        // The request took the link this machine dialled; the other machine's comes, and is kept.
        let taken = twice.ours.clone();
        twice
            .remote
            .linked(twice.kept.clone(), "laptop".to_owned(), false);

        let sent =
            tokio::time::timeout(Duration::from_secs(10), twice.remote.send(&taken, &asked()))
                .await
                .expect("the request is answered");
        assert!(sent.is_ok(), "{}", sent.unwrap_err());
        let count = |taken: &std::sync::atomic::AtomicUsize| {
            taken.load(std::sync::atomic::Ordering::SeqCst)
        };
        // Once, on the link kept.
        assert_eq!((count(&on_ours), count(&on_kept)), (0, 1));
    }

    #[tokio::test]
    async fn a_request_in_flight_when_its_link_is_closed_for_another_is_answered_on_it() {
        let dir = tempfile::tempdir().unwrap();
        let twice = dialled_twice(dir.path()).await;
        let on_kept = answering(twice.theirs_of_kept.clone());
        twice
            .remote
            .linked(twice.ours.clone(), "laptop".to_owned(), true);
        let (remote, taken) = (twice.remote.clone(), twice.ours.clone());
        let sending = tokio::spawn(async move { remote.send(&taken, &asked()).await });
        // The other machine has it, and is serving it, when the link it came on loses.
        let received = tokio::time::timeout(Duration::from_secs(5), twice.theirs_of_ours.next())
            .await
            .unwrap()
            .unwrap();
        twice
            .remote
            .linked(twice.kept.clone(), "laptop".to_owned(), false);
        received.answer(Ok(json!({"served": true})));

        let sent = tokio::time::timeout(Duration::from_secs(10), sending)
            .await
            .expect("the request is answered")
            .unwrap();
        assert_eq!(sent.map_err(|e| e.to_string()), Ok(json!({"served": true})));
        // Served where it came: never sent again (a resend would have come before the answer).
        assert_eq!(on_kept.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn a_request_the_other_machine_turned_away_as_linked_already_goes_on_the_kept_one() {
        let dir = tempfile::tempdir().unwrap();
        let twice = dialled_twice(dir.path()).await;
        twice
            .remote
            .linked(twice.ours.clone(), "laptop".to_owned(), true);
        // The other machine saw both links first, and lets this one go.
        twice.theirs_of_ours.retire(LINKED_ALREADY);
        let on_ours = answering(twice.theirs_of_ours.clone());
        let on_kept = answering(twice.theirs_of_kept.clone());
        let (remote, taken) = (twice.remote.clone(), twice.ours.clone());
        let sending = tokio::spawn(async move { remote.send(&taken, &asked()).await });
        // The link kept reaches this machine a moment later.
        tokio::time::sleep(Duration::from_millis(300)).await;
        twice
            .remote
            .linked(twice.kept.clone(), "laptop".to_owned(), false);

        let sent = tokio::time::timeout(Duration::from_secs(10), sending)
            .await
            .expect("the request is answered")
            .unwrap();
        assert!(sent.is_ok(), "{}", sent.unwrap_err());
        let count = |taken: &std::sync::atomic::AtomicUsize| {
            taken.load(std::sync::atomic::Ordering::SeqCst)
        };
        assert_eq!((count(&on_ours), count(&on_kept)), (0, 1));
    }

    #[tokio::test]
    async fn a_launch_s_code_asked_on_a_link_let_go_for_another_goes_on_the_kept_one() {
        let dir = tempfile::tempdir().unwrap();
        let twice = dialled_twice(dir.path()).await;
        twice
            .remote
            .linked(twice.ours.clone(), "laptop".to_owned(), true);
        // A third machine just linked: the other one saw both links first, and lets this one go.
        twice.theirs_of_ours.retire(LINKED_ALREADY);
        let on_ours = answering(twice.theirs_of_ours.clone());
        let on_kept = answering(twice.theirs_of_kept.clone());
        let (remote, taken) = (twice.remote.clone(), twice.ours.clone());
        let asking = tokio::spawn(async move {
            let has = flottille_link::Git::Has(flottille_link::GitRepository {
                project: "app".to_owned(),
                repository: ".".to_owned(),
                launch: Some("a1b2c3d4e5f6".to_owned()),
            });
            crate::travel::ask(&remote, &taken, has).await
        });
        tokio::time::sleep(Duration::from_millis(300)).await;
        twice
            .remote
            .linked(twice.kept.clone(), "laptop".to_owned(), false);

        let asked = tokio::time::timeout(Duration::from_secs(10), asking)
            .await
            .expect("the code is answered")
            .unwrap();
        assert!(asked.is_ok(), "{}", asked.unwrap_err());
        let count = |taken: &std::sync::atomic::AtomicUsize| {
            taken.load(std::sync::atomic::Ordering::SeqCst)
        };
        assert_eq!((count(&on_ours), count(&on_kept)), (0, 1));
    }

    /// The bundle a launch's code travels in, as the tests below offer it: three frames' worth.
    fn bundle_offered() -> (Vec<u8>, flottille_link::GitOffer) {
        use sha2::Digest;
        let bytes: Vec<u8> = (0..3 * 1000).map(|at| (at % 251) as u8).collect();
        let sha256 = sha2::Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let offer = flottille_link::GitOffer {
            transfer: "t1".to_owned(),
            launch: "a1b2c3d4e5f6".to_owned(),
            project: "app".to_owned(),
            repository: ".".to_owned(),
            branch: "main".to_owned(),
            size: bytes.len() as u64,
            sha256,
            back: false,
        };
        (bytes, offer)
    }

    /// What the other machine streams on `link` for each fetch: `bytes` in frames of a thousand,
    /// all of them, or the first only, then the link cut as let go for another (`cut`). Counted.
    fn streaming(link: Link, bytes: Vec<u8>, cut: bool) -> Arc<std::sync::atomic::AtomicUsize> {
        use base64::Engine;
        let taken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counting = taken.clone();
        tokio::spawn(async move {
            while let Some(received) = link.next().await {
                counting.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let mut answer = received.stream();
                for chunk in bytes.chunks(1000) {
                    let chunk = base64::engine::general_purpose::STANDARD.encode(chunk);
                    answer
                        .send(json!({"chunk": chunk}).to_string().as_bytes())
                        .await;
                    if cut {
                        tokio::time::sleep(Duration::from_millis(300)).await;
                        link.close(LINKED_ALREADY);
                        return;
                    }
                }
                answer.end().await;
            }
        });
        taken
    }

    #[tokio::test]
    async fn a_bundle_cut_part_way_on_a_link_let_go_for_another_is_not_fetched_again() {
        let dir = tempfile::tempdir().unwrap();
        let twice = dialled_twice(dir.path()).await;
        twice
            .remote
            .linked(twice.ours.clone(), "laptop".to_owned(), true);
        let (bytes, offer) = bundle_offered();
        // The bundle streams on the link this machine dialled; a third machine links meanwhile,
        // the other machine's link is kept, and the one the bundle streams on is cut.
        let on_ours = streaming(twice.theirs_of_ours.clone(), bytes.clone(), true);
        let on_kept = streaming(twice.theirs_of_kept.clone(), bytes.clone(), false);
        let (remote, taken) = (twice.remote.clone(), twice.ours.clone());
        let file = dir.path().join("bundle");
        let fetching = tokio::spawn(async move {
            crate::travel::read_offered(&remote, &taken, &offer, &file).await
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        twice
            .remote
            .linked(twice.kept.clone(), "laptop".to_owned(), false);

        let fetched = tokio::time::timeout(Duration::from_secs(20), fetching)
            .await
            .expect("the bundle is answered")
            .unwrap();
        // The launch's offer rode on the link cut, and was cut with it: its sender counts it
        // failed and offers the bundle no more, so it is not fetched again on the link kept
        // (the offer sent again on it is #1683).
        assert_eq!(
            fetched.map_err(|error| error.contains("linked already")),
            Err(true)
        );
        let count = |taken: &std::sync::atomic::AtomicUsize| {
            taken.load(std::sync::atomic::Ordering::SeqCst)
        };
        assert_eq!((count(&on_ours), count(&on_kept)), (1, 0));
    }

    #[tokio::test]
    async fn a_launch_s_code_fetched_on_a_link_let_go_for_another_goes_on_the_kept_one() {
        let dir = tempfile::tempdir().unwrap();
        let twice = dialled_twice(dir.path()).await;
        twice
            .remote
            .linked(twice.ours.clone(), "laptop".to_owned(), true);
        // A third machine just linked: the other one saw both links first, and lets this one go.
        twice.theirs_of_ours.retire(LINKED_ALREADY);
        let (bytes, offer) = bundle_offered();
        let on_ours = streaming(twice.theirs_of_ours.clone(), bytes.clone(), false);
        let on_kept = streaming(twice.theirs_of_kept.clone(), bytes.clone(), false);
        let (remote, taken) = (twice.remote.clone(), twice.ours.clone());
        let file = dir.path().join("bundle");
        let reading = file.clone();
        let fetching = tokio::spawn(async move {
            crate::travel::read_offered(&remote, &taken, &offer, &reading).await
        });
        // The link kept reaches this machine a moment later.
        tokio::time::sleep(Duration::from_millis(300)).await;
        twice
            .remote
            .linked(twice.kept.clone(), "laptop".to_owned(), false);

        let fetched = tokio::time::timeout(Duration::from_secs(20), fetching)
            .await
            .expect("the bundle is read")
            .unwrap();
        assert!(fetched.is_ok(), "{}", fetched.unwrap_err());
        assert_eq!(std::fs::read(&file).unwrap(), bytes);
        let count = |taken: &std::sync::atomic::AtomicUsize| {
            taken.load(std::sync::atomic::Ordering::SeqCst)
        };
        // Turned away unserved where it was asked, then fetched on the link kept.
        assert_eq!((count(&on_ours), count(&on_kept)), (0, 1));
    }

    #[tokio::test]
    async fn a_machine_sends_one_bundle_at_a_time_and_one_on_a_link_let_go_is_waited_for() {
        let dir = tempfile::tempdir().unwrap();
        let twice = dialled_twice(dir.path()).await;
        let other = dir.path().join("other");
        std::fs::create_dir(&other).unwrap();
        let (_ends, desktop, _) = linked(&other).await;
        let receiving = crate::travel::Receiving::default();
        let held = receiving.hold(&twice.ours, "laptop").await.unwrap();
        let refused = receiving.hold(&twice.ours, "laptop").await.err().unwrap();
        assert!(
            refused.contains("laptop is sending something already"),
            "{refused}"
        );
        // Another machine is not kept waiting by it.
        assert!(receiving.hold(&desktop, "desktop").await.is_ok());
        // Sent again on the link kept, it waits for the one on the link let go to end.
        let waiting = receiving.hold(&twice.kept, "laptop");
        tokio::pin!(waiting);
        assert!(
            tokio::time::timeout(Duration::from_millis(300), &mut waiting)
                .await
                .is_err()
        );
        drop(held);
        let taken = tokio::time::timeout(Duration::from_secs(5), waiting)
            .await
            .expect("the one let go ended");
        assert!(taken.is_ok(), "{:?}", taken.err());
    }

    #[tokio::test]
    async fn a_request_that_waited_on_a_link_since_cut_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let twice = dialled_twice(dir.path()).await;
        let receiving = crate::travel::Receiving::default();
        let held = receiving.hold(&twice.kept, "laptop").await.unwrap();
        let waiting = receiving.hold(&twice.ours, "laptop");
        tokio::pin!(waiting);
        assert!(
            tokio::time::timeout(Duration::from_millis(300), &mut waiting)
                .await
                .is_err()
        );
        // The link it came on is cut while it waits: its answer can no longer be given.
        twice.theirs_of_ours.close(LINKED_ALREADY);
        tokio::time::timeout(Duration::from_secs(5), twice.ours.closed())
            .await
            .expect("the link is cut");
        drop(held);
        let taken = tokio::time::timeout(Duration::from_secs(5), waiting)
            .await
            .expect("the one before it ended");
        let refused = taken
            .err()
            .expect("a request whose link is gone is refused");
        assert!(refused.contains("link"), "{refused}");
    }

    #[tokio::test]
    async fn a_link_lost_for_good_still_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let twice = dialled_twice(dir.path()).await;
        let on_kept = answering(twice.theirs_of_kept.clone());
        twice
            .remote
            .linked(twice.ours.clone(), "laptop".to_owned(), true);
        let taken = twice.ours.clone();
        // The hub no longer says the other machine online: its link is let go, none is kept.
        {
            let mut seen = twice.remote.seen.lock().unwrap();
            for seen in seen.values_mut() {
                if let Some((_, link, _)) = seen.link.take() {
                    link.close(GONE_FROM_HUB);
                }
            }
        }

        let sent =
            tokio::time::timeout(Duration::from_secs(2), twice.remote.send(&taken, &asked()))
                .await
                .expect("the loss is said at once");
        let said = sent.expect_err("the request fails").to_string();
        assert_eq!(said, "the link to laptop was lost: closed");
        assert_eq!(on_kept.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    /// One side of two machines that dialled each other at once, each its own `Remote`: its end
    /// of the link it dialled, and of the one it accepted, neither linked yet.
    struct Side {
        remote: Arc<Remote>,
        _endpoint: Endpoint,
        dialled: Link,
        accepted: Link,
    }

    impl Side {
        /// Its end of the link the other side keeps too (the one the lower key dialled), and of
        /// the one both let go, each with whether this side dialled it.
        fn kept_and_lost(&self, lower: bool) -> ((Link, bool), (Link, bool)) {
            let (dialled, accepted) =
                ((self.dialled.clone(), true), (self.accepted.clone(), false));
            if lower {
                (dialled, accepted)
            } else {
                (accepted, dialled)
            }
        }
    }

    /// Two machines, each trusting the other as `other`, linked both ways: the lower key's first.
    async fn both_ways(folder: &Path) -> (Side, Side) {
        let one = MachineKey::load_or_make(&folder.join("one.key")).unwrap();
        let two = MachineKey::load_or_make(&folder.join("two.key")).unwrap();
        let (lower, higher) = if one.public().as_bytes() < two.public().as_bytes() {
            (one, two)
        } else {
            (two, one)
        };
        let mut ports =
            flottille_link::relays_in_memory(&[lower.public(), higher.public()]).into_iter();
        let ends = [&lower, &higher].map(|key| {
            let endpoint = Endpoint::new(key).unwrap();
            endpoint.through(ports.next().unwrap());
            endpoint
        });
        let dial = async |from: &Endpoint, to: &Endpoint, key: &MachineKey| {
            let accepting = to.clone();
            let accepted = tokio::spawn(async move {
                let accepting = accepting.accept().await.unwrap();
                accepting.handshake(&hello(), "other").await.unwrap()
            });
            let dialled = from
                .connect(key.public(), Traffic::Machine, &hello(), "other")
                .await
                .unwrap();
            (dialled, accepted.await.unwrap())
        };
        let (lower_dialled, higher_accepted) = dial(&ends[0], &ends[1], &higher).await;
        let (higher_dialled, lower_accepted) = dial(&ends[1], &ends[0], &lower).await;
        let side = |name: &str, other: &MachineKey, endpoint: &Endpoint, dialled, accepted| {
            let place = folder.join(name);
            std::fs::create_dir_all(&place).unwrap();
            write_json(
                &place.join(PEERS_FILE),
                &Peers {
                    machines: vec![Peer {
                        name: "other".to_owned(),
                        key: other.public(),
                    }],
                },
            )
            .unwrap();
            Side {
                remote: Arc::new(Remote::new(
                    endpoint.clone(),
                    place,
                    Arc::new(|_: &str, _| {}),
                )),
                _endpoint: endpoint.clone(),
                dialled,
                accepted,
            }
        };
        (
            side("lower", &higher, &ends[0], lower_dialled, lower_accepted),
            side("higher", &lower, &ends[1], higher_dialled, higher_accepted),
        )
    }

    /// A request one machine sends on the link both let go, which it alone holds yet, while the
    /// other holds both: answered, by the other's own serving, whatever the order the other took
    /// its two links in (`kept_first`) and whichever key is the lower.
    async fn a_request_on_the_link_let_go_is_answered(kept_first: bool) {
        for receiver_lower in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let (lower, higher) = both_ways(dir.path()).await;
            let (receiver, sender) = if receiver_lower {
                (lower, higher)
            } else {
                (higher, lower)
            };
            let (kept, lost) = receiver.kept_and_lost(receiver_lower);
            let order = if kept_first {
                [kept, lost]
            } else {
                [lost, kept]
            };
            for (link, dialled) in order {
                receiver.remote.linked(link, "other".to_owned(), dialled);
            }
            let ((kept, kept_dialled), (lost, lost_dialled)) =
                sender.kept_and_lost(!receiver_lower);
            sender
                .remote
                .linked(lost.clone(), "other".to_owned(), lost_dialled);
            let (remote, taken) = (sender.remote.clone(), lost.clone());
            let sending = tokio::spawn(async move {
                remote
                    .send(
                        &taken,
                        &Message::Machine(MachineMessage::Addresses(Vec::new())),
                    )
                    .await
            });
            // The link kept reaches the sender a moment later.
            tokio::time::sleep(Duration::from_millis(300)).await;
            sender.remote.linked(kept, "other".to_owned(), kept_dialled);

            let sent = tokio::time::timeout(Duration::from_secs(15), sending)
                .await
                .expect("the request is answered")
                .unwrap();
            assert_eq!(
                sent.map_err(|error| error.to_string()),
                Ok(json!({})),
                "kept first: {kept_first}, the receiver's key the lower: {receiver_lower}"
            );
        }
    }

    #[tokio::test]
    async fn a_request_on_a_link_that_lost_as_the_new_one_is_answered_on_the_kept_one() {
        a_request_on_the_link_let_go_is_answered(true).await;
    }

    #[tokio::test]
    async fn a_request_on_a_link_that_lost_as_the_old_one_is_answered_on_the_kept_one() {
        a_request_on_the_link_let_go_is_answered(false).await;
    }

    /// A daemon on temporary folders, with no remote of its own.
    fn a_daemon(dir: &Path) -> Arc<Daemon> {
        let paths = Paths {
            runtime: dir.join("runtime"),
            state: dir.join("state"),
            config: dir.join("config"),
            data: dir.join("data"),
        };
        std::fs::create_dir_all(&paths.config).unwrap();
        let store = flottille_core::store::Store::open_in_memory().unwrap();
        let projects = crate::projects::Projects::open(&paths).unwrap();
        Arc::new(Daemon::new(&paths, store, projects, 0, None))
    }

    #[tokio::test]
    async fn a_delivery_kept_for_a_machine_sent_on_the_link_it_let_go_goes_on_the_kept_one() {
        let dir = tempfile::tempdir().unwrap();
        let twice = dialled_twice(dir.path()).await;
        let daemon = a_daemon(&dir.path().join("daemon"));
        daemon.set_link(Some(Ok(twice.remote.clone())));
        let _ = twice.remote.daemon.set(Arc::downgrade(&daemon));
        let machine: String = twice
            .ours
            .peer()
            .as_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let message = MachineMessage::Addresses(vec!["kept for laptop".to_owned()]);
        daemon
            .write(|store| {
                store
                    .keep_outgoing(&flottille_core::store::Outgoing {
                        seq: 0,
                        id: "delivery-1".to_owned(),
                        machine: machine.clone(),
                        name: "laptop".to_owned(),
                        launch: String::new(),
                        message: serde_json::to_value(&message).unwrap(),
                        back: false,
                        at: 0,
                    })
                    .map(|()| ((), None))
            })
            .unwrap();
        // The other machine saw both links first, let this one go, and serves it still.
        twice.theirs_of_ours.retire(LINKED_ALREADY);
        let on_ours = answering(twice.theirs_of_ours.clone());
        let on_kept = answering(twice.theirs_of_kept.clone());
        // Linked, the link sends what was kept for that machine: turned away there.
        twice
            .remote
            .linked(twice.ours.clone(), "laptop".to_owned(), true);
        tokio::time::sleep(Duration::from_millis(300)).await;
        twice
            .remote
            .linked(twice.kept.clone(), "laptop".to_owned(), false);

        let count = |taken: &std::sync::atomic::AtomicUsize| {
            taken.load(std::sync::atomic::Ordering::SeqCst)
        };
        let until = tokio::time::Instant::now() + Duration::from_secs(10);
        while count(&on_kept) == 0 && tokio::time::Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!((count(&on_ours), count(&on_kept)), (0, 1));
        let kept = daemon.read(|store| store.outgoing(Some(&machine))).unwrap();
        assert_eq!(kept.len(), 0);
    }

    fn git_in(folder: &Path, args: &[&str]) {
        let status = crate::git::blocking(crate::git::own(), folder, args)
            .unwrap()
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }

    #[test]
    fn remote_sessions_spawns_no_git_when_no_project_changed() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = crate::daemon::tests::a_daemon(&dir.path().join("home"), false);
        let link = dir.path().join("link");
        std::fs::create_dir_all(&link).unwrap();
        let (remote, _) = remote_in(&link, 0);
        let mut addresses = Vec::new();
        for name in ["api", "app"] {
            let folder = dir.path().join(name);
            std::fs::create_dir_all(&folder).unwrap();
            git_in(&folder, &["init", "--quiet"]);
            let address = format!("https://forge.example/team/{name}.git");
            git_in(&folder, &["remote", "add", "origin", &address]);
            let project = flottille_core::project::Project::new(
                name,
                folder.clone(),
                vec![".".to_owned()],
                &daemon.paths.data,
            );
            daemon
                .projects
                .lock()
                .unwrap()
                .registry()
                .create(&project)
                .unwrap();
            addresses.push(folder);
        }
        let asked = || {
            remote
                .addresses
                .asked
                .load(std::sync::atomic::Ordering::Relaxed)
        };
        let listed = |remote: &Remote| remote.lists(&daemon).unwrap()["projects"].clone();

        let first = listed(&remote);
        assert_eq!(first.as_array().unwrap().len(), 2, "{first}");
        assert_ne!(first[0]["remotes"], json!(""), "{first}");
        assert_eq!(asked(), 2);
        // Nothing changed: the addresses kept are said again, no git asked.
        assert_eq!(listed(&remote), first);
        assert_eq!(asked(), 2);

        // A remote of one repository changed: that one alone is asked again.
        git_in(
            &addresses[1],
            &[
                "remote",
                "set-url",
                "origin",
                "https://forge.example/team/web.git",
            ],
        );
        let changed = listed(&remote);
        assert_eq!(asked(), 3);
        assert_eq!(changed[0], first[0]);
        assert_ne!(changed[1], first[1], "{changed}");
    }

    #[test]
    fn remote_sessions_writes_nothing_to_the_store_when_the_members_did_not_change() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = crate::daemon::tests::a_daemon(&dir.path().join("home"), false);
        let link = dir.path().join("link");
        std::fs::create_dir_all(&link).unwrap();
        let (remote, _) = remote_in(&link, 0);
        let unlisted = |runners: &[&str]| {
            let runners = runners.iter().map(|runner| (*runner).to_owned()).collect();
            crate::tree::tests::store_accesses(&daemon, || remote.unlist_but(&daemon, runners)).1
        };

        assert_eq!(unlisted(&["aa", "bb"]), 1, "the first list is cut");
        assert_eq!(
            unlisted(&["aa", "bb"]),
            0,
            "the same members: nothing written"
        );
        assert_eq!(unlisted(&["aa"]), 1, "a runner removed: cut again");
        assert_eq!(unlisted(&["aa"]), 0);
    }

    #[test]
    fn a_remote_changed_in_the_main_repository_of_a_worktree_is_noticed() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = crate::daemon::tests::a_daemon(&dir.path().join("home"), false);
        let link = dir.path().join("link");
        std::fs::create_dir_all(&link).unwrap();
        let (remote, _) = remote_in(&link, 0);
        let main = dir.path().join("main");
        std::fs::create_dir_all(&main).unwrap();
        git_in(&main, &["init", "--quiet"]);
        git_in(
            &main,
            &[
                "remote",
                "add",
                "origin",
                "https://forge.example/team/app.git",
            ],
        );
        git_in(
            &main,
            &[
                "-c",
                "user.name=Maya",
                "-c",
                "user.email=maya@example.test",
                "commit",
                "--quiet",
                "--allow-empty",
                "-m",
                "start",
            ],
        );
        let worktree = dir.path().join("worktree");
        git_in(
            &main,
            &[
                "worktree",
                "add",
                "--quiet",
                "--detach",
                worktree.to_str().unwrap(),
            ],
        );
        let project = flottille_core::project::Project::new(
            "app",
            worktree,
            vec![".".to_owned()],
            &daemon.paths.data,
        );
        daemon
            .projects
            .lock()
            .unwrap()
            .registry()
            .create(&project)
            .unwrap();
        let asked = || {
            remote
                .addresses
                .asked
                .load(std::sync::atomic::Ordering::Relaxed)
        };
        let listed = || remote.lists(&daemon).unwrap()["projects"].clone();

        let first = listed();
        assert_eq!(listed(), first);
        assert_eq!(asked(), 1);
        git_in(
            &main,
            &[
                "remote",
                "set-url",
                "origin",
                "https://forge.example/team/web.git",
            ],
        );
        let changed = listed();
        assert_eq!(asked(), 2);
        assert_ne!(changed, first, "{changed}");
    }

    #[test]
    fn a_list_kept_for_a_machine_no_longer_a_runner_is_cut_again() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = crate::daemon::tests::a_daemon(&dir.path().join("home"), false);
        let link = dir.path().join("link");
        std::fs::create_dir_all(&link).unwrap();
        // No member list read: no machine is a runner.
        let (remote, keys) = remote_in(&link, 1);
        let unlisted = || {
            crate::tree::tests::store_accesses(&daemon, || {
                remote.unlist_but(&daemon, vec![hex_of(&keys[0])])
            })
            .1
        };
        assert_eq!(unlisted(), 1);
        assert_eq!(unlisted(), 0);

        // A list of it kept after that cut, by a write that checked its role before the cut.
        remote.kept_for(&keys[0]);
        assert_eq!(unlisted(), 1, "the next call cuts again");
        assert_eq!(unlisted(), 0);
    }

    #[test]
    fn a_session_whose_launch_as_a_child_was_refused_is_listed() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = crate::daemon::tests::a_daemon(&dir.path().join("home"), false);
        std::fs::create_dir_all(dir.path().join("app")).unwrap();
        let project = flottille_core::project::Project::new(
            "app",
            dir.path().join("app"),
            vec![".".to_owned()],
            &daemon.paths.data,
        );
        daemon
            .projects
            .lock()
            .unwrap()
            .registry()
            .create(&project)
            .unwrap();
        // `a`, the daemon's agent, started here; a launch as a child of another machine's agent
        // that named it was refused.
        daemon
            .write(|store| {
                store
                    .record_launch(&flottille_core::store::Launch {
                        way: "in".into(),
                        machine: "aa".into(),
                        launch: "launch-1".into(),
                        caller: "p1".into(),
                        kind: "child".into(),
                        project: "app".into(),
                        state: "refused".into(),
                        request: None,
                        agent: Some("a".into()),
                        workspace: None,
                        workspace_id: None,
                        asked: json!({"from": "laptop"}),
                        at: 1,
                    })
                    .map(|()| ((), None))
            })
            .unwrap();
        let agent = daemon.read(|store| store.agent("a")).unwrap().unwrap();
        assert!(!crate::across::remote_child(&daemon, &agent));

        let listed = try_sessions_of(&daemon).unwrap();
        let ids: Vec<&str> = listed.sessions.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["a"]);
    }
}
