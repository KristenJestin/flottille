//! What rings (#1002, #1003, `docs/design.md`, §11): each new notification of the centre whose
//! settings say it rings (`notification_settings.rs`) plays its sound, and is told either to the window, which draws it as a toast, or
//! to the desktop, as a system notification of its own. Never both, and nothing at all for the
//! session whose page is open in the focused window, on this machine or another of the user's: it
//! is in sight.
//!
//! It rings on the machine the user is at, whichever machine it comes from (#2332): this decides
//! what rings of this machine's and what it says ([`RingSays`]), `rings_across.rs` where, and
//! [`ring_here`] rings it on this one, for this machine or for another alike.
//!
//! The daemon does it, so that it works with the window closed. The window tells its presence
//! (`presence.set`, `presence.rs`): focused or not, and the session it shows. A notification that
//! is answered or read elsewhere (`notifications.changed`) is withdrawn from the desktop.
//!
//! The keeper of the centre (`notifications.rs`) makes the rows; this follows the rows, from the
//! last one at the daemon's start (what waited before is not rung again), so that a notification
//! is rung once whatever the number of events that tell of it.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use flottille_core::notification::{self, Notification};
use flottille_core::notification_settings::{
    DEFAULT_SOUND, DESKTOP_SOUND, Level, NO_SOUND, sound_for,
};
use flottille_core::question::{Choice, Question};
use flottille_core::secrets;
use flottille_link::{PublicKey, RingAct, RingAction, RingSays};
use flottille_protocol::Event;
use flottille_protocol::deeds::Stated;
use flottille_protocol::offers::{NO, Offers};
use flottille_window::instance::{self, Taken};
use futures::FutureExt as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{broadcast, watch};

use crate::daemon::Daemon;
use flottille_core::notification_settings::Settings;

use crate::sounds::Sounds;
use crate::system_notifications::{Desktop, Heard, Hears, Hint, Outgoing, Shown};

/// Whether the user's settings say a notification of this kind in this project rings, quiet hours
/// and Do not disturb aside: the one place #1003's choices plug in.
fn rings(settings: &Settings, kind: &str, project: Option<&str>) -> bool {
    settings.level(kind, project) == Level::Ring
}

/// The machine a notification comes from: `None` for this one.
pub(crate) type Origin = Option<PublicKey>;

/// A notification the desktop shows.
#[derive(Clone)]
pub(crate) struct Showing {
    pub from: Origin,
    pub says: RingSays,
    /// What it offered here.
    offers: Offers,
}

/// A notification of another machine rung in the window, which may say it could not draw it.
pub(crate) struct Toasted {
    pub from: PublicKey,
    pub says: RingSays,
}

/// A notification that was on the desktop and could not be put back on it yet: inside the quiet
/// hours, or, for one of this machine's, before a notification server answers.
struct Held {
    from: Origin,
    says: RingSays,
    /// How many times it was tried.
    tries: u32,
    /// The last input at this machine then: at another, the user logged in, and it is tried anew.
    input: Option<u64>,
}

/// How many times this machine's own is tried again, at each sweep: two minutes, the time a session
/// takes to have its notification server.
const HELD_TRIES: u32 = 24;

/// How far a notification of this machine came on another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Stage {
    /// It is to ring there, and nothing was sent yet: its machine is off, or its turn is to come.
    Due,
    /// Sent, and not known to be taken.
    Sent,
    /// It rang there, or was held there.
    Taken,
    /// It waits for no answer and came while the machine was off: the next ring there counts it.
    Missed,
    /// A ring there said it in its count.
    Counted,
}

/// The other machines each notification of this one is told to.
pub(crate) type ToldTo = HashMap<u64, Vec<(PublicKey, Stage)>>;

/// A notification that is, or was, on the desktop, as the file keeps it across a restart: a daemon
/// that was killed closes those it finds, which nothing answers any more.
#[derive(Clone, Serialize, Deserialize)]
struct OnDesktop {
    from: Origin,
    notification: u64,
    /// The server that shows it and its number there: none once taken off, its machine being off.
    shown: Option<Shown>,
}

/// What the desktop shows, as `desktop.json` keeps it.
#[derive(Default, Serialize, Deserialize)]
struct Screen {
    /// The id of the bus they were shown on.
    bus: Option<String>,
    notifications: Vec<OnDesktop>,
    /// The refusals of an answer, which a file of before does not have.
    #[serde(default)]
    refusals: Vec<(Shown, Page)>,
}

/// The page a click on a notification opens: names only, nothing that was said.
#[derive(Clone, Serialize, Deserialize)]
struct Page {
    from: Origin,
    session: Option<String>,
    bot: bool,
    link: Option<String>,
}

impl Page {
    fn of(from: Origin, says: &RingSays) -> Page {
        Page {
            from,
            session: says.session.clone(),
            bot: says.bot,
            link: says.link.clone(),
        }
    }
}

/// A bot's message and its question that come within this many milliseconds, in one turn, are
/// heard once.
const ONE_HEARING: u64 = 60_000;

/// The last sound a bot's message or question made: what the next of the other kind, in the same
/// turn, does not repeat.
struct Chime {
    kind: String,
    /// The number of the `agent.prompted` event that began the turn it was said in.
    turn: u64,
    at: u64,
}

/// What rings, and what it rang.
pub struct Rings {
    desktop: Desktop,
    sounds: Sounds,
    /// By the server that shows each and its number there.
    pub(crate) shown: Mutex<HashMap<Shown, Showing>>,
    /// The refusals of an answer the desktop shows, each with the page a click on it opens.
    refusals: Mutex<HashMap<Shown, Page>>,
    /// The last ones taken off the desktop, until it says that they are gone: what the user did with
    /// one meanwhile is on its way, and is done or refused aloud, never lost.
    withdrawn: Mutex<VecDeque<(Shown, Showing)>>,
    /// Held to read while the desktop is told of a notification, until its number there is kept: what
    /// it says of a number not known yet waits for it.
    telling: tokio::sync::RwLock<()>,
    /// The notifications of other machines rung in the window here.
    pub(crate) toasted: Mutex<Vec<Toasted>>,
    /// Those of other machines taken off this desktop, their machine being off or this daemon
    /// having stopped: shown again when it says that they still wait.
    pub(crate) off: Mutex<Vec<(PublicKey, u64)>>,
    /// What is to be put back on the desktop later (`after_quiet`).
    held: Mutex<Vec<Held>>,
    /// The notifications of other machines this one took since it started, until they are over: one
    /// said anew, its answer lost, does not ring twice.
    pub(crate) had: Mutex<HashSet<([u8; 32], u64)>>,
    /// What was on the desktop when the daemon before this one stopped, until `run` closes it.
    left: Mutex<Screen>,
    /// The sound each bot's message or question last made, by the bot: kept in memory, so that a
    /// restart between the two lets both ring.
    chimed: Mutex<HashMap<String, Chime>>,
    /// The bus the desktop's notifications are shown on.
    bus: Mutex<Option<String>>,
    /// The notifications of this machine told to others, by their number: kept until each is told
    /// that it is over, across a restart too. What another machine answers is one it was sent.
    told: Mutex<ToldTo>,
    /// How many times each machine said where the user is: they are at it.
    pub(crate) inputs: Mutex<HashMap<[u8; 32], u64>>,
    /// Counts what may change what is to be said of `told`.
    pub(crate) over: watch::Sender<u64>,
    /// The words to another machine go one at a time, in order, each machine's apart.
    lanes: Mutex<HashMap<[u8; 32], Arc<tokio::sync::Mutex<()>>>>,
    /// Where `told.json` and `desktop.json` are, and one write at a time.
    folder: PathBuf,
    writing: Mutex<()>,
    /// One word of another machine about its notifications at a time: that one is over never
    /// overtakes that it rings.
    pub(crate) across: tokio::sync::Mutex<()>,
    /// One change of the settings at a time (`notification_settings.rs`).
    settings: Mutex<()>,
}

