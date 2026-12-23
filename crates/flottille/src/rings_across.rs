//! Where what rings rings (#2332, `docs/design.md`, §11, `docs/remote.md`, `ring`): on the machine
//! the user is at, whichever machine it comes from, by the very code that rings there for its own
//! (`rings::ring_here`). When nobody knows where the user is, or nothing there can tell them, it
//! rings on every machine linked, and what is answered or read on one leaves the others.
//!
//! The machine it comes from decides that it rings, keeps whom it told, and tells them once it is
//! over; it takes the user's answers. A machine that shows another's notification takes it off
//! when that machine goes off (nothing answers it then), and once it is back asks which still
//! wait, to show them again with no sound.

use std::sync::Arc;
use std::time::Duration;

use flottille_link::{
    Link, LinkError, MachineMessage, Message, PublicKey, Ring, RingAct, RingAction, RingSays, Role,
    UNKNOWN_MESSAGE,
};
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::link::Remote;
use crate::presence::{self, At};
use crate::rings::{self, Kept};
use crate::system_notifications::{ANSWER_WITHIN, Hears};

/// How long another machine has to take a word of a notification: its desktop's two calls. One that
/// hangs holds the others up no longer.
const TAKEN_WITHIN: Duration = Duration::from_secs(2 * ANSWER_WITHIN.as_secs());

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
/// when nothing there could tell them.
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
    let tell = |(key, link): (PublicKey, Link)| {
        let (remote, says) = (remote.clone(), &says);
        async move {
            match remote {
                Some(remote) => tell(daemon, &remote, key, link, says).await,
                None => false,
            }
        }
    };
    let taken = match &at {
        At::Here => rings::ring_here(daemon, hears, None, &says).await,
        At::There(key) => match others.iter().position(|(other, _)| other == key) {
            Some(there) => tell(others.remove(there)).await,
            None => false,
        },
        At::Unknown => false,
    };
    if taken {
        return;
    }
    let here = async {
        if at != At::Here {
            rings::ring_here(daemon, hears, None, &says).await;
        }
    };
    futures::future::join(
        here,
        futures::future::join_all(others.into_iter().map(tell)),
    )
    .await;
}

/// Tells the machine of `key` that `says` rings there: whether it told the user.
async fn tell(
    daemon: &Arc<Daemon>,
    remote: &Remote,
    key: PublicKey,
    link: Link,
    says: &RingSays,
) -> bool {
    let id = says.notification;
    // Kept before it is sent: an answer that never comes may still have been shown there.
    told_to(daemon, id, key);
    match send(remote, &link, Ring::Show(Box::new(says.clone()))).await {
        Some(Ok(answer)) if answer["taken"] == true => return true,
        None => return false,
        Some(Ok(_)) => {}
        Some(Err(LinkError::Declined { reason, .. })) if reason == UNKNOWN_MESSAGE => {
            remote.rings_not_there(&key);
        }
        Some(Err(error)) => {
            let name = name_of(daemon, &key);
            eprintln!("flottille daemon: notification {id} did not ring on {name}: {error}");
        }
    }
    let mut told = daemon.rings.told.lock().unwrap();
    if let Some(there) = told.get_mut(&id) {
        there.retain(|told| *told != key);
        if there.is_empty() {
            told.remove(&id);
        }
    }
    false
}

/// Keeps that notification `id` of this machine is shown on the machine of `key`.
fn told_to(daemon: &Daemon, id: u64, key: PublicKey) {
    let mut told = daemon.rings.told.lock().unwrap();
    let there = told.entry(id).or_default();
    if !there.contains(&key) {
        there.push(key);
    }
}

/// `ring` sent on `link`: `None` when no answer came in time.
async fn send(remote: &Remote, link: &Link, ring: Ring) -> Option<Result<Value, LinkError>> {
    let message = Message::Machine(MachineMessage::Ring(ring));
    tokio::time::timeout(TAKEN_WITHIN, remote.send(link, &message))
        .await
        .ok()
}

/// The notifications `ids` of this machine were answered or read: they leave the machines told of
/// them. One that is off took them off its screen, and asks about them once it is back.
pub(crate) async fn over(daemon: &Arc<Daemon>, ids: Vec<u64>) {
    let mut of: Vec<(PublicKey, Vec<u64>)> = Vec::new();
    {
        let mut told = daemon.rings.told.lock().unwrap();
        for id in ids {
            for key in told.remove(&id).unwrap_or_default() {
                match of.iter_mut().find(|(there, _)| *there == key) {
                    Some((_, ids)) => ids.push(id),
                    None => of.push((key, vec![id])),
                }
            }
        }
    }
    let Some(remote) = remote_of(daemon).filter(|_| !of.is_empty()) else {
        return;
    };
    let telling = of.into_iter().filter_map(|(key, ids)| {
        let link = remote.link_of(&key).ok()?;
        let remote = &remote;
        Some(async move { send(remote, &link, Ring::Over(ids)).await })
    });
    futures::future::join_all(telling).await;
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
            let taken = rings::ring_here(&daemon, &hears, Some(peer), &says).await;
            Ok(json!({"taken": taken}))
        }
        Ring::Over(ids) => {
            let _one = daemon.rings.across.lock().await;
            forget(&daemon, peer, &ids).await;
            Ok(json!({}))
        }
        // A viewer answers nothing and reads nothing: nothing rings there.
        _ if !matches!(role, Some(Role::Runner | Role::Controller)) => {
            Err("no notification rings on this device".to_owned())
        }
        Ring::Stands(ids) => {
            // Told again before they are read: one answered from now on is told as over.
            for id in &ids {
                told_to(&daemon, *id, peer);
            }
            let rows = daemon
                .read(|store| store.notifications_of(&ids))
                .map_err(|error| error.to_string())?;
            let stands: Vec<u64> = (rows.iter())
                .filter(|(row, _)| rings::waits(row))
                .map(|(row, _)| row.id)
                .collect();
            Ok(json!({"stands": stands}))
        }
        Ring::Act(act) => acted(&daemon, peer, act).await.map(|()| json!({})),
    }
}

