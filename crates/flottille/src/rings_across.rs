//! Where what rings rings (#2332, `docs/design.md`, §11, `docs/remote.md`, `ring`): on the machine
//! the user is at, whichever machine it comes from, by the very code that rings there for its own
//! (`rings::ring_here`). When nobody knows where the user is, or nothing there can tell them, it
//! rings on every machine linked, and what is answered or read on one leaves the others.
//!
//! The machine it comes from decides that it rings, keeps whom it told, and tells them once it is
//! over; it takes the user's answers. A machine that shows another's notification takes it off
//! when that machine goes off (nothing answers it then). Each time the two are linked, the one it
//! comes from says again what it told and still waits, and what is over: what was on the other's
//! screen is shown again there, with no sound, and the rest leaves it. What never reached a machine,
//! cut on its way or off when it came, rings there as new if it needs the user, one sound for
//! all; the rest is a count in a line of the next ring there.
//!
//! The rings of different machines go apart: one that is slow delays only its own.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use flottille_core::notification::Notification;
use flottille_core::store::now_ms;
use flottille_link::{
    Link, LinkError, MachineMessage, Message, PublicKey, Ring, RingAct, RingAction, RingHere,
    RingSays, Role, UNKNOWN_MESSAGE,
};
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::daemon::Daemon;
use crate::link::Remote;
use crate::presence::{self, At};
use crate::rings::{self, NotDone, Stage, Toasted};
use crate::system_notifications::{ANSWER_WITHIN, Hears};

/// Past this, the word of where the user is was long on its way, or the other machine's clock is not
/// what it was: it may be dated wrong by as much, and is said again.
const DATED_WITHIN: Duration = Duration::from_millis(500);
/// How many times such a word is said again, on a link that is always slow.
const DATED_TRIES: u32 = 3;
/// How long another machine has to take a word of a notification: its desktop's two calls.
const TAKEN_WITHIN: Duration = Duration::from_secs(2 * ANSWER_WITHIN.as_secs());
/// How long the machine the user is at has to ring, before the others do.
const RINGS_WITHIN: Duration = Duration::from_secs(3);
/// The first wait before a word that was not taken is said again; it doubles up to `RETRY_MOST`.
const RETRY: Duration = Duration::from_secs(1);
const RETRY_MOST: Duration = Duration::from_secs(60);
/// How many times a ring is said to a machine on one link: some three minutes, the time a session
/// takes to have its notification server. The next link says it again.
const RING_TRIES: u32 = 8;

/// The link of this daemon, while remote is on.
fn remote_of(daemon: &Daemon) -> Option<Arc<Remote>> {
    daemon.link().and_then(Result::ok)
}

/// The name of the machine of `key`.
pub(crate) fn name_of(daemon: &Daemon, key: &PublicKey) -> String {
    remote_of(daemon)
        .and_then(|remote| remote.name_of(key))
        .unwrap_or_default()
}

/// Rings what this machine has to tell where the user is; everywhere when that is not known, or
/// when nothing there could tell them. What rings on another machine is not waited for.
pub(crate) async fn ring(daemon: &Arc<Daemon>, hears: &Hears, says: RingSays) {
    let asked = daemon.clone();
    let looked = crate::timings::spawn_blocking(move || {
        let others = remote_of(&asked).map(|remote| Others {
            linked: remote.ringing(),
            all: remote.may_ring(),
            remote,
        });
        (presence::at(&asked), others)
    });
    let (at, others) = looked.await.unwrap_or((At::Here, None));
    let Some(mut others) = others else {
        rings::ring_here(daemon, hears, None, &says).await;
        return;
    };
    let there = match &at {
        At::There(key) => (others.linked.iter().position(|(other, _)| other == key))
            .map(|there| others.linked.remove(there)),
        _ => None,
    };
    if let Some((key, link)) = there {
        let (daemon, hears) = (daemon.clone(), hears.clone());
        due(&daemon, says.notification, &[key]);
        let telling = spawn_tell(&daemon, &others.remote, key, link, &says);
        tokio::spawn(async move {
            // Past this the others ring; it goes on being told.
            let told = tokio::time::timeout(RINGS_WITHIN, telling).await;
            if matches!(told, Ok(Ok(Told::Taken))) {
                return;
            }
            others.ring(&daemon, &says);
            rings::ring_here(&daemon, &hears, None, &says).await;
            // Answered or read while it was on its way.
            if !waits(&daemon, says.notification) {
                rings::withdraw(&daemon, None, says.notification).await;
            }
        });
    } else if at == At::Here {
        if !rings::ring_here(daemon, hears, None, &says).await {
            others.ring(daemon, &says);
        }
    } else {
        others.ring(daemon, &says);
        rings::ring_here(daemon, hears, None, &says).await;
    }
}