impl Rings {
    pub fn new(paths: &flottille_core::paths::Paths) -> Rings {
        let folder = paths.state.join("rings");
        let left: Screen = read(&folder.join(DESKTOP_FILE));
        let off = (left.notifications.iter())
            .filter_map(|one| Some((one.from?, one.notification)))
            .collect();
        Rings {
            desktop: Desktop::new(),
            sounds: Sounds::open(paths),
            shown: Mutex::new(HashMap::new()),
            refusals: Mutex::default(),
            withdrawn: Mutex::default(),
            telling: tokio::sync::RwLock::default(),
            toasted: Mutex::new(Vec::new()),
            off: Mutex::new(off),
            held: Mutex::default(),
            had: Mutex::default(),
            left: Mutex::new(left),
            chimed: Mutex::default(),
            bus: Mutex::new(None),
            told: Mutex::new(read(&folder.join(TOLD_FILE))),
            inputs: Mutex::default(),
            over: watch::Sender::default(),
            lanes: Mutex::new(HashMap::new()),
            folder,
            writing: Mutex::new(()),
            across: tokio::sync::Mutex::new(()),
            settings: Mutex::new(()),
        }
    }

    pub fn settings_lock(&self) -> &Mutex<()> {
        &self.settings
    }

    /// What `notifications.status` says: whether the desktop shows Flottille's notifications.
    pub fn desktop(&self) -> Value {
        let why = self.desktop.why_not();
        json!({"shows": why.is_none(), "why": why, "sound": self.sounds.why_not()})
    }

    /// Whether the desktop has a sound of its own to play.
    pub fn desktop_sounds(&self) -> bool {
        self.desktop.sounds()
    }

    /// Whether the desktop shows, or was just showing, a notification of Flottille's as `shown`.
    fn numbered(&self, shown: &Shown) -> bool {
        self.shown.lock().unwrap().contains_key(shown)
            || self.refusals.lock().unwrap().contains_key(shown)
            || (self.withdrawn.lock().unwrap().iter()).any(|(gone, _)| gone == shown)
    }

    fn shown_as(&self, from: Origin, notification: u64) -> Option<Shown> {
        let shown = self.shown.lock().unwrap();
        shown
            .iter()
            .find(|(_, one)| one.from == from && one.says.notification == notification)
            .map(|(shown, _)| shown.clone())
    }

    /// The turn of a word to the machine of `key`.
    pub(crate) fn lane(&self, key: &PublicKey) -> Arc<tokio::sync::Mutex<()>> {
        let mut lanes = self.lanes.lock().unwrap();
        lanes.entry(*key.as_bytes()).or_default().clone()
    }

    /// The notifications of this machine told to the machine of `key`, the first first.
    pub(crate) fn told_to(&self, key: &PublicKey) -> Vec<(u64, Stage)> {
        let told = self.told.lock().unwrap();
        let mut there: Vec<(u64, Stage)> = (told.iter())
            .filter_map(|(id, there)| {
                let (_, stage) = there.iter().find(|(of, _)| of == key)?;
                Some((*id, *stage))
            })
            .collect();
        there.sort_unstable_by_key(|(id, _)| *id);
        there
    }

    /// The notifications of this machine that are due on another.
    fn due(&self) -> Vec<u64> {
        let told = self.told.lock().unwrap();
        let due =
            (told.iter()).filter(|(_, there)| there.iter().any(|(_, stage)| *stage == Stage::Due));
        due.map(|(id, _)| *id).collect()
    }

    /// The notifications `ids`, over, are due on no machine. What was sent meanwhile stays: its
    /// machine is told that it is over.
    pub(crate) fn forget_due(&self, ids: &[u64]) {
        if ids.is_empty() {
            return;
        }
        self.change_told(|told| {
            for id in ids {
                if let Some(there) = told.get_mut(id) {
                    there.retain(|(_, stage)| *stage != Stage::Due);
                }
            }
        });
    }

    /// Whether a notification of this machine is on a screen, here or on another machine.
    pub(crate) fn on_a_screen(&self, id: u64) -> bool {
        let told = self.told.lock().unwrap();
        let there = (told.get(&id))
            .is_some_and(|there| there.iter().any(|(_, stage)| *stage == Stage::Taken));
        drop(told);
        there || self.shown_as(None, id).is_some()
    }

    /// Changes whom the notifications of this machine were told to, and keeps it.
    pub(crate) fn change_told(&self, change: impl FnOnce(&mut ToldTo)) {
        let _one = self.writing.lock().unwrap();
        let mut told = self.told.lock().unwrap();
        let before = told.clone();
        change(&mut told);
        told.retain(|_, there| !there.is_empty());
        if *told != before {
            self.write(TOLD_FILE, &*told);
        }
    }

    /// Keeps what the desktop shows, and what it is to show again.
    pub(crate) fn keep_screen(&self) {
        let _one = self.writing.lock().unwrap();
        let mut notifications: Vec<OnDesktop> = {
            let shown = self.shown.lock().unwrap();
            let on = shown.iter().map(|(shown, one)| OnDesktop {
                from: one.from,
                notification: one.says.notification,
                shown: Some(shown.clone()),
            });
            on.collect()
        };
        for (from, notification) in self.off.lock().unwrap().iter() {
            notifications.push(OnDesktop {
                from: Some(*from),
                notification: *notification,
                shown: None,
            });
        }
        for held in self.held.lock().unwrap().iter() {
            if held.from.is_none() {
                notifications.push(OnDesktop {
                    from: None,
                    notification: held.says.notification,
                    shown: None,
                });
            }
        }
        let mut refusals: Vec<(Shown, Page)> = {
            let refusals = self.refusals.lock().unwrap();
            let on = refusals.iter();
            on.map(|(shown, page)| (shown.clone(), page.clone()))
                .collect()
        };
        // Not taken back yet: a daemon killed now leaves them to the next.
        {
            let left = self.left.lock().unwrap();
            notifications.extend(left.notifications.iter().cloned());
            refusals.extend(left.refusals.iter().cloned());
        }
        let bus = self.bus.lock().unwrap().clone();
        let screen = Screen {
            bus,
            notifications,
            refusals,
        };
        self.write(DESKTOP_FILE, &screen);
    }

    fn write(&self, name: &str, value: &impl Serialize) {
        let file = self.folder.join(name);
        let written = std::fs::create_dir_all(&self.folder)
            .and_then(|()| crate::link::write_json(&file, value));
        if let Err(error) = written {
            eprintln!("flottille daemon: {} was not kept: {error}", file.display());
        }
    }

    /// Whether this machine was told of this notification of another's and nothing ended it.
    pub(crate) fn knows(&self, from: Origin, notification: u64) -> bool {
        self.shown_as(from, notification).is_some()
            || (self.toasted.lock().unwrap().iter())
                .any(|one| Some(one.from) == from && one.says.notification == notification)
    }

    /// Whether another machine's notification of the page `link` (an outside service's incident,
    /// which each machine reads by itself) is on this one's screen.
    fn tells_of(&self, link: &str) -> bool {
        let of = |says: &RingSays| says.link.as_deref() == Some(link);
        self.shown.lock().unwrap().values().any(|one| of(&one.says))
            || (self.toasted.lock().unwrap().iter()).any(|one| of(&one.says))
    }
}

