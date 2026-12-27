//! The presence of the window (#1002): whether it is focused and which session its page shows,
//! told by the window on a connection it keeps open (`presence.set`), so that the daemon sends
//! the desktop a notification only when nobody is looking, and none at all for the session in
//! sight. A window that closes, or dies, closes its connection: its presence goes with it, and
//! the daemon counts the user as away. The same presence the remote design uses
//! (`docs/remote.md`, "Notifications"), seen from this machine.
//!
//! A window shows the sessions and the bots of every machine: one of another machine is told as its
//! row, `<id>@<machine>`, and this daemon tells that machine over the link ([`follow`]), whose
//! notifications then count it in sight as they count one of its own windows' ([`in_sight`]).
//!
//! A page is in front of the user only while somebody is there: a window of the machine had an input
//! in the last two minutes (`client.presence`, the phone's own bound, [`AWAY_MS`]). Past them, what
//! its page's session or bot says is unread and rings, until the next input. A page that comes in
//! front, opened or come back to, is seen: what it said meanwhile is read ([`seen`]).
//!
//! The window says it again every 30 seconds: a focus it has not said again for [`STALE_MS`] is a
//! window that hangs, and counts as away, so that what rings is not drawn by a window nobody
//! sees.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Deserialize;
use tokio::sync::watch;

use flottille_core::paths::Paths;
use flottille_core::store::now_ms;
use flottille_link::{InFront, PublicKey, RingHere, Role};

use crate::daemon::Daemon;
use crate::link::Remote;
use crate::phone::{AWAY_MS, recent};

/// How long a presence holds without being told again: two of the window's 30 seconds, and room.
pub const STALE_MS: u64 = 75_000;

/// What one window says of itself.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Presence {
    pub focused: bool,
    /// The session whose page is open (its root agent's id), if a session's page is; one of
    /// another machine is `<id>@<machine>`.
    #[serde(default)]
    pub session: Option<String>,
}

/// The windows connected, by the connection that tells each.
pub struct Presences {
    windows: Mutex<Windows>,
    /// Where the last input is kept across a restart, in milliseconds since the Unix epoch.
    file: PathBuf,
    /// When the user last gave a window of each other machine an input, on this machine's clock,
    /// and whether one is focused, by its key: as that machine says it over its link.
    places: Mutex<HashMap<[u8; 32], (u64, bool)>>,
    /// Counts what the windows told: `follow` looks again.
    told: watch::Sender<u64>,
}

#[derive(Default)]
struct Windows {
    next: u64,
    /// Each window's presence, and when it was last told.
    by_connection: HashMap<u64, (Presence, u64)>,
    /// When the user last gave one of them an input.
    input: Option<u64>,
    /// When one of them was last seen to take the focus: a window says it again and again, which is
    /// no sign that somebody is there.
    took_focus: Option<u64>,
}

impl Windows {
    fn any_focused(&self) -> bool {
        self.by_connection.values().any(|(one, _)| one.focused)
    }

    /// The windows that are focused, and said so lately.
    fn focused(&self, now: u64) -> impl Iterator<Item = &Presence> {
        self.by_connection
            .values()
            .filter(move |(presence, told)| {
                presence.focused && now.saturating_sub(*told) < STALE_MS
            })
            .map(|(presence, _)| presence)
    }

    /// Whether one had an input in the last [`AWAY_MS`].
    fn active(&self, now: u64) -> bool {
        self.input.is_some_and(|at| recent(at, now))
    }

    /// The pages in front of the user here, each as its window names it: those of the focused
    /// windows, while the user is there.
    fn in_front(&self, now: u64) -> Vec<String> {
        if !self.active(now) {
            return Vec::new();
        }
        self.focused(now)
            .filter_map(|window| window.session.clone())
            .collect()
    }
}

impl Presences {
    pub fn open(paths: &Paths) -> Presences {
        let file = paths.state.join("last-input");
        let kept = std::fs::read_to_string(&file).ok();
        let input = kept.and_then(|text| text.trim().parse::<u64>().ok());
        Presences {
            windows: Mutex::new(Windows {
                input: input.map(|at| at.min(now_ms())),
                ..Windows::default()
            }),
            file,
            places: Mutex::default(),
            told: watch::Sender::default(),
        }
    }