/// The user's other machines.
struct Others {
    remote: Arc<Remote>,
    linked: Vec<(PublicKey, Link)>,
    /// With those that are off now, on which it rings once they are back, if it still waits.
    all: Vec<PublicKey>,
}

impl Others {
    /// Rings `says` on each, apart.
    fn ring(self, daemon: &Arc<Daemon>, says: &RingSays) {
        due(daemon, says.notification, &self.all);
        for (key, link) in self.linked {
            spawn_tell(daemon, &self.remote, key, link, says);
        }
    }
}

/// Notification `id` of this machine is to ring on the machines of `keys`.
fn due(daemon: &Daemon, id: u64, keys: &[PublicKey]) {
    daemon.rings.change_told(|told| {
        let there = told.entry(id).or_default();
        for key in keys {
            if !there.iter().any(|(of, _)| of == key) {
                there.push((*key, Stage::Due));
            }
        }
    });
}

/// Tells the machine of `key` that `says` rings there, by a task of its own; not taken, the task of
/// its link says it again.
fn spawn_tell(
    daemon: &Arc<Daemon>,
    remote: &Arc<Remote>,
    key: PublicKey,
    link: Link,
    says: &RingSays,
) -> tokio::task::JoinHandle<Told> {
    let (daemon, remote, says) = (daemon.clone(), remote.clone(), says.clone());
    tokio::spawn(async move {
        let told = tell(&daemon, &remote, key, &link, &says).await;
        if told == Told::Not {
            daemon.rings.over.send_modify(|count| *count += 1);
        }
        told
    })
}

/// Whether notification `id` of this machine is neither answered nor read.
fn waits(daemon: &Daemon, id: u64) -> bool {
    daemon
        .read(|store| store.notifications_of(&[id]))
        .is_ok_and(|rows| rows.iter().any(|(row, _)| rings::waits(row)))
}

/// What became of a ring told to another machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Told {
    /// It rang there, or its own settings hold it, or it is over.
    Taken,
    /// Nothing there could show it, or no answer came.
    Not,
}

/// Tells the machine of `key` that `says` rings there, in its turn.
async fn tell(
    daemon: &Arc<Daemon>,
    remote: &Remote,
    key: PublicKey,
    link: &Link,
    says: &RingSays,
) -> Told {
    let id = says.notification;
    let lane = daemon.rings.lane(&key);
    let _turn = lane.lock().await;
    let stage = (daemon.rings.told_to(&key).into_iter()).find(|(of, _)| *of == id);
    match stage {
        // Taken while it waited its turn, or over.
        Some((_, Stage::Taken)) if !says.again => return Told::Taken,
        None => return Told::Taken,
        _ if !waits(daemon, id) => return Told::Taken,
        // Kept before it is sent: an answer that never comes may still have been shown there.
        Some((_, Stage::Due)) => came_to(daemon, &key, id, Stage::Sent),
        Some(_) => {}
    }
    // What came while that machine was off is said by the first ring there, in one line.
    let missed = match says.again {
        true => Vec::new(),
        false => missed(daemon, &key),
    };
    let says = RingSays {
        missed: missed.len(),
        ..says.clone()
    };
    match send_within(remote, link, Ring::Show(Box::new(says))).await {
        Some(Ok(answer)) if answer["taken"] == true => {
            came_to(daemon, &key, id, Stage::Taken);
            for id in missed {
                came_to(daemon, &key, id, Stage::Counted);
            }
            return Told::Taken;
        }
        Some(Err(LinkError::Declined { reason, .. })) if reason == UNKNOWN_MESSAGE => {
            remote.rings_not_there(&key);
            ended(daemon, &key, &[id]);
        }
        Some(Err(LinkError::Declined { reason, .. })) => {
            let name = name_of(daemon, &key);
            eprintln!("flottille daemon: {name} refused notification {id}: {reason}");
        }
        _ => {}
    }
    Told::Not
}