/// How many notifications taken off the desktop are kept, for a server that never says they are gone.
const WITHDRAWN_MOST: usize = 16;

const DESKTOP_FILE: &str = "desktop.json";
const TOLD_FILE: &str = "told.json";

/// What a file of the rings holds; nothing when it is missing or broken: it only spares the user a
/// notification left on a screen.
fn read<T: Default + serde::de::DeserializeOwned>(file: &Path) -> T {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    serde_json::from_str(&text).unwrap_or_default()
}

/// What is done with what the desktop tells back.
pub(crate) fn hears_of(daemon: &Arc<Daemon>) -> Hears {
    let daemon = daemon.clone();
    Arc::new(move |heard| {
        let daemon = daemon.clone();
        async move { on_heard(&daemon, heard).await }.boxed()
    })
}

/// Follows the centre until the daemon stops, from the notification numbered `from`.
pub async fn run(
    daemon: Arc<Daemon>,
    mut live: broadcast::Receiver<Event>,
    mut from: u64,
    mut stopping: watch::Receiver<bool>,
) {
    let hears = hears_of(&daemon);
    // Said at the start when the desktop shows nothing, and kept for Settings.
    daemon.rings.desktop.connect(&hears).await;
    take_back(&daemon, &hears).await;
    loop {
        let wakes = tokio::select! {
            received = live.recv() => match received {
                Ok(event) => event.name == "notifications.changed",
                // Events were missed: the store has the rows.
                Err(broadcast::error::RecvError::Lagged(_)) => true,
                Err(broadcast::error::RecvError::Closed) => return,
            },
            _ = async { let _ = stopping.wait_for(|stopping| *stopping).await; } => {
                // Those of other machines, which show them again once this one is back.
                crate::rings_across::take_off(&daemon, |_| true).await;
                return;
            }
        };
        if wakes {
            follow(&daemon, &hears, &mut from).await;
        }
    }
}

/// Closes what the daemon before this one left on the desktop, whose buttons nothing answers any
/// more; this machine's own that still wait are shown again, with no sound. Those of another
/// machine are, once it says that they wait. A refusal stays, with what the user had written: a
/// click on it opens its page still.
async fn take_back(daemon: &Arc<Daemon>, hears: &Hears) {
    let bus = daemon.rings.desktop.bus().await;
    let left = std::mem::take(&mut *daemon.rings.left.lock().unwrap());
    if bus.is_some() && bus == left.bus {
        for shown in left
            .notifications
            .iter()
            .filter_map(|one| one.shown.as_ref())
        {
            daemon.rings.desktop.close(shown).await;
        }
        (daemon.rings.refusals.lock().unwrap()).extend(left.refusals);
    }
    *daemon.rings.bus.lock().unwrap() = bus;
    let own: Vec<u64> = (left.notifications.iter())
        .filter(|one| one.from.is_none())
        .map(|one| one.notification)
        .collect();
    if left.notifications.is_empty() {
        return;
    }
    let rows = daemon.read(|store| store.notifications_of(&own));
    for (row, source) in rows.unwrap_or_default() {
        if waits(&row) {
            let says = says_of(daemon, &row, &source);
            if !show_again(daemon, hears, None, &says).await {
                hold(daemon, None, says, 1);
            }
        }
    }
    daemon.rings.keep_screen();
}

/// Keeps what is to be put back on the desktop later; one of another machine is still off it.
fn hold(daemon: &Daemon, from: Origin, says: RingSays, tries: u32) {
    if let Some(from) = from {
        let one = (from, says.notification);
        daemon.rings.off.lock().unwrap().push(one);
    }
    daemon.rings.held.lock().unwrap().push(Held {
        from,
        says,
        tries,
        input: daemon.presence.input(),
    });
}

/// The notifications of the other machines `of` says are held no more: their machine is off, or
/// they are over.
pub(crate) fn let_go(daemon: &Daemon, of: impl Fn(&PublicKey, u64) -> bool) {
    let mut held = daemon.rings.held.lock().unwrap();
    held.retain(|one| !(one.from).is_some_and(|from| of(&from, one.says.notification)));
}

/// Puts back on the desktop what is held, once the quiet hours are over: what still waits.
pub fn after_quiet(daemon: &Arc<Daemon>) {
    let input = daemon.presence.input();
    let due = move |one: &Held| one.tries < HELD_TRIES || one.input != input;
    if !daemon.rings.held.lock().unwrap().iter().any(due)
        || crate::notification_settings::muted(&crate::notification_settings::load(&daemon.paths))
    {
        return;
    }
    let daemon = daemon.clone();
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        return;
    };
    runtime.spawn(async move {
        let _one = daemon.rings.across.lock().await;
        let hears = hears_of(&daemon);
        let held = {
            let mut held = daemon.rings.held.lock().unwrap();
            let (held_now, rest) = std::mem::take(&mut *held).into_iter().partition(due);
            *held = rest;
            let held_now: Vec<Held> = held_now;
            held_now
        };
        for one in held {
            let tries = if one.input == input { one.tries } else { 0 };
            let (from, says) = (one.from, one.says);
            let id = says.notification;
            if let Some(from) = from {
                (daemon.rings.off.lock().unwrap()).retain(|one| *one != (from, id));
            } else {
                let rows = daemon.read(|store| store.notifications_of(&[id]));
                if !rows.is_ok_and(|rows| rows.iter().any(|(row, _)| waits(row))) {
                    continue;
                }
            }
            if !show_again(&daemon, &hears, from, &says).await {
                match from {
                    // The machine it comes from says it again.
                    Some(from) => daemon.rings.off.lock().unwrap().push((from, id)),
                    None => hold(&daemon, None, says, tries + 1),
                }
            }
        }
        daemon.rings.keep_screen();
    });
}

/// Shows on the desktop, with no sound, what was on it before; inside the quiet hours it is held
/// until they end. Whether it is taken.
pub(crate) async fn show_again(
    daemon: &Arc<Daemon>,
    hears: &Hears,
    from: Origin,
    says: &RingSays,
) -> bool {
    let settings = crate::notification_settings::load(&daemon.paths);
    if crate::notification_settings::muted(&settings) {
        hold(daemon, from, says.clone(), 0);
        return true;
    }
    to_the_desktop(daemon, hears, from, says, 0, false).await
}

/// Rings the rows that came after `from`, and withdraws those shown, here or on another machine,
/// that were answered or read.
async fn follow(daemon: &Arc<Daemon>, hears: &Hears, from: &mut u64) {
    let open: Vec<u64> = {
        let shown = daemon.rings.shown.lock().unwrap();
        let here = shown.values().filter(|one| one.from.is_none());
        here.map(|one| one.says.notification).collect()
    };
    let read = daemon.read(|store| {
        Ok((
            store.notifications_since(*from, 100)?,
            store.notifications_of(&open)?,
        ))
    });
    let Ok((new, kept)) = read else {
        return;
    };
    for (notification, source) in new {
        *from = (*from).max(notification.id);
        // Answered before it rang: nothing to tell.
        if !waits(&notification) {
            continue;
        }
        ring(daemon, hears, &notification, &source).await;
    }
    for (notification, _) in &kept {
        if !waits(notification) {
            withdraw(daemon, None, notification.id).await;
        }
    }
    // A machine that stays off is not told of what is over before it came to it.
    let due = daemon.rings.due();
    if !due.is_empty()
        && let Ok(rows) = daemon.read(|store| store.notifications_of(&due))
    {
        let mut over = due;
        over.retain(|id| !rows.iter().any(|(row, _)| row.id == *id && waits(row)));
        daemon.rings.forget_due(&over);
    }
    // Those told to other machines are looked at by each one's task (`rings_across::keep_told`).
    daemon.rings.over.send_modify(|count| *count += 1);
}

