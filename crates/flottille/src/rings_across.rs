//! Where what rings rings (#2332, `docs/design.md`, §11, `docs/remote.md`, `ring`): on the machine
//! the user is at, whichever machine it comes from, by the very code that rings there for its own
//! (`rings::ring_here`). When nobody knows where the user is, or nothing there can tell them, it
//! rings on every machine linked, and what is answered or read on one leaves the others.
//!
//! The machine it comes from decides that it rings, keeps whom it told, and tells them once it is
//! over; it takes the user's answers. A machine that shows another's notification takes it off
//! when that machine goes off (nothing answers it then). Each time the two are linked, the one it
//! comes from says again what it told and still waits, and what is over: what was on the other's
//! screen is shown again there, with no sound, and the rest leaves it.
//!
//! The rings of different machines go apart: one that is slow delays only its own.

use std::sync::Arc;
use std::time::Duration;

use flottille_core::store::now_ms;
use flottille_link::{
    Link, LinkError, MachineMessage, Message, PublicKey, Ring, RingAct, RingAction, RingHere,
    RingSays, Role, UNKNOWN_MESSAGE,
};
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::link::Remote;
use crate::presence::{self, At};
use crate::rings::{self, Toasted};
use crate::system_notifications::{ANSWER_WITHIN, Hears};

/// How long another machine has to take a word of a notification: its desktop's two calls.
const TAKEN_WITHIN: Duration = Duration::from_secs(2 * ANSWER_WITHIN.as_secs());
/// How long the machine the user is at has to ring, before the others do.
const RINGS_WITHIN: Duration = Duration::from_secs(3);
/// The first wait before a word that was not taken is said again; it doubles up to `RETRY_MOST`.
const RETRY: Duration = Duration::from_secs(1);
const RETRY_MOST: Duration = Duration::from_secs(60);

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
        let ringing = remote_of(&asked).map(|remote| (remote.ringing(), remote));
        (presence::at(&asked), ringing)
    });
    let (at, ringing) = looked.await.unwrap_or((At::Here, None));
    let (mut others, remote) = match ringing {
        Some((others, remote)) => (others, Some(remote)),
        None => (Vec::new(), None),
    };
    let there = match &at {
        At::There(key) => {
            (others.iter().position(|(other, _)| other == key)).map(|there| others.remove(there))
        }
        _ => None,
    };
    match (there, remote.clone()) {
        (Some((key, link)), Some(remote)) => {
            let (daemon, hears) = (daemon.clone(), hears.clone());
            tokio::spawn(async move {
                let told = tell(&daemon, &remote, key, &link, &says, RINGS_WITHIN).await;
                if told == Told::Taken {
                    return;
                }
                everywhere(&daemon, Some(&remote), others, &says);
                rings::ring_here(&daemon, &hears, None, &says).await;
                // Answered or read while it was on its way.
                if !waits(&daemon, says.notification) {
                    rings::withdraw(&daemon, None, says.notification).await;
                }
            });
        }
        _ if at == At::Here => {
            if !rings::ring_here(daemon, hears, None, &says).await {
                everywhere(daemon, remote.as_ref(), others, &says);
            }
        }
        _ => {
            everywhere(daemon, remote.as_ref(), others, &says);
            rings::ring_here(daemon, hears, None, &says).await;
        }
    }
}

/// Rings `says` on each of `others`, apart.
fn everywhere(
    daemon: &Arc<Daemon>,
    remote: Option<&Arc<Remote>>,
    others: Vec<(PublicKey, Link)>,
    says: &RingSays,
) {
    let Some(remote) = remote else {
        return;
    };
    for (key, link) in others {
        let (daemon, remote, says) = (daemon.clone(), remote.clone(), says.clone());
        tokio::spawn(async move {
            tell(&daemon, &remote, key, &link, &says, TAKEN_WITHIN).await;
        });
    }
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
    /// Nothing there could show it, or it is a machine of before.
    Not,
    /// No answer: it may have rung all the same.
    Unsaid,
}