    /// When the user was last at this machine, as far as it knows, and whether a window is focused:
    /// the last input, or, with none ever known, when a window took the focus.
    pub fn last(&self) -> Option<(u64, bool)> {
        let windows = self.windows.lock().unwrap();
        let focused = windows.focused(now_ms()).next().is_some();
        Some((windows.input.or(windows.took_focus)?, focused))
    }

    /// What changes when a window says something.
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.told.subscribe()
    }

    /// The machine of `key` says when the user was last at it.
    pub fn told_there(&self, key: &PublicKey, here: RingHere) {
        let now = now_ms();
        let at = here.at_ms.unwrap_or(now.saturating_sub(here.age_ms));
        let mut places = self.places.lock().unwrap();
        places.insert(*key.as_bytes(), (at.min(now), here.focused));
    }

    /// The windows that are focused, and said so lately.
    pub fn focused(&self) -> Vec<Presence> {
        let windows = self.windows.lock().unwrap();
        windows.focused(now_ms()).cloned().collect()
    }

    /// What the daemon knows of the window: a focused one's presence, else any one's, else
    /// nothing.
    pub fn current(&self) -> Option<Presence> {
        let windows = self.windows.lock().unwrap();
        windows
            .by_connection
            .values()
            .map(|(presence, _)| presence)
            .find(|presence| presence.focused)
            .or_else(|| {
                windows
                    .by_connection
                    .values()
                    .map(|(presence, _)| presence)
                    .next()
            })
            .cloned()
    }

    /// Whether the user is at a window of this machine: one had an input in the last [`AWAY_MS`].
    pub fn active(&self) -> bool {
        self.windows.lock().unwrap().active(now_ms())
    }

    /// When the user last gave a window of this machine an input.
    pub fn input(&self) -> Option<u64> {
        self.windows.lock().unwrap().input
    }

    /// The pages in front of the user here ([`Windows::in_front`]).
    fn in_front(&self) -> Vec<String> {
        self.windows.lock().unwrap().in_front(now_ms())
    }

    /// How long what is in front here holds with nothing more told: until the user counts as away
    /// or a focus as too old, whichever may come first.
    fn holds(&self) -> Duration {
        let (input, now) = (self.windows.lock().unwrap().input, now_ms());
        let away = input.map_or(0, |at| (at + AWAY_MS).saturating_sub(now));
        Duration::from_millis(match away {
            0 => STALE_MS,
            away => away.min(STALE_MS),
        })
    }

    /// The sessions and the bots of the machine `machine` whose page is in front of the user
    /// here, by their ids there.
    fn in_front_of(&self, machine: &str) -> InFront {
        InFront::of(self.in_front().into_iter().filter_map(|row| {
            let (id, of) = row.split_once('@')?;
            (of == machine).then(|| id.to_owned())
        }))
    }
}

/// Changes the windows of this machine at the time it is given, and says so; the pages this brings
/// in front are seen. One of another machine is told to it (`follow`), which does the same.
fn change(daemon: &Daemon, change: impl FnOnce(&mut Windows, u64)) {
    let mut first = None;
    let came: Vec<String> = {
        let mut windows = daemon.presence.windows.lock().unwrap();
        let now = now_ms();
        let before = windows.in_front(now);
        let focused = windows.any_focused();
        change(&mut windows, now);
        if !focused && windows.any_focused() {
            windows.took_focus = Some(now);
            first = windows.input.is_none().then_some(now);
        }
        let mut after = windows.in_front(now);
        after.retain(|page| !before.contains(page));
        after
    };
    // Kept as an input is until one is known: a restart does not date the focus anew.
    if let Some(at) = first {
        keep(daemon, at);
    }
    daemon.presence.told.send_modify(|told| *told += 1);
    seen(daemon, &came);
}

/// Keeps when the user was last at this machine, for the daemon after this one.
fn keep(daemon: &Daemon, at: u64) {
    if let Err(error) = std::fs::write(&daemon.presence.file, at.to_string()) {
        eprintln!("flottille daemon: the user's last input was not kept: {error}");
    }
}

/// The user gave a window an input just now.
pub fn had_input(daemon: &Daemon) {
    let mut at = 0;
    change(daemon, |windows, now| {
        at = now;
        windows.input = Some(now);
    });
    // Told every 20 seconds at most by a window: the file is small and written seldom.
    keep(daemon, at);
}