/// Whether a notification is neither answered nor read.
pub(crate) fn waits(notification: &Notification) -> bool {
    !notification.resolved && notification.read_at.is_none()
}

/// A notification that is new: rung where the user is.
async fn ring(daemon: &Arc<Daemon>, hears: &Hears, notification: &Notification, source: &str) {
    let settings = crate::notification_settings::load(&daemon.paths);
    if !rings(
        &settings,
        &notification.kind,
        notification.project.as_deref(),
    ) {
        return;
    }
    // The session whose page is open in a focused window is in sight: it rings nothing.
    if notification
        .session
        .as_deref()
        .is_some_and(|session| crate::presence::in_sight(daemon, session))
    {
        return;
    }
    let mut says = says_of(daemon, notification, source);
    says.silent = heard_already(daemon, notification, &settings);
    crate::rings_across::ring(daemon, hears, says).await;
}

/// Whether a bot's message or question comes after the sound of the other kind, in the same turn
/// and within a minute: what a bot tells and asks at once is heard once, the second shown as ever
/// and with no sound. A sound is counted only if this machine's settings give it one (a kind
/// turned off, the quiet hours and Do not disturb give none); where it rings is judged there.
fn heard_already(daemon: &Daemon, notification: &Notification, settings: &Settings) -> bool {
    if !matches!(notification.kind.as_str(), "told" | "question") {
        return false;
    }
    let (Some(bot), Some(seq)) = (
        notification.session.as_deref(),
        notification.event.or(notification.question),
    ) else {
        return false;
    };
    let began = daemon.read(|store| store.agent_events_named_before(bot, "agent.prompted", seq, 1));
    let turn = began
        .ok()
        .and_then(|found| found.first().map(|event| event.seq));
    let turn = turn.unwrap_or(0);
    let mut chimed = daemon.rings.chimed.lock().unwrap();
    if let Some(first) = chimed.get(bot)
        && first.turn == turn
        && first.kind != notification.kind
        && notification.at.saturating_sub(first.at) <= ONE_HEARING
    {
        return true;
    }
    if settings.sound_of(&notification.kind).is_some()
        && !crate::notification_settings::muted(settings)
    {
        let chime = Chime {
            kind: notification.kind.clone(),
            turn,
            at: notification.at,
        };
        chimed.insert(bot.to_owned(), chime);
    }
    false
}

/// Rings here a notification of this machine (`from` none) or of another: its sound, and then the
/// window's or the desktop's. The machine it comes from judged that its kind and its project ring;
/// the quiet hours, Do not disturb and the sound are this one's. Whether it is taken: false only when
/// nothing here could show it.
pub(crate) async fn ring_here(
    daemon: &Arc<Daemon>,
    hears: &Hears,
    from: Origin,
    says: &RingSays,
) -> bool {
    let settings = crate::notification_settings::load(&daemon.paths);
    if from.is_some() {
        if daemon.rings.knows(from, says.notification) {
            return true;
        }
        // An incident this machine reads of itself rings as its own.
        if let Some(link) = &says.link
            && daemon
                .read(|store| store.unresolved_notifications(&says.kind))
                .is_ok_and(|open| {
                    let source = format!("{}{link}", crate::incidents::SOURCE);
                    open.contains(&source)
                })
        {
            return true;
        }
    }
    if says
        .link
        .as_deref()
        .is_some_and(|link| daemon.rings.tells_of(link))
    {
        return true;
    }
    let focused = daemon.presence.focused();
    // Inside the quiet hours, or with Do not disturb on, it waits in the centre and is counted:
    // the first ring after them says how many.
    if crate::notification_settings::muted(&settings) {
        // Kept in the store: the next ring says it, whether the daemon restarted meanwhile.
        let count = says.missed + 1;
        let _ = daemon.read(|store| (0..count).try_for_each(|_| store.hold_notification()));
        return true;
    }
    let waited = daemon
        .read(|store| store.take_held_notifications())
        .unwrap_or(0);
    let sound = settings.sound_of(&says.kind).filter(|_| !says.silent);
    // The desktop's own sound comes with its notification: with a window focused there is none,
    // and Flottille's default stands in for its kind, as where the desktop plays no sound.
    let desktop_s =
        sound == Some(DESKTOP_SOUND) && focused.is_empty() && daemon.rings.desktop_sounds();
    if let Some(sound) = sound
        && !desktop_s
    {
        play(daemon, sound, &says.kind, settings.volume());
    }
    // One at a time, as Flottille's: one that rings while a sound plays has none.
    let hinted = desktop_s && daemon.rings.sounds.desktop_plays();
    if !focused.is_empty() {
        let machine = from.map(|from| crate::rings_across::name_of(daemon, &from));
        // Kept first: the window may answer that it could not draw it at once.
        if let Some(from) = from {
            daemon.rings.toasted.lock().unwrap().push(Toasted {
                from,
                says: says.clone(),
            });
        }
        let _ = daemon.emit(
            "notification.rang",
            json!({
                "id": says.notification,
                "in": "window",
                "machine": machine,
                "kind": says.kind,
                "session": says.session.as_ref().map(|id| row_of(id, machine.as_deref())),
                "project": says.project,
                "workspace": says.workspace,
                "title": title_here(says, machine.as_deref()),
                "excerpt": says.excerpt,
                "needs_you": says.needs_you,
                "request": says.request,
                "whole": says.whole,
                "words": says.words,
                "question": says.question,
                "event": says.event,
                "offers": says.offers,
                "waited": waited,
                "missed": says.missed,
            }),
        );
        return true;
    }
    let shown = to_the_desktop(daemon, hears, from, says, waited, hinted).await;
    // The desktop left meanwhile: the sound still tells the user.
    if hinted && !shown {
        daemon.rings.sounds.desktop_did_not();
        play(daemon, DESKTOP_SOUND, &says.kind, settings.volume());
    }
    shown
}

/// The title of a notification here: one of another machine names it, as the bell does (two machines
/// may have a request #3), but a bot's message, titled by the bot wherever it runs.
fn title_here(says: &RingSays, machine: Option<&str>) -> String {
    let title = match says.resets_at {
        Some(at) => flottille_core::provider::reset_retold(&says.title, at),
        None => says.title.clone(),
    };
    match machine.filter(|_| says.kind != "told") {
        Some(machine) => format!("{title} · {machine}"),
        None => title,
    }
}

/// A session as this machine's windows name it: its id, `<id>@<machine>` for another machine's.
fn row_of(id: &str, machine: Option<&str>) -> String {
    match machine {
        Some(machine) => format!("{id}@{machine}"),
        None => id.to_owned(),
    }
}