/// What the machine of `key` missed while it was off, still unread and on no screen.
fn missed(daemon: &Daemon, key: &PublicKey) -> Vec<u64> {
    let mut missed: Vec<u64> = (daemon.rings.told_to(key).into_iter())
        .filter(|(_, stage)| *stage == Stage::Missed)
        .map(|(id, _)| id)
        .collect();
    if !missed.is_empty() {
        let rows = daemon.read(|store| store.notifications_of(&missed));
        let rows = rows.unwrap_or_default();
        missed.retain(|id| {
            rows.iter()
                .any(|(row, _)| row.id == *id && rings::waits(row))
                && !daemon.rings.on_a_screen(*id)
        });
    }
    missed
}

/// Notification `id` of this machine came to `stage` on the machine of `key`.
fn came_to(daemon: &Daemon, key: &PublicKey, id: u64, stage: Stage) {
    daemon.rings.change_told(|told| {
        let there = told.get_mut(&id).into_iter().flatten();
        for (_, was) in there.filter(|(of, _)| of == key) {
            *was = stage;
        }
    });
}

/// The machine of `key` has the notifications `ids` of this one no more.
fn ended(daemon: &Daemon, key: &PublicKey, ids: &[u64]) {
    daemon.rings.change_told(|told| {
        for id in ids {
            if let Some(there) = told.get_mut(id) {
                there.retain(|(of, _)| of != key);
            }
        }
    });
}

async fn send(remote: &Remote, link: &Link, ring: Ring) -> Result<Value, LinkError> {
    let message = Message::Machine(MachineMessage::Ring(ring));
    remote.send(link, &message).await
}

/// `ring` sent on `link`, given [`TAKEN_WITHIN`]: `None` when no answer came in time.
async fn send_within(remote: &Remote, link: &Link, ring: Ring) -> Option<Result<Value, LinkError>> {
    tokio::time::timeout(TAKEN_WITHIN, send(remote, link, ring))
        .await
        .ok()
}

/// Says to the machine of `link`, while it lasts, when the user was last at this one: when it is
/// made, and at each input. Its clock is asked first: the word says when that was on it, right
/// however long it is on its way. A machine of before says none, and dates the word by when it comes;
/// one of before that refuses it, and is known as one that does not ring.
pub(crate) async fn say_where(remote: Arc<Remote>, link: Link) {
    let Some(mut changes) = remote.daemon().map(|daemon| daemon.presence.changes()) else {
        return;
    };
    let mut said = None;
    let mut wait = RETRY;
    let mut late = 0;
    // How far the other machine's clock is ahead of this one's, as it last said it.
    let (mut asked, mut ahead) = (false, None::<i64>);
    loop {
        changes.borrow_and_update();
        let Some(last) = remote.daemon().map(|daemon| daemon.presence.last()) else {
            return;
        };
        let mut failed = false;
        // Nothing is said before an input is known.
        if let Some((at, focused)) = last
            && said != last
        {
            let word = match asked {
                false => Ring::Over(Vec::new()),
                true => Ring::Here(RingHere {
                    age_ms: now_ms().saturating_sub(at),
                    focused,
                    at_ms: ahead.map(|ahead| at.saturating_add_signed(ahead)),
                }),
            };
            let sent = Instant::now();
            let answer = send_within(&remote, &link, word).await;
            let mut dated = sent.elapsed() <= DATED_WITHIN;
            if let Some(Ok(answer)) = &answer
                && let Some(there) = answer["now"].as_u64()
            {
                // Never too far ahead: what the answer took to come back is left out.
                let found = there as i64 - now_ms() as i64;
                ahead = Some(match ahead {
                    Some(known) if !dated => known.max(found),
                    known => {
                        let most = DATED_WITHIN.as_millis() as u64;
                        dated = known.is_none_or(|known| known.abs_diff(found) <= most);
                        found
                    }
                });
            }
            match answer {
                Some(Ok(_)) if !asked => {
                    asked = true;
                    continue;
                }
                Some(Ok(_)) if !dated && late < DATED_TRIES => {
                    late += 1;
                    failed = true;
                }
                Some(Ok(_)) => {
                    said = last;
                    wait = RETRY;
                    late = 0;
                }
                Some(Err(LinkError::Declined { reason, .. })) if reason == UNKNOWN_MESSAGE => {
                    remote.rings_not_there(&link.peer());
                    return;
                }
                _ => failed = true,
            }
        }
        tokio::select! {
            changed = changes.changed() => if changed.is_err() { return },
            _ = link.closed() => return,
            _ = tokio::time::sleep(wait), if failed => wait = (wait * 2).min(RETRY_MOST),
        }
    }
}