/// The pages of `sessions`, sessions or bots of this machine, came in front of the user, here or on
/// another machine: what they said meanwhile is read, as the window marks it when it opens a page.
/// (The name of another machine's page is no session of this one's: nothing is read for it.)
pub fn seen(daemon: &Daemon, sessions: &[String]) {
    for session in sessions {
        crate::notifications::seen(daemon, session);
    }
}

/// Whether the page of `session`, a session or a bot of this machine, is in front of the user: in
/// a focused window of this machine or of any other of theirs, which had an input lately.
pub fn in_sight(daemon: &Daemon, session: &str) -> bool {
    let here = daemon.presence.in_front();
    here.iter().any(|row| row == session)
        || in_front_elsewhere(daemon)
            .iter()
            .any(|(_, id)| id == session)
}

/// The machine the user is at, as far as this one knows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum At {
    Here,
    There(PublicKey),
    /// No machine knows of an input of the user's.
    Unknown,
}

/// Where the user is: the machine whose window had the last input, however long ago, as each says
/// its own (`ring`, `here`), and a machine of before, which says none, as the hub tells of an input
/// there. Each is dated on this machine's clock: no clock is compared with another's. A viewer is
/// not counted: nothing is answered nor read there. With remote off, there is this machine alone.
/// It checks the member list: called on a blocking thread.
pub fn at(daemon: &Daemon) -> At {
    let Some(Ok(remote)) = daemon.link() else {
        return At::Here;
    };
    let mut last = daemon.presence.last().map(|last| (last, At::Here));
    if let Ok((members, own)) = remote.listed() {
        let places = daemon.presence.places.lock().unwrap().clone();
        let others = members.members().iter();
        for member in others.filter(|one| one.name != own && one.role != Role::Viewer) {
            let Some(machine) = member.machine else {
                continue;
            };
            let heard = || {
                let at = remote.control.get()?.heard_input(&member.key)?;
                Some((at, false))
            };
            let there = places.get(machine.as_bytes()).copied().or_else(heard);
            if let Some(there) = there
                && last.as_ref().is_none_or(|(last, _)| there > *last)
            {
                last = Some((there, At::There(machine)));
            }
        }
    }
    last.map_or(At::Unknown, |(_, at)| at)
}

/// The sessions and the bots of this machine whose page is in front on another, each with that
/// machine's name.
pub fn in_front_elsewhere(daemon: &Daemon) -> Vec<(String, String)> {
    match daemon.link() {
        Some(Ok(remote)) => remote.in_front(),
        _ => Vec::new(),
    }
}

/// Keeps `tell` at what is in front here of the machine of key `peer`, until its link ends (nobody
/// reads `tell`): looked at when a window says something, an input included, and when what it said is
/// too old to count. Nothing is told before a page of that machine is in front.
pub(crate) async fn follow(
    remote: Arc<Remote>,
    peer: PublicKey,
    tell: watch::Sender<Option<InFront>>,
) {
    let Some(mut told) = remote
        .daemon()
        .map(|daemon| daemon.presence.told.subscribe())
    else {
        return;
    };
    loop {
        let Some(daemon) = remote.daemon() else {
            return;
        };
        let holds = daemon.presence.holds();
        let front = remote
            .name_of(&peer)
            .map(|name| daemon.presence.in_front_of(&name))
            .unwrap_or_default();
        drop(daemon);
        tell.send_if_modified(|current| {
            let changed = *current.as_ref().unwrap_or(&InFront::default()) != front;
            if changed {
                *current = Some(front);
            }
            changed
        });
        tokio::select! {
            changed = told.changed() => if changed.is_err() { return },
            _ = tokio::time::sleep(holds) => {}
            _ = tell.closed() => return,
        }
    }
}

/// A connection's presence, held while it is open: dropped with the connection.
pub struct Hold {
    daemon: Arc<Daemon>,
    number: u64,
}

impl Hold {
    pub fn new(daemon: &Arc<Daemon>, presence: Presence) -> Hold {
        let mut number = 0;
        change(daemon, |windows, now| {
            windows.next += 1;
            number = windows.next;
            windows.by_connection.insert(number, (presence, now));
        });
        Hold {
            daemon: daemon.clone(),
            number,
        }
    }

    pub fn set(&self, presence: Presence) {
        change(&self.daemon, |windows, now| {
            windows.by_connection.insert(self.number, (presence, now));
        });
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        change(&self.daemon, |windows, _| {
            windows.by_connection.remove(&self.number);
        });
    }
}