/// What a notification of this machine says wherever it rings, masked with the daemon's secrets.
pub(crate) fn says_of(daemon: &Arc<Daemon>, notification: &Notification, source: &str) -> RingSays {
    let bot = notification
        .session
        .as_deref()
        .and_then(|id| daemon.read(|store| store.bot(id)).ok().flatten());
    // A bot's message: its name, the start of what it said, its face.
    let told = bot.as_ref().filter(|_| notification.kind == "told");
    let name = bot.as_ref().map(|bot| masked(&bot.name));
    let expression = (bot.as_ref()).map(|bot| crate::bots::expression(daemon, &bot.id));
    let place = match told {
        Some(_) => String::new(),
        None => place_of(daemon, notification),
    };
    // An agent's text is said in plain words, as the window says it; a request's call as it is.
    let mut said = notification::shown(&notification.kind, &notification.excerpt);
    let mut markup = None;
    if let Some((questions, _)) = asked_of(daemon, notification) {
        let asked = notification::Asked::of(&questions);
        if masked(&asked.plain) == asked.plain {
            let place = notification::escaped(&masked(&place));
            markup = Some(under(&place, &asked.marked));
        }
        said = asked.plain;
    } else if let Some((text, most)) = written_of(daemon, notification, source) {
        let words = notification::Words::of(&masked(&text));
        // Not from the excerpt, whose words, reduced once, would be read as Markdown again.
        said = notification::cut(&words.plain, most);
        // A secret its marks cut in two is one again in its plain words, masked there.
        if masked(&words.plain) == words.plain {
            let place = notification::escaped(&masked(&place));
            markup = Some(under(&place, &words.marked(most)));
        }
    }
    let (offers, whole) = offered(daemon, notification, name.as_deref());
    // A request is said in the words of its card.
    let stated = notification
        .request
        .and_then(|number| asked_in_words(daemon, number));
    let (mut title, mut excerpt) = (notification.title.clone(), notification.excerpt.clone());
    if let Some((asks, does)) = stated {
        said.clone_from(&does);
        (title, excerpt) = (asks, does);
    }
    if let Some(whole) = &whole {
        said.clone_from(&whole.text);
    } else if let Some(link) = &notification.link {
        said = format!("{said}\n{link}");
    }
    RingSays {
        notification: notification.id,
        kind: notification.kind.clone(),
        session: notification.session.clone(),
        bot: bot.is_some(),
        project: notification.project.clone(),
        workspace: notification.workspace.clone(),
        title: (told.and(name.clone())).unwrap_or_else(|| masked(&title)),
        excerpt,
        body: masked(&under(&place, &said)),
        markup,
        needs_you: notification.needs_you,
        offers,
        request: notification.request,
        question: notification.question,
        event: notification.event,
        link: notification.link.clone(),
        resets_at: match notification.kind == "usage_limit" {
            true => crate::quota::reset_told(daemon, notification.id),
            false => None,
        },
        image: (bot.as_ref())
            .zip(expression)
            .and_then(|(bot, expression)| face_of(daemon, bot, expression)),
        expression: expression.map(str::to_owned),
        words: whole.as_ref().and_then(|whole| whole.words.clone()),
        whole: whole.map(|whole| whole.text),
        again: false,
        silent: false,
        missed: 0,
    }
}

/// What a notification of this machine offers beside opening it, the one answer every client draws
/// (`docs/protocol.md`, `notifications.list`), and what it says whole, on which alone a request has
/// Allow and a question is answered. A request has Deny too; a question its choices and a written
/// answer, when it is one alone with one choice to make; a message of a bot, `bot` its name, one
/// back.
pub(crate) fn offered(
    daemon: &Daemon,
    notification: &Notification,
    bot: Option<&str>,
) -> (Offers, Option<Whole>) {
    if let Some(number) = notification.request {
        let whole = whole_of(daemon, number);
        let offers = Offers {
            button: stated_of(daemon, number).map(|stated| stated.button),
            ..Offers::request(whole.is_some())
        };
        return (offers, whole);
    }
    if let ("told", Some(bot)) = (notification.kind.as_str(), bot) {
        return (Offers::message(bot), None);
    }
    // One that is masked is answered on its card: a choice is sent back as it was asked.
    let Some((questions, false)) = asked_of(daemon, notification) else {
        return (Offers::default(), None);
    };
    let asked = notification::Asked::of(&questions);
    // A secret its marks cut in parts is whole again without them.
    if !asked.whole || masked(&asked.plain) != asked.plain {
        return (Offers::default(), None);
    }
    let whole = Whole {
        text: asked.plain,
        words: None,
    };
    let offers = match &questions[..] {
        [only] if !only.multiple => {
            Offers::question(only.options.iter().map(|o| o.label.clone()).collect())
        }
        _ => None,
    };
    (offers.unwrap_or_default(), Some(whole))
}

/// The questions a notification is of, masked, and whether that changed them.
fn asked_of(daemon: &Daemon, notification: &Notification) -> Option<(Vec<Question>, bool)> {
    let event = event_of(daemon, notification.question?)?;
    let asked = flottille_core::question::of(&event.data);
    let said: Vec<Question> = asked
        .iter()
        .map(|asked| Question {
            question: masked(&asked.question),
            options: (asked.options.iter())
                .map(|choice| Choice {
                    label: masked(&choice.label),
                    description: choice.description.as_deref().map(masked),
                })
                .collect(),
            multiple: asked.multiple,
        })
        .collect();
    let changed = said != asked;
    Some((said, changed))
}

/// Plays a sound for a notification of `kind`, which nothing waits for; the desktop's own is the
/// default here, and `DEFAULT_SOUND` the default sound of the kind.
fn play(daemon: &Arc<Daemon>, sound: &str, kind: &str, volume: f32) {
    let sound = match sound {
        DESKTOP_SOUND => DEFAULT_SOUND,
        sound => sound,
    };
    let sound = sound_for(sound, kind).to_owned();
    let daemon = daemon.clone();
    tokio::spawn(async move { daemon.rings.sounds.play(&sound, volume).await });
}

/// The sound the user just chose for `kind` (empty for every kind: the default's), heard
/// once at the volume set: what they asked for now is not muted by the quiet hours nor Do not
/// disturb. The desktop's is heard with a notification of its own, which it does not keep.
pub fn preview(daemon: &Arc<Daemon>, sound: &str, kind: &str, volume: f32) {
    if sound == NO_SOUND || volume <= 0.0 {
        return;
    }
    if sound != DESKTOP_SOUND || !daemon.rings.desktop_sounds() {
        play(daemon, sound, kind, volume);
        return;
    }
    if !daemon.rings.sounds.desktop_plays() {
        return;
    }
    let (daemon, kind) = (daemon.clone(), kind.to_owned());
    tokio::spawn(async move {
        let outgoing = Outgoing {
            summary: "Flottille".into(),
            body: "This is the sound of your desktop.".into(),
            sounds: true,
            passes: true,
            ..Outgoing::default()
        };
        let hears = hears_of(&daemon);
        let shown = daemon.rings.desktop.notify(&hears, &outgoing).await;
        if shown.is_none() {
            daemon.rings.sounds.desktop_did_not();
            play(&daemon, DESKTOP_SOUND, &kind, volume);
        }
    });
}

/// A notification told to the desktop, with what it offers: Deny alone while a confined command may
/// be what answers on the bus. Where the kernel gives it no private mount namespace, or the
/// bus found at the start was replaced, a run could own the server's name and click Allow on
/// its own request, or write in the user's name (`docs/vault.md`, "The gaps").
/// `sounds` asks for the desktop's own sound. Answers whether the desktop shows it.
pub(crate) async fn to_the_desktop(
    daemon: &Arc<Daemon>,
    hears: &Hears,
    from: Origin,
    says: &RingSays,
    waited: usize,
    sounds: bool,
) -> bool {
    let offers = match bus_reachable_by_runs() {
        true => Offers {
            deny: says.offers.deny,
            ..Offers::default()
        },
        false => says.offers.clone(),
    };
    let machine = from.map(|from| crate::rings_across::name_of(daemon, &from));
    let outgoing = Outgoing {
        summary: title_here(says, machine.as_deref()),
        body: waited_lines(&says.body, waited, says.missed),
        markup: (says.markup.as_ref()).map(|body| waited_lines(body, waited, says.missed)),
        image: picture_of(daemon, says),
        buttons: buttons_of(&offers),
        written: offers.written.clone(),
        hints: hints_of(says, machine),
        stays: says.needs_you,
        sounds,
        passes: false,
    };
    let telling = daemon.rings.telling.read().await;
    let Some(shown) = daemon.rings.desktop.notify(hears, &outgoing).await else {
        return false;
    };
    daemon.rings.shown.lock().unwrap().insert(
        shown,
        Showing {
            from,
            says: says.clone(),
            offers,
        },
    );
    drop(telling);
    let bus = daemon.rings.desktop.bus().await;
    *daemon.rings.bus.lock().unwrap() = bus;
    daemon.rings.keep_screen();
    true
}