/// The user answered a notification of this machine on another's desktop: done as from this one's,
/// and only what it offered, of one that machine was told of and that is not over.
async fn acted(daemon: &Arc<Daemon>, peer: PublicKey, act: RingAct) -> Result<(), String> {
    let told = {
        let told = daemon.rings.told.lock().unwrap();
        (told.get(&act.notification)).is_some_and(|there| there.contains(&peer))
    };
    if !told {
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
    match send(&remote, &link, act).await {
        Some(Ok(_)) => Ok(()),
        Some(Err(LinkError::Declined { reason, .. })) => Err(reason),
        Some(Err(error)) => Err(error.to_string()),
        None => Err(format!("{} does not answer", name_of(daemon, &from))),
    }
}

/// The window could not draw the toast of notification `id` of `machine`: the desktop shows it.
pub(crate) async fn unshown(daemon: &Arc<Daemon>, machine: &str, id: u64) {
    let _one = daemon.rings.across.lock().await;
    let kept = {
        let mut kept = daemon.rings.kept.lock().unwrap();
        let at = kept.iter().position(|one| {
            !one.taken_off && one.says.notification == id && name_of(daemon, &one.from) == machine
        });
        at.map(|at| kept.remove(at))
    };
    // Answered, read or gone meanwhile otherwise.
    if let Some(Kept { from, says, .. }) = kept {
        rings::show_undrawn(daemon, Some(from), &says).await;
    }
}

/// The notifications `ids` of the machine of `from` leave this one.
async fn forget(daemon: &Arc<Daemon>, from: PublicKey, ids: &[u64]) {
    daemon
        .rings
        .kept
        .lock()
        .unwrap()
        .retain(|one| one.from != from || !ids.contains(&one.says.notification));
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
        .kept
        .lock()
        .unwrap()
        .retain(|one| one.taken_off || !of(&one.from));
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
            daemon.rings.kept.lock().unwrap().push(Kept {
                from,
                says: one.says,
                taken_off: true,
            });
        }
    }
}

/// The link to the machine of `peer` ended. One made again meanwhile asks about them itself.
pub(crate) async fn unlinked(remote: Arc<Remote>, peer: PublicKey) {
    if let Some(daemon) = remote.daemon() {
        take_off(&daemon, |from| {
            *from == peer && remote.link_of(from).is_err()
        })
        .await;
    }
}

/// A link to the machine of `peer` was made: what of its notifications this one had on its screen
/// still waits is shown again, and the rest forgotten.
pub(crate) async fn linked(remote: Arc<Remote>, peer: PublicKey) {
    let Some(daemon) = remote.daemon() else {
        return;
    };
    let _one = daemon.rings.across.lock().await;
    let mut ids: Vec<u64> = {
        let shown = daemon.rings.shown.lock().unwrap();
        let kept = daemon.rings.kept.lock().unwrap();
        let shown = shown.values().filter(|one| one.from == Some(peer));
        let kept = kept.iter().filter(|one| one.from == peer);
        shown
            .map(|one| one.says.notification)
            .chain(kept.map(|one| one.says.notification))
            .collect()
    };
    let Ok(link) = remote.link_of(&peer) else {
        return;
    };
    if ids.is_empty() {
        return;
    }
    // Not answered: the link ended again, and the next one asks.
    let Some(Ok(answer)) = send(&remote, &link, Ring::Stands(ids.clone())).await else {
        return;
    };
    let stands: Vec<u64> = (answer["stands"].as_array().into_iter().flatten())
        .filter_map(Value::as_u64)
        .collect();
    ids.retain(|id| !stands.contains(id));
    forget(&daemon, peer, &ids).await;
    let back: Vec<Kept> = {
        let mut kept = daemon.rings.kept.lock().unwrap();
        let (back, rest) = std::mem::take(&mut *kept)
            .into_iter()
            .partition(|one| one.from == peer && one.taken_off);
        *kept = rest;
        back
    };
    let hears = rings::hears_of(&daemon);
    for one in back {
        rings::to_the_desktop(&daemon, &hears, Some(peer), &one.says, 0, false).await;
    }
}