/// Tells the machine of `key` that `says` rings there.
async fn tell(
    daemon: &Arc<Daemon>,
    remote: &Remote,
    key: PublicKey,
    link: &Link,
    says: &RingSays,
    within: Duration,
) -> Told {
    let id = says.notification;
    let sent = async {
        let lane = daemon.rings.lane(&key);
        let _turn = lane.lock().await;
        // Kept before it is sent: an answer that never comes may still have been shown there.
        daemon.rings.change_told(|told| {
            let there = told.entry(id).or_default();
            if !there.contains(&key) {
                there.push(key);
            }
        });
        // Over while it waited its turn: what is told of it next is that it is over.
        if !waits(daemon, id) {
            return None;
        }
        Some(send(remote, link, Ring::Show(Box::new(says.clone()))).await)
    };
    let sent = match tokio::time::timeout(within, sent).await {
        Ok(None) => return Told::Taken,
        Ok(Some(sent)) => sent,
        Err(_) => return Told::Unsaid,
    };
    match sent {
        Ok(answer) if answer["taken"] == true => return Told::Taken,
        Ok(_) => {}
        Err(LinkError::Declined { reason, .. }) => {
            if reason == UNKNOWN_MESSAGE {
                remote.rings_not_there(&key);
            } else {
                let name = name_of(daemon, &key);
                eprintln!("flottille daemon: {name} refused notification {id}: {reason}");
            }
        }
        Err(_) => return Told::Unsaid,
    }
    // Shown again there later, where it was: only a ring refused is told no more.
    if !says.again {
        ended(daemon, &key, &[id]);
    }
    Told::Not
}