/// The key of the button of a choice, its place after it.
const CHOICE: &str = "choice-";

/// The buttons of what is offered, but Open and the field the user writes in.
fn buttons_of(offers: &Offers) -> Vec<(String, String)> {
    let button = |key: &str, label: &str| (key.to_owned(), label.to_owned());
    let mut buttons = Vec::new();
    if offers.allow {
        buttons.push(button("allow", offers.allow_said()));
    }
    if offers.deny {
        buttons.push(button("deny", NO));
    }
    let choices = offers.choices.iter().enumerate();
    buttons.extend(choices.map(|(at, label)| button(&format!("{CHOICE}{at}"), label)));
    buttons
}

/// What a button of a notification answers: only one that it offered.
fn answer_of(offers: &Offers, key: &str) -> Option<RingAction> {
    match key {
        "allow" if offers.allow => Some(RingAction::Allow),
        "deny" if offers.deny => Some(RingAction::Deny),
        key => {
            let at: usize = key.strip_prefix(CHOICE)?.parse().ok()?;
            offers.choices.get(at).cloned().map(RingAction::Choose)
        }
    }
}

/// What a notification is, for a program that reads its hints (`docs/design.md`, §11), of the
/// `machine` it comes from when it is another: names and numbers only, nothing its body does not say.
fn hints_of(says: &RingSays, machine: Option<String>) -> Vec<(&'static str, Hint)> {
    let message = says.kind == "told";
    let kind = if message { "message" } else { &says.kind };
    let words = [
        ("x-flottille-kind", Some(kind.to_owned())),
        ("x-flottille-session", says.session.clone()),
        ("x-flottille-bot", says.session.clone().filter(|_| says.bot)),
        ("x-flottille-machine", machine),
        ("x-flottille-expression", says.expression.clone()),
        ("category", message.then(|| "im.received".to_owned())),
    ];
    let numbers = [
        ("x-flottille-request", says.request),
        ("x-flottille-question", says.question),
        ("x-flottille-message", says.event),
    ];
    let words = words
        .into_iter()
        .map(|(name, word)| (name, word.map(Hint::Word)));
    let numbers = numbers
        .into_iter()
        .map(|(name, number)| (name, number.map(Hint::Number)));
    words
        .chain(numbers)
        .filter_map(|(name, value)| Some((name, value?)))
        .collect()
}

/// The event `seq` of this machine.
fn event_of(daemon: &Daemon, seq: u64) -> Option<Event> {
    daemon
        .read(|store| store.events_after(seq.saturating_sub(1), 1))
        .ok()?
        .into_iter()
        .find(|event| event.seq == seq)
}

/// What an agent wrote that a notification says the start of, as it wrote it, and the most of it
/// that is said: a bot's message, a report.
fn written_of(
    daemon: &Daemon,
    notification: &Notification,
    source: &str,
) -> Option<(String, usize)> {
    let of_event = || source.strip_prefix("event:")?.parse().ok();
    let (seq, most) = match notification.kind.as_str() {
        "told" => (notification.event?, notification::BODY),
        "report" => (of_event()?, notification::EXCERPT),
        _ => return None,
    };
    let event = event_of(daemon, seq)?;
    Some((event.data["text"].as_str()?.to_owned(), most))
}

/// The side, in pixels, of the bot's face a notification shows.
const FACE_SIDE: u32 = 96;

/// The bot's face with its expression of the moment, or its picture, as a PNG in base64: `None`
/// for a colour or an icon, which there is no picture of.
fn face_of(daemon: &Daemon, bot: &flottille_core::bot::Bot, expression: &str) -> Option<String> {
    use base64::Engine as _;
    use flottille_core::bot::Look;
    let bytes = match &bot.look {
        Look::Face { .. } => crate::bot_face::drawn(&bot.look, expression, FACE_SIDE)?,
        Look::Picture(true) => daemon.read(|store| store.bot_picture(&bot.id)).ok()??,
        _ => return None,
    };
    Some(base64::engine::general_purpose::STANDARD.encode(bytes))
}

/// The picture of a notification as a file of the daemon's runtime folder, which the desktop
/// reads: one for each expression, so that what is on the screen keeps its own.
fn picture_of(daemon: &Daemon, says: &RingSays) -> Option<std::path::PathBuf> {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(says.image.as_ref()?)
        .ok()?;
    let folder = daemon.paths.runtime.join("faces");
    std::fs::create_dir_all(&folder).ok()?;
    let expression = says.expression.as_deref().unwrap_or_default();
    let file = folder.join(format!("{}-{expression}.png", says.session.as_ref()?));
    std::fs::write(&file, bytes).ok()?;
    Some(file)
}

/// Whether a confined command may reach the session bus: the kernel gives no private mount
/// namespace, or what is at the bus's path is not what the daemon found at its start.
fn bus_reachable_by_runs() -> bool {
    !crate::confine::private_mounts() || crate::confine::bus_replaced()
}

/// A request or a question a notification says whole.
pub(crate) struct Whole {
    pub text: String,
    /// What names the words of a request it says (`Request::words`).
    words: Option<String>,
}

/// What request `number` does, as its card says it: none for one of a version of before.
pub(crate) fn stated_of(daemon: &Daemon, number: u64) -> Option<Stated> {
    let request = daemon.read(|store| store.request(number)).ok().flatten()?;
    Stated::of(request.deed.as_ref()?)
}

/// How request `number` is said elsewhere than on its card: its title, then what it does over the
/// start of its call, for one that is not said whole.
pub(crate) fn asked_in_words(daemon: &Daemon, number: u64) -> Option<(String, String)> {
    let request = daemon.read(|store| store.request(number)).ok().flatten()?;
    let stated = Stated::of(request.deed.as_ref()?)?;
    let call = ["line", "path", "url"]
        .iter()
        .find_map(|name| request.shown[*name].as_str())
        .map(notification::excerpt);
    let said: Vec<String> = [Some(stated.does), call]
        .into_iter()
        .flatten()
        .filter(|said| !said.is_empty())
        .collect();
    Some((masked(&stated.title), masked(&said.join("\n"))))
}