/// What was said to a machine on one link, and when each is said again.
struct Said {
    /// What it had taken before this link: said again until it is taken.
    again: HashSet<u64>,
    /// What came while it was off and needs the user: the first is heard.
    late: HashSet<u64>,
    heard: bool,
    tries: Tries,
    /// How many times it had said where the user is: once more, and what was given up is tried.
    inputs: u64,
    /// The same as `tries` for what is over.
    over: (u32, Option<Instant>),
}

/// How many times each ring was said on a link in vain, and when it is next.
#[derive(Default)]
struct Tries(HashMap<u64, (u32, Instant)>);

/// When a ring is to be said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum When {
    Now,
    At(Instant),
    /// Said [`RING_TRIES`] times: no more on this link, unless the user comes to the machine.
    GivenUp,
}

impl Tries {
    /// When the ring `id` is said; one not known yet is told by `ring` first.
    fn when(&mut self, id: u64, now: Instant) -> When {
        match *self.0.entry(id).or_insert((0, now + RETRY)) {
            (count, _) if count >= RING_TRIES => When::GivenUp,
            (_, next) if next <= now => When::Now,
            (_, next) => When::At(next),
        }
    }

    /// It was said, and not taken.
    fn refused(&mut self, id: u64, now: Instant) {
        let count = self.0.get(&id).map_or(0, |(count, _)| *count) + 1;
        self.0.insert(id, (count, next_try(count, now)));
    }

    /// The user is at the machine: what was given up is said anew.
    fn anew(&mut self, now: Instant) {
        for tried in self
            .0
            .values_mut()
            .filter(|(count, _)| *count >= RING_TRIES)
        {
            *tried = (0, now);
        }
    }
}

/// When a word said `count` times in vain is said again.
fn next_try(count: u32, now: Instant) -> Instant {
    now + (RETRY * 2u32.pow(count.saturating_sub(1).min(6))).min(RETRY_MOST)
}