/// The machine of `key` has the notifications `ids` of this one no more.
fn ended(daemon: &Daemon, key: &PublicKey, ids: &[u64]) {
    daemon.rings.change_told(|told| {
        for id in ids {
            if let Some(there) = told.get_mut(id) {
                there.retain(|told| told != key);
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
/// made, and at each input. A machine of before refuses it, and is known as one that does not ring.
pub(crate) async fn say_where(remote: Arc<Remote>, link: Link) {
    let Some(mut changes) = remote.daemon().map(|daemon| daemon.presence.changes()) else {
        return;
    };
    let mut said = None;
    let mut wait = RETRY;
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
            let here = RingHere {
                age_ms: now_ms().saturating_sub(at),
                focused,
            };
            match send_within(&remote, &link, Ring::Here(here)).await {
                Some(Ok(_)) => {
                    said = last;
                    wait = RETRY;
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

/// Keeps the machine of `link`, while it lasts, up to date with what of this machine's it was told:
/// first what still waits, said again, since its screen may have lost it; then each that is over, as
/// it is. What is not taken is said again.
pub(crate) async fn keep_told(remote: Arc<Remote>, link: Link) {
    let key = link.peer();
    let Some((mut over, mut again)) = remote.daemon().map(|daemon| {
        // What was told to a machine removed since is told to nobody.
        daemon.rings.change_told(|told| {
            for there in told.values_mut() {
                there.retain(|key| remote.name_of(key).is_some());
            }
        });
        (daemon.rings.over.subscribe(), daemon.rings.told_to(&key))
    }) else {
        return;
    };
    let mut wait = RETRY;
    loop {
        over.borrow_and_update();
        let Some(daemon) = remote.daemon() else {
            return;
        };
        let failed = !say_told(&daemon, &remote, &link, &mut again).await;
        drop(daemon);
        if !failed {
            wait = RETRY;
        }
        tokio::select! {
            changed = over.changed(), if !failed => if changed.is_err() { return },
            _ = link.closed() => return,
            _ = tokio::time::sleep(wait), if failed => wait = (wait * 2).min(RETRY_MOST),
        }
    }
}

/// Says to the machine of `link` which of the notifications told to it are over, and `again` those
/// that wait, taken out as they are said. Whether all was taken.
async fn say_told(
    daemon: &Arc<Daemon>,
    remote: &Remote,
    link: &Link,
    again: &mut Vec<u64>,
) -> bool {
    let key = link.peer();
    let told = daemon.rings.told_to(&key);
    if told.is_empty() {
        again.clear();
        return true;
    }
    let Ok(rows) = daemon.read(|store| store.notifications_of(&told)) else {
        return false;
    };
    // One the centre forgot is over too.
    let mut over = told;
    over.retain(|id| {
        !rows
            .iter()
            .any(|(row, _)| row.id == *id && rings::waits(row))
    });
    if !over.is_empty() {
        let lane = daemon.rings.lane(&key);
        let _turn = lane.lock().await;
        match send_within(remote, link, Ring::Over(over.clone())).await {
            Some(Ok(_)) => ended(daemon, &key, &over),
            // A machine of before, put back since: it shows none.
            Some(Err(LinkError::Declined { .. })) => ended(daemon, &key, &over),
            _ => return false,
        }
    }
    let mut all = true;
    for (row, source) in rows.iter().filter(|(row, _)| rings::waits(row)) {
        if !again.contains(&row.id) {
            continue;
        }
        let mut says = rings::says_of(daemon, row, source);
        says.again = true;
        match tell(daemon, remote, key, link, &says, TAKEN_WITHIN).await {
            Told::Unsaid => all = false,
            Told::Taken | Told::Not => again.retain(|id| *id != row.id),
        }
    }
    all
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
            let hears = rings::hears_of(&daemon);
            let taken = match says.again {
                false => rings::ring_here(&daemon, &hears, Some(peer), &says).await,
                true => rung_again(&daemon, &hears, peer, &says).await,
            };
            Ok(json!({"taken": taken}))
        }
        Ring::Over(ids) => {
            let _one = daemon.rings.across.lock().await;
            forget(&daemon, peer, &ids).await;
            Ok(json!({}))
        }
        Ring::Here(here) => {
            daemon.presence.told_there(&peer, here);
            Ok(json!({}))
        }
        // A viewer answers nothing: nothing rings there.
        Ring::Act(_) if !matches!(role, Some(Role::Runner | Role::Controller)) => {
            Err("no notification is answered from this device".to_owned())
        }
        Ring::Act(act) => acted(&daemon, peer, act).await.map(|()| json!({})),
    }
}

/// A notification of the machine of `from` that still waits: back on the desktop if it was on it,
/// and nothing for one the user closed, or that rang in the window or not at all.
async fn rung_again(daemon: &Arc<Daemon>, hears: &Hears, from: PublicKey, says: &RingSays) -> bool {
    let one = (from, says.notification);
    let was = {
        let mut off = daemon.rings.off.lock().unwrap();
        let before = off.len();
        off.retain(|off| *off != one);
        off.len() < before
    };
    if !was || daemon.rings.knows(Some(from), says.notification) {
        return true;
    }
    let taken = rings::show_again(daemon, hears, Some(from), says).await;
    if !taken {
        daemon.rings.off.lock().unwrap().push(one);
    }
    daemon.rings.keep_screen();
    taken
}

/// The user answered a notification of this machine on another's desktop: done as from this one's,
/// and only what it offered, of one that machine was told of and that is not over.
async fn acted(daemon: &Arc<Daemon>, peer: PublicKey, act: RingAct) -> Result<(), String> {
    if !daemon.rings.told_to(&peer).contains(&act.notification) {
        return Err("it was answered or read already".to_owned());
    }
    let rows = daemon
        .read(|store| store.notifications_of(&[act.notification]))
        .map_err(|error| error.to_string())?;
    let number = rows
        .first()
        .and_then(|(_, source)| rings::request_of(source))
        .ok_or_else(|| "the notification is of no request".to_owned())?;
    if act.action == RingAction::Allow
        && (act.words.is_none() || rings::whole_of(daemon, number).is_none())
    {
        return Err("it is allowed from its card only, which says it whole".to_owned());
    }
    rings::answer(daemon, number, act.action, act.words).await
}

/// The user's answer, given on this machine's desktop, to a notification of the machine of `from`.
pub(crate) async fn act(
    daemon: &Arc<Daemon>,
    from: PublicKey,
    notification: u64,
    action: RingAction,
    words: Option<String>,
) -> Result<(), String> {
    let remote = remote_of(daemon).ok_or_else(|| "remote is off".to_owned())?;
    let link = remote.link_of(&from)?;
    let act = Ring::Act(RingAct {
        notification,
        action,
        words,
    });
    match send_within(&remote, &link, act).await {
        Some(Ok(_)) => Ok(()),
        Some(Err(LinkError::Declined { reason, .. })) => Err(reason),
        Some(Err(error)) => Err(error.to_string()),
        None => Err(format!("{} does not answer", name_of(daemon, &from))),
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