/// The call of request `number` and its reasons, when they can be said whole
/// (`notification::whole`), masked with the daemon's secrets too.
fn whole_of(daemon: &Daemon, number: u64) -> Option<Whole> {
    let request = daemon.read(|store| store.request(number)).ok().flatten()?;
    let text = flottille_core::notification::whole(&request)?;
    (masked(&text) == text).then(|| Whole {
        words: Some(request.words()),
        text,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Unshown {
    id: u64,
    /// The machine it comes from, as `notification.rang` said it: this one when left out.
    #[serde(default)]
    machine: Option<String>,
}

/// `notifications.unshown {"id", "machine"?}`: answered at once, the desktop told after.
pub fn unshown_asked(
    daemon: &Arc<Daemon>,
    params: Value,
) -> Result<Value, crate::projects::Failure> {
    let asked: Unshown = serde_json::from_value(params)
        .map_err(|error| crate::projects::Failure::new("invalid-params", error.to_string()))?;
    let daemon = daemon.clone();
    tokio::spawn(async move {
        let done = match &asked.machine {
            None => unshown(&daemon, asked.id).await,
            Some(machine) => {
                crate::rings_across::unshown(&daemon, machine, asked.id).await;
                Ok(())
            }
        };
        if let Err(error) = done {
            eprintln!(
                "flottille daemon: notification {} not shown: {error}",
                asked.id
            );
        }
    });
    Ok(json!({}))
}

/// The window could not draw the toast of `notification` (it lost the focus before it came):
/// the desktop shows it instead, with no second sound (`notifications.unshown`).
pub async fn unshown(daemon: &Arc<Daemon>, notification: u64) -> flottille_core::Result<()> {
    let found = daemon.read(|store| store.notifications_of(&[notification]))?;
    let Some((notification, source)) = found.into_iter().next() else {
        return Ok(());
    };
    if waits(&notification) && daemon.rings.shown_as(None, notification.id).is_none() {
        let says = says_of(daemon, &notification, &source);
        show_undrawn(daemon, None, &says).await;
    }
    Ok(())
}

/// The desktop shows what the window could not draw, unless the settings, which may have changed
/// since the window was told, hold it now.
pub(crate) async fn show_undrawn(daemon: &Arc<Daemon>, from: Origin, says: &RingSays) {
    let settings = crate::notification_settings::load(&daemon.paths);
    if (from.is_some() || rings(&settings, &says.kind, says.project.as_deref()))
        && !crate::notification_settings::muted(&settings)
    {
        to_the_desktop(daemon, &hears_of(daemon), from, says, 0, false).await;
    }
}

/// A text, masked with the daemon's secrets as every text an agent or the user gave is: what the
/// desktop is told, which its server may keep in a history, is never a secret.
pub(crate) fn masked(text: &str) -> String {
    let env: BTreeMap<_, _> = std::env::vars_os().collect();
    secrets::mask(text, &env)
}

/// `body`, and what waited in the quiet hours and while this machine was off.
fn waited_lines(body: &str, quiet: usize, away: usize) -> String {
    waited_line(waited_line(body.to_owned(), quiet, "quiet"), away, "away")
}

/// What a ring says of the others that waited: `3 new while quiet` after the quiet hours, `3 new
/// while away` on a machine that was off.
fn waited_line(body: String, waited: usize, why: &str) -> String {
    match waited {
        0 => body,
        waited if body.is_empty() => format!("{waited} new while {why}"),
        waited => format!("{body}\n{waited} new while {why}"),
    }
}

/// The project and the session a notification is of, on one line.
fn place_of(daemon: &Daemon, notification: &Notification) -> String {
    let session = notification
        .session
        .as_deref()
        .and_then(|id| daemon.read(|store| store.agent(id)).ok().flatten())
        .and_then(|agent| {
            agent
                .title
                .or(agent.brief)
                .map(|text| flottille_core::notification::first_line(&text))
        });
    // A part with no words says nothing: no lone ` · ` line.
    [notification.project.clone(), session]
        .into_iter()
        .flatten()
        .filter(|part| !part.trim().is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// What is said, under its place when it has one.
fn under(place: &str, said: &str) -> String {
    [place, said]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Takes a notification off the desktop: it was answered or read elsewhere.
pub(crate) async fn withdraw(daemon: &Arc<Daemon>, from: Origin, notification: u64) {
    let Some(shown) = daemon.rings.shown_as(from, notification) else {
        return;
    };
    take_from_the_desktop(daemon, &shown).await;
}

/// Closes what the desktop shows as `shown`: what it was, unless it left meanwhile.
pub(crate) async fn take_from_the_desktop(daemon: &Arc<Daemon>, shown: &Shown) -> Option<Showing> {
    let showing = daemon.rings.shown.lock().unwrap().remove(shown);
    if let Some(showing) = &showing {
        let mut withdrawn = daemon.rings.withdrawn.lock().unwrap();
        withdrawn.push_back((shown.clone(), showing.clone()));
        if withdrawn.len() > WITHDRAWN_MOST {
            withdrawn.pop_front();
        }
    }
    daemon.rings.desktop.close(shown).await;
    daemon.rings.keep_screen();
    showing
}

/// What the user does with a notification of the desktop. Only what the notification offered,
/// of the server that shows it, is done: one of its buttons, their words where it took some, Open.
/// What crosses its withdrawal is answered as what comes too late.
async fn on_heard(daemon: &Arc<Daemon>, heard: Heard) {
    // The user, or a server that closes at once, may be faster than the answer that gives the number.
    if !daemon.rings.numbered(&heard.shown()) {
        drop(daemon.rings.telling.write().await);
    }
    let showing = |server: String, number: u32| {
        let shown = (server, number);
        let one = daemon.rings.shown.lock().unwrap().get(&shown).cloned();
        let one = one.or_else(|| {
            let withdrawn = daemon.rings.withdrawn.lock().unwrap();
            let one = withdrawn.iter().find(|(gone, _)| *gone == shown);
            one.map(|(_, one)| one.clone())
        })?;
        Some((one.from, one.says, one.offers))
    };
    let (from, says, action) = match heard {
        Heard::Closed { server, number } => {
            let shown = (server, number);
            let refusal = daemon.rings.refusals.lock().unwrap().remove(&shown);
            let gone = daemon.rings.shown.lock().unwrap().remove(&shown);
            (daemon.rings.withdrawn.lock().unwrap()).retain(|(gone, _)| *gone != shown);
            if refusal.is_some() || gone.is_some() {
                daemon.rings.keep_screen();
            }
            return;
        }
        Heard::Action {
            server,
            number,
            key,
        } => {
            let refusal = {
                let refusals = daemon.rings.refusals.lock().unwrap();
                refusals.get(&(server.clone(), number)).cloned()
            };
            let open = |page: Page| {
                let daemon = daemon.clone();
                tokio::spawn(async move { opened(&daemon, page).await });
            };
            if let Some(page) = refusal {
                if key == "default" {
                    open(page);
                }
                return;
            }
            let Some((from, says, offers)) = showing(server, number) else {
                return;
            };
            if key == "default" {
                open(Page::of(from, &says));
                return;
            }
            (from, says, answer_of(&offers, &key))
        }
        Heard::Replied {
            server,
            number,
            text,
        } => {
            let Some((from, says, offers)) = showing(server, number) else {
                return;
            };
            let taken = offers.written.is_some() && !text.trim().is_empty();
            (from, says, taken.then_some(RingAction::Write(text)))
        }
    };
    let Some(action) = action else {
        return;
    };
    let daemon = daemon.clone();
    tokio::spawn(async move {
        // Answered on the machine it comes from.
        let written = match &action {
            RingAction::Write(text) => Some(text.clone()),
            _ => None,
        };
        let act = RingAct {
            notification: says.notification,
            action,
            words: says.words.clone(),
            delivery: flottille_core::agent::new_id()
                .ok()
                .map(|id| format!("user-{id}")),
        };
        let answered = match from {
            None => answer(&daemon, act)
                .await
                .map_err(|why| NotDone { why, unsure: false }),
            Some(from) => crate::rings_across::act(&daemon, from, act).await,
        };
        if let Err(not) = answered {
            refused(&daemon, from, &says, not, written).await;
        }
    });
}

/// Why an answer from a notification was not taken; `unsure` when it may have been, its machine
/// having answered nothing.
pub(crate) struct NotDone {
    pub why: String,
    pub unsure: bool,
}

/// The user's answer to a notification of this machine, given on this machine or another:
/// through the methods the window calls. An Allow is to `words`. A message to a bot reads the one it
/// answers.
pub(crate) async fn answer(daemon: &Arc<Daemon>, act: RingAct) -> Result<(), String> {
    let RingAct {
        notification: id,
        action,
        words,
        delivery,
    } = act;
    let rows = daemon
        .read(|store| store.notifications_of(&[id]))
        .map_err(|error| error.to_string())?;
    let row = rows.into_iter().next().map(|(row, _)| row);
    let row = row.ok_or("the notification is gone")?;
    let request = || {
        row.request
            .ok_or_else(|| "the notification is of no request".to_owned())
    };
    let why = |failure: crate::projects::Failure| failure.message;
    let answers = match action {
        RingAction::Allow => {
            let asked = json!({"number": request()?, "words": words});
            let allowed = crate::approvals::call(daemon.clone(), "approval.approve", asked);
            return allowed.await.map(drop).map_err(why);
        }
        RingAction::Deny => {
            let asked = json!({"number": request()?});
            let denied = crate::approvals::call(daemon.clone(), "approval.deny", asked);
            return denied.await.map(drop).map_err(why);
        }
        RingAction::Write(text) if row.kind == "told" => {
            let message = json!({"bot": row.session, "message": text, "delivery": delivery});
            let sent = crate::bots::call(daemon.clone(), "bot.send", message);
            sent.await.map_err(why)?;
            // Sent, whatever becomes of its mark.
            let _ = crate::notifications::call(daemon, "notifications.read", json!({"ids": [id]}));
            return Ok(());
        }
        RingAction::Choose(choice) => json!([{"choices": [choice]}]),
        RingAction::Write(text) => json!([{"text": text}]),
    };
    let question = row.question.ok_or("the notification is of no question")?;
    let asked = json!({"agent": row.session, "question": question, "answers": answers});
    let answered = crate::agents::call(daemon.clone(), "agent.answer", asked);
    answered.await.map(drop).map_err(why)
}

/// The default action: the page of what the notification is of, in this machine's window. An
/// incident opens its page with the system's handler.
async fn opened(daemon: &Arc<Daemon>, page: Page) {
    let Some(session) = page.session else {
        if let Some(link) = page.link {
            flottille_window::open::system()(std::path::Path::new(&link));
        }
        return;
    };
    // A run of a routine has no page the user goes to: its bot's, on whichever machine it runs.
    let carrier = match page.bot {
        true => None,
        false => crate::across::run_s_bot(daemon, &session),
    };
    let bot = page.bot || carrier.is_some();
    let session = carrier.unwrap_or(session);
    // A bot's conversation is its page, never a session's, and is named the same on every machine.
    let machine = (page.from)
        .filter(|_| !bot)
        .map(|from| crate::rings_across::name_of(daemon, &from));
    let page = row_of(&session, machine.as_deref());
    let daemon = daemon.clone();
    // Off the runtime: a bot's page waits for the window's answer.
    let opened = crate::timings::spawn_blocking(move || open_page(&daemon.paths, &page, bot)).await;
    if let Ok(Err(error)) = opened {
        eprintln!("flottille daemon: the window cannot be started: {error}");
    }
}

/// The most a refusal says again of what the user wrote, in characters.
const SAID_AGAIN: usize = 500;

/// An answer from a notification that was not taken (decided already, elsewhere): said in the log
/// and on the desktop, so that the click is not lost without a word, with what the user had
/// `written`, which the log never has. A click opens the page it was of.
async fn refused(
    daemon: &Arc<Daemon>,
    from: Origin,
    says: &RingSays,
    not: NotDone,
    written: Option<String>,
) {
    let why = masked(&not.why);
    let of = from.map_or(String::new(), |from| {
        format!(" · {}", crate::rings_across::name_of(daemon, &from))
    });
    let was = match not.unsure {
        true => "may not have been",
        false => "was not",
    };
    let what = match (says.request, says.kind.as_str()) {
        (Some(number), _) => format!("Request #{number} {was} answered"),
        (None, "told") => format!("Your message to {} {was} sent", says.title),
        _ => format!("The question {was} answered"),
    };
    eprintln!("flottille daemon: from a notification: {what}: {why}");
    let stays = written.is_some();
    let again = written.map(|text| notification::cut(&masked(&text), SAID_AGAIN));
    let outgoing = Outgoing {
        summary: format!("{what}{of}"),
        body: match again {
            Some(text) => format!("{why}\nYou wrote: {text}"),
            None => why,
        },
        stays,
        ..Outgoing::default()
    };
    let desktop = &daemon.rings.desktop;
    let telling = daemon.rings.telling.read().await;
    if let Some(shown) = desktop.notify(&hears_of(daemon), &outgoing).await {
        let page = Page::of(from, says);
        daemon.rings.refusals.lock().unwrap().insert(shown, page);
        drop(telling);
        let bus = daemon.rings.desktop.bus().await;
        *daemon.rings.bus.lock().unwrap() = bus;
        daemon.rings.keep_screen();
    }
}

/// Brings the window forward on the page of the session `id` (`<id>@<machine>` for one of another
/// machine), or of the bot `id` when it is one's, or starts it there: what `flottille open` does,
/// and the default action of a desktop notification. [`Taken::NoWindow`]: none was open, and one
/// was started.
pub fn open_page(
    paths: &flottille_core::paths::Paths,
    id: &str,
    bot: bool,
) -> std::io::Result<Taken> {
    let taken = match bot {
        true => instance::open_bot(paths, id),
        false => instance::open_session(paths, id),
    };
    if let Ok(taken @ (Taken::Shown | Taken::Raised)) = taken {
        return Ok(taken);
    }
    // The daemon's own build, even when an update replaced its file: the window talks to it.
    let program = crate::program::own(crate::program::Started::Here)?;
    let kind = if bot { "bot" } else { "session" };
    let mut command = std::process::Command::new(&program);
    command
        .args(["window", "--open", &format!("{kind}:{id}")])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut window = crate::children::spawn_std(&mut command)?;
    // Waited for on a thread of its own, so that the window leaves no zombie behind it.
    std::thread::spawn(move || window.wait());
    Ok(Taken::NoWindow)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_ring_the_requests_questions_failures_and_reports_and_the_rest_does_not() {
        let settings = Settings::default();
        for kind in ["request", "question", "failure", "report"] {
            assert!(rings(&settings, kind, Some("app")), "{kind}");
        }
        for kind in [
            "vault",
            "pull_request",
            "ticket",
            "paused",
            "unchecked",
            "dropped",
        ] {
            assert!(!rings(&settings, kind, Some("app")), "{kind}");
        }
    }

    #[test]
    fn what_waited_in_the_quiet_is_said_in_one_line_of_the_body() {
        assert_eq!(waited_line("body".into(), 0, "quiet"), "body");
        assert_eq!(
            waited_line("body".into(), 3, "quiet"),
            "body\n3 new while quiet"
        );
        assert_eq!(waited_line(String::new(), 1, "away"), "1 new while away");
    }

    #[test]
    fn only_what_is_offered_is_answered() {
        let offers = Offers {
            deny: true,
            choices: vec!["main".into(), "dev".into()],
            ..Offers::default()
        };
        let keys: Vec<String> = buttons_of(&offers)
            .into_iter()
            .map(|(key, _)| key)
            .collect();
        assert_eq!(keys, ["deny", "choice-0", "choice-1"]);
        let dev = RingAction::Choose("dev".into());
        assert_eq!(answer_of(&offers, "choice-1"), Some(dev));
        for key in ["allow", "choice-2", "choice-x", "inline-reply"] {
            assert_eq!(answer_of(&offers, key), None, "{key}");
        }
    }
}