/// Keeps the machine of `link`, while it lasts, up to date with what of this machine's it was told:
/// what is over; what it had on its screen and still waits, said again, since it may have lost it;
/// and what never came to it and needs the user, as new, the rest being counted. A ring not taken is said again, [`RING_TRIES`] times.
pub(crate) async fn keep_told(remote: Arc<Remote>, link: Link) {
    let key = link.peer();
    let Some((mut changed, had)) = remote.daemon().map(|daemon| {
        // What was told to a machine removed since is told to nobody.
        daemon.rings.change_told(|told| {
            for there in told.values_mut() {
                there.retain(|(key, _)| remote.name_of(key).is_some());
            }
        });
        (daemon.rings.over.subscribe(), daemon.rings.told_to(&key))
    }) else {
        return;
    };
    let unsaid: Vec<u64> = (had.iter())
        .filter(|(_, stage)| matches!(stage, Stage::Due | Stage::Sent))
        .map(|(id, _)| *id)
        .collect();
    let Some(late) = remote.daemon().map(|daemon| late(&daemon, &key, &unsaid)) else {
        return;
    };
    let now = Instant::now();
    let mut said = Said {
        late,
        heard: false,
        inputs: inputs_of(&remote, &key),
        again: (had.iter())
            .filter(|(_, stage)| *stage == Stage::Taken)
            .map(|(id, _)| *id)
            .collect(),
        // At once for what the link finds: what comes on it is told by `ring` first.
        tries: Tries(had.iter().map(|(id, _)| (*id, (0, now))).collect()),
        over: (0, None),
    };
    loop {
        changed.borrow_and_update();
        let inputs = inputs_of(&remote, &key);
        if std::mem::replace(&mut said.inputs, inputs) != inputs {
            said.tries.anew(Instant::now());
        }
        let Some(daemon) = remote.daemon() else {
            return;
        };
        let next = say_told(&daemon, &remote, &link, &mut said).await;
        drop(daemon);
        let later = async {
            match next {
                Some(next) => tokio::time::sleep_until(next).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            changed = changed.changed() => if changed.is_err() { return },
            _ = link.closed() => return,
            _ = later => {}
        }
    }
}

/// How many times the machine of `key` said where the user is.
fn inputs_of(remote: &Remote, key: &PublicKey) -> u64 {
    remote.daemon().map_or(0, |daemon| {
        let inputs = daemon.rings.inputs.lock().unwrap();
        inputs.get(key.as_bytes()).copied().unwrap_or_default()
    })
}

/// Of `ids`, which never came to the machine of `key`, those that need the user; the others are
/// kept as missed.
fn late(daemon: &Daemon, key: &PublicKey, ids: &[u64]) -> HashSet<u64> {
    let rows = daemon.read(|store| store.notifications_of(ids));
    let mut late = HashSet::new();
    for (row, _) in rows.unwrap_or_default() {
        if row.needs_you {
            late.insert(row.id);
        } else if rings::waits(&row) {
            came_to(daemon, key, row.id, Stage::Missed);
        }
    }
    late
}

/// Says to the machine of `link` what is due of `said`: when something is next.
async fn say_told(
    daemon: &Arc<Daemon>,
    remote: &Arc<Remote>,
    link: &Link,
    said: &mut Said,
) -> Option<Instant> {
    let key = link.peer();
    let told = daemon.rings.told_to(&key);
    (said.tries.0).retain(|id, _| told.iter().any(|(of, _)| of == id));
    if told.is_empty() {
        return None;
    }
    let ids: Vec<u64> = told.iter().map(|(id, _)| *id).collect();
    let Ok(rows) = daemon.read(|store| store.notifications_of(&ids)) else {
        return Some(Instant::now() + RETRY_MOST);
    };
    let mut next = say_over(daemon, remote, link, &told, &rows, &mut said.over).await;
    // Asked once, when a ring that did not come yet is due.
    let mut at = None;
    for (row, source) in rows.iter().filter(|(row, _)| rings::waits(row)) {
        let stage = told
            .iter()
            .find(|(id, _)| *id == row.id)
            .map(|(_, stage)| *stage);
        let again = stage == Some(Stage::Taken);
        if (again && !said.again.contains(&row.id))
            || matches!(stage, None | Some(Stage::Missed | Stage::Counted))
        {
            continue;
        }
        let mut when = said.tries.when(row.id, Instant::now());
        if when == When::Now {
            if !again {
                if at.is_none() {
                    let asked = daemon.clone();
                    let looked = crate::timings::spawn_blocking(move || presence::at(&asked));
                    at = looked.await.ok();
                }
                // Told somewhere, and the user is not here: looked at again at the next change.
                let elsewhere = match &at {
                    Some(At::There(there)) => *there != key,
                    Some(At::Here) => true,
                    _ => false,
                };
                if elsewhere && daemon.rings.on_a_screen(row.id) {
                    continue;
                }
            }
            let mut says = rings::says_of(daemon, row, source);
            says.again = again;
            says.silent = said.late.contains(&row.id) && said.heard;
            let told = tell(daemon, remote, key, link, &says).await;
            // Heard there whether or not it could be shown.
            said.heard |= said.late.contains(&row.id);
            if told == Told::Taken {
                said.again.remove(&row.id);
                said.tries.0.remove(&row.id);
                continue;
            }
            said.tries.refused(row.id, Instant::now());
            when = said.tries.when(row.id, Instant::now());
        }
        if let When::At(at) = when {
            next = Some(next.map_or(at, |next| next.min(at)));
        }
    }
    next
}

/// Says to the machine of `link` which of `told` are over: when they are said again, not taken.
async fn say_over(
    daemon: &Arc<Daemon>,
    remote: &Remote,
    link: &Link,
    told: &[(u64, Stage)],
    rows: &[(Notification, String)],
    tried: &mut (u32, Option<Instant>),
) -> Option<Instant> {
    let key = link.peer();
    // One the centre forgot is over too.
    let over = told.iter().filter(|(id, _)| {
        let row = rows.iter().find(|(row, _)| row.id == *id);
        !row.is_some_and(|(row, _)| rings::waits(row))
    });
    let (never, over): (Vec<_>, Vec<_>) = over.partition(|(_, stage)| *stage == Stage::Due);
    let ids = |of: Vec<&(u64, Stage)>| of.into_iter().map(|(id, _)| *id).collect::<Vec<u64>>();
    // One sent since it was read is over there too, at the next look.
    daemon.rings.forget_due(&ids(never));
    let over = ids(over);
    if over.is_empty() {
        *tried = (0, None);
        return None;
    }
    if let Some(next) = tried.1.filter(|next| *next > Instant::now()) {
        return Some(next);
    }
    let lane = daemon.rings.lane(&key);
    let _turn = lane.lock().await;
    match send_within(remote, link, Ring::Over(over.clone())).await {
        // A machine of before, put back since, refuses it: it shows none.
        Some(Ok(_) | Err(LinkError::Declined { .. })) => {
            ended(daemon, &key, &over);
            *tried = (0, None);
        }
        _ => {
            let count = tried.0 + 1;
            *tried = (count, Some(next_try(count, Instant::now())));
        }
    }
    tried.1
}

/// What the machine of `peer` says of a notification, of its own or of this one's.
pub(crate) async fn serve(
    remote: &Arc<Remote>,
    peer: PublicKey,
    ring: Ring,
) -> Result<Value, String> {
    ring.check()?;
    let daemon = remote
        .daemon()
        .ok_or_else(|| "the daemon is stopping".to_owned())?;
    let asked = remote.clone();
    let role = crate::timings::spawn_blocking(move || asked.role_of(&peer))
        .await
        .ok()
        .flatten();
    match ring {
        Ring::Show(says) => {
            if role != Some(Role::Runner) {
                return Err("only a runner's notifications ring here".to_owned());
            }
            let _one = daemon.rings.across.lock().await;
            // Its link ended meanwhile: nothing would take the notification off.
            remote.link_of(&peer)?;
            let taken = shown(&daemon, peer, &says).await;
            Ok(json!({"taken": taken}))
        }
        Ring::Over(ids) => {
            // With none named, only the clock is asked.
            if !ids.is_empty() {
                let _one = daemon.rings.across.lock().await;
                forget(&daemon, peer, &ids).await;
            }
            Ok(json!({"now": now_ms()}))
        }
        Ring::Here(here) => {
            daemon.presence.told_there(&peer, here);
            *(daemon.rings.inputs.lock().unwrap())
                .entry(*peer.as_bytes())
                .or_default() += 1;
            // What waits may ring there now.
            daemon.rings.over.send_modify(|count| *count += 1);
            Ok(json!({"now": now_ms()}))
        }
        // A viewer answers nothing: nothing rings there.
        Ring::Act(_) if !matches!(role, Some(Role::Runner | Role::Controller)) => {
            Err("no notification is answered from this device".to_owned())
        }
        Ring::Act(act) => acted(&daemon, peer, act).await.map(|()| json!({})),
    }
}

/// A notification of the machine of `from` that waits. One that was on the desktop, or that nothing
/// here could show before, is put on it with no sound; one this machine had and the user closed, or
/// that rang in the window, is taken already; any other rings.
async fn shown(daemon: &Arc<Daemon>, from: PublicKey, says: &RingSays) -> bool {
    let id = says.notification;
    let hears = rings::hears_of(daemon);
    let was_off = {
        let mut off = daemon.rings.off.lock().unwrap();
        let before = off.len();
        off.retain(|one| *one != (from, id));
        off.len() < before
    };
    rings::let_go(daemon, |of, one| *of == from && one == id);
    let had = (daemon.rings.had.lock().unwrap()).contains(&(*from.as_bytes(), id));
    let taken = if daemon.rings.knows(Some(from), id) {
        true
    } else if was_off {
        rings::show_again(daemon, &hears, Some(from), says).await
    } else if says.again || had {
        true
    } else {
        rings::ring_here(daemon, &hears, Some(from), says).await
    };
    if taken {
        (daemon.rings.had.lock().unwrap()).insert((*from.as_bytes(), id));
    } else {
        // Its sound was heard: it is shown later with none.
        daemon.rings.off.lock().unwrap().push((from, id));
    }
    if was_off || !taken {
        daemon.rings.keep_screen();
    }
    taken
}

/// The user answered a notification of this machine on another's desktop: done as from this one's,
/// and only what it offered, of one that machine was told of and that is not over.
async fn acted(daemon: &Arc<Daemon>, peer: PublicKey, act: RingAct) -> Result<(), String> {
    // Words said again, no answer having come of the first time, which were taken then: the
    // notification they answered is over since.
    if let (RingAction::Write(_), Some(delivery)) = (&act.action, &act.delivery)
        && delivery.starts_with("user-")
        && matches!(daemon.read(|store| store.delivery(delivery)), Ok(Some(_)))
    {
        return Ok(());
    }
    let sent = |(id, stage): &(u64, Stage)| {
        *id == act.notification && matches!(stage, Stage::Sent | Stage::Taken)
    };
    if !daemon.rings.told_to(&peer).iter().any(sent) {
        return Err("it was answered or read already".to_owned());
    }
    let rows = daemon
        .read(|store| store.notifications_of(&[act.notification]))
        .map_err(|error| error.to_string())?;
    let (row, source) = rows.first().ok_or("the notification is gone")?;
    let offers = rings::says_of(daemon, row, source).offers;
    match &act.action {
        RingAction::Allow if act.words.is_none() || !offers.allow => {
            return Err("it is allowed from its card only, which says it whole".to_owned());
        }
        RingAction::Choose(choice) if !offers.choices.contains(choice) => {
            return Err("it is no choice the notification offers".to_owned());
        }
        RingAction::Write(_) if offers.written.is_none() => {
            return Err("the notification takes no written answer".to_owned());
        }
        _ => {}
    }
    rings::answer(daemon, act).await
}

/// The user's answer, given on this machine's desktop, to a notification of the machine of `from`.
/// Words to a bot no answer came of are sent once more, and taken once (`RingAct::delivery`).
pub(crate) async fn act(
    daemon: &Arc<Daemon>,
    from: PublicKey,
    act: RingAct,
) -> Result<(), NotDone> {
    let not = act_once(daemon, from, act.clone()).await;
    match not {
        Err(NotDone { unsure: true, .. }) if matches!(act.action, RingAction::Write(_)) => {
            // Refused now, the first may have been taken all the same.
            act_once(daemon, from, act).await.or(not)
        }
        not => not,
    }
}

async fn act_once(daemon: &Arc<Daemon>, from: PublicKey, act: RingAct) -> Result<(), NotDone> {
    let not = |why: String, unsure: bool| NotDone { why, unsure };
    let remote = remote_of(daemon).ok_or_else(|| not("remote is off".to_owned(), false))?;
    let link = remote.link_of(&from).map_err(|why| not(why, false))?;
    match send_within(&remote, &link, Ring::Act(act)).await {
        Some(Ok(_)) => Ok(()),
        Some(Err(LinkError::Declined { reason, .. })) => Err(not(reason, false)),
        Some(Err(error @ LinkError::Closed(_))) => Err(not(error.to_string(), true)),
        Some(Err(error)) => Err(not(error.to_string(), false)),
        None => {
            let why = format!("{} does not answer", name_of(daemon, &from));
            Err(not(why, true))
        }
    }
}

/// The window could not draw the toast of notification `id` of `machine`: the desktop shows it.
pub(crate) async fn unshown(daemon: &Arc<Daemon>, machine: &str, id: u64) {
    let _one = daemon.rings.across.lock().await;
    let toasted = {
        let mut toasted = daemon.rings.toasted.lock().unwrap();
        let at = (toasted.iter())
            .position(|one| one.says.notification == id && name_of(daemon, &one.from) == machine);
        at.map(|at| toasted.remove(at))
    };
    // Answered, read or gone meanwhile otherwise.
    if let Some(Toasted { from, says }) = toasted {
        rings::show_undrawn(daemon, Some(from), &says).await;
    }
}

/// The notifications `ids` of the machine of `from` leave this one.
async fn forget(daemon: &Arc<Daemon>, from: PublicKey, ids: &[u64]) {
    daemon
        .rings
        .toasted
        .lock()
        .unwrap()
        .retain(|one| one.from != from || !ids.contains(&one.says.notification));
    {
        let mut off = daemon.rings.off.lock().unwrap();
        off.retain(|(of, id)| *of != from || !ids.contains(id));
    }
    rings::let_go(daemon, |of, id| *of == from && ids.contains(&id));
    (daemon.rings.had.lock().unwrap())
        .retain(|(of, id)| of != from.as_bytes() || !ids.contains(id));
    daemon.rings.keep_screen();
    for id in ids {
        rings::withdraw(daemon, Some(from), *id).await;
    }
}

/// Takes the notifications of the other machines `of` says off the desktop, kept to be shown again
/// once their machine is back.
pub(crate) async fn take_off(daemon: &Arc<Daemon>, of: impl Fn(&PublicKey) -> bool) {
    let _one = daemon.rings.across.lock().await;
    // A toast folds away by itself.
    daemon
        .rings
        .toasted
        .lock()
        .unwrap()
        .retain(|one| !of(&one.from));
    // Off still, and held no more: nothing would answer it.
    rings::let_go(daemon, |from, _| of(from));
    let shown: Vec<_> = {
        let shown = daemon.rings.shown.lock().unwrap();
        (shown.iter())
            .filter(|(_, one)| one.from.as_ref().is_some_and(&of))
            .map(|(shown, _)| shown.clone())
            .collect()
    };
    for shown in shown {
        if let Some(one) = rings::take_from_the_desktop(daemon, &shown).await
            && let Some(from) = one.from
        {
            let taken = (from, one.says.notification);
            daemon.rings.off.lock().unwrap().push(taken);
            daemon.rings.keep_screen();
        }
    }
}

/// The link to the machine of `peer` ended. One made again meanwhile
/// keeps them.
pub(crate) async fn unlinked(remote: Arc<Remote>, peer: PublicKey) {
    if let Some(daemon) = remote.daemon() {
        take_off(&daemon, |from| {
            *from == peer && remote.link_of(from).is_err()
        })
        .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many times a ring that is never taken is said, and for how long, from `now`.
    fn said(tries: &mut Tries, now: &mut Instant) -> (u32, Duration) {
        let (start, mut count) = (*now, 0);
        loop {
            match tries.when(1, *now) {
                When::Now => {
                    count += 1;
                    assert!(count <= 100, "it never stops");
                    tries.refused(1, *now);
                }
                When::At(next) => *now = next,
                When::GivenUp => return (count, *now - start),
            }
        }
    }

    #[test]
    fn a_ring_not_taken_is_said_again_for_some_minutes_and_no_more() {
        let (mut tries, mut now) = (Tries::default(), Instant::now());
        let (count, whole) = said(&mut tries, &mut now);
        assert_eq!(count, RING_TRIES);
        assert!(whole > Duration::from_secs(60) && whole < Duration::from_secs(300));

        // However long it waits, until the user is at the machine.
        now += Duration::from_secs(3600);
        assert_eq!(tries.when(1, now), When::GivenUp);
        tries.anew(now);
        assert_eq!(said(&mut tries, &mut now).0, RING_TRIES);
    }
}
