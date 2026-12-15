//! The user's global memory through the hub (`docs/memory.md`, "Machines and the hub"): while a
//! session to a hub that keeps it is open, this machine asks for what the hub kept since its last
//! mark, opens and checks each copy and keeps it, applies each removal, and gives the hub what
//! changed here, each global entry and type sealed for every machine of the members. A project's
//! entry is never read here: the store gives the global ones alone. The same code on every
//! machine.
//!
//! What this machine gives is found by comparing what it has with what it knows the hub holds
//! (`memory_hub` in the store): an entry it has and the hub does not, or holds older, is given; one
//! the hub holds and this machine no longer has was removed here, and its removal is given. So a
//! change made with the hub out of reach, or before there was a hub, is given at the next session.
//!
//! **The latest change of an id wins**, by its time; the text that lost is kept as a revision. A
//! copy whose sealer is not a member's runner or controller is **refused**, and what this machine
//! kept of a copy whose sealer has since left the members, or may only view, is **dropped**, as a
//! value of all machines is (`crate::shared`): neither can be proved the user's any more. A copy
//! sealed before a machine was paired is sealed again for it by the first machine that sees it
//! missing. A hub of before is asked nothing (`Asker::takes_memory`).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use flottille_core::store::{Global, HubCopy, TYPE_PREFIX};
use flottille_link::{
    Ask, Asker, ControlError, ENTRY_LIMIT, Forgotten, MachineKey, Members, PublicKey, Remembered,
    Role,
};
use serde_json::Value;
use tokio::sync::mpsc;

use crate::daemon::Daemon;
use crate::link::hex_of;

/// How long the hub may take to answer an ask.
const ASK_WAIT: Duration = Duration::from_secs(10);

/// What the session tells the memory's side of it.
pub(crate) enum Told {
    /// A page of what changed in the hub's memory (`Pushed::Memory`).
    Page {
        epoch: String,
        since: u64,
        until: u64,
        entries: Vec<Remembered>,
        removed: Vec<Forgotten>,
    },
    /// The member list, checked.
    Members(Box<Members>),
}

/// What is given the hub.
enum Give {
    Remember(Box<(Remembered, HubCopy)>),
    Forget(Box<Forgotten>),
}

/// Keeps the global memory with the hub of one session, until the session ends (the task is
/// dropped with it). `members` is the list as last checked, if any.
pub(crate) async fn keep(
    daemon: Arc<Daemon>,
    key: MachineKey,
    asker: Asker,
    mut members: Option<Members>,
    mut told: mpsc::UnboundedReceiver<Told>,
) {
    let key = Arc::new(key);
    let Some(mut events) = daemon.live() else {
        return;
    };
    // Asked once the memory is on; given to once the first page was taken, so that a change of
    // another machine is known before this one's is weighed against it.
    let mut asked = false;
    let mut taken = false;
    loop {
        if !asked && crate::memory::is_on(&daemon.paths) {
            let mark = blocking(&daemon, |daemon| {
                daemon.read(|store| store.memory_hub_mark()).ok().flatten()
            })
            .await
            .flatten();
            let (epoch, since) = mark.unwrap_or_default();
            match tokio::time::timeout(ASK_WAIT, asker.ask(Ask::Memory { since, epoch })).await {
                Ok(Ok(())) => asked = true,
                Ok(Err(error)) => {
                    eprintln!("flottille daemon: the global memory was not asked for: {error}");
                    return;
                }
                Err(_) => {}
            }
        }
        let mut give = false;
        tokio::select! {
            told = told.recv() => match told {
                None => return,
                Some(Told::Members(list)) => {
                    let list = *list;
                    members = Some(list.clone());
                    let (daemon, key) = (daemon.clone(), key.clone());
                    blocking(&daemon, move |daemon| left(daemon, &key, &list)).await;
                    give = taken;
                }
                Some(Told::Page { epoch, since, until, entries, removed }) => {
                    let Some(list) = members.clone() else { continue };
                    if !crate::memory::is_on(&daemon.paths) {
                        continue;
                    }
                    let key = key.clone();
                    blocking(&daemon, move |daemon| {
                        take(daemon, &key, &list, &epoch, since, until, entries, removed)
                    })
                    .await;
                    taken = true;
                    give = true;
                }
            },
            event = events.recv() => match event {
                Ok(event) if !changes_global(&event.name, &event.data) => continue,
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => give = taken,
                Err(_) => return,
            },
            // The memory turned on again since: asked then.
            _ = tokio::time::sleep(ASK_WAIT), if !asked => {}
        }
        // What came meanwhile is given in the same round.
        while let Ok(event) = events.try_recv() {
            give |= taken && changes_global(&event.name, &event.data);
        }
        if give
            && crate::memory::is_on(&daemon.paths)
            && let Some(list) = &members
        {
            given(&daemon, &key, &asker, list).await;
        }
    }
}

/// Whether an event may change what this machine gives the hub.
fn changes_global(name: &str, data: &Value) -> bool {
    match name {
        "memory.written" | "memory.changed" => {
            data["scope"] == "global" || data["change"] == "moved"
        }
        "memory.type_changed" | "memory.settings_changed" => true,
        _ => false,
    }
}

/// `work` on a blocking thread, with the daemon.
async fn blocking<T: Send + 'static>(
    daemon: &Arc<Daemon>,
    work: impl FnOnce(&Daemon) -> T + Send + 'static,
) -> Option<T> {
    let daemon = daemon.clone();
    crate::timings::spawn_blocking(move || work(&daemon))
        .await
        .ok()
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

/// What a copy of `plain` holds once sealed for `machines` machines (`Remembered::size`): its id,
/// the entry encrypted with its tag, and each machine's key with its box.
fn sealed_size(plain: &Value, machines: usize) -> usize {
    const ID: usize = "G-7Q2MXK4D".len();
    const TAG: usize = 16;
    const BOX: usize = 32 + 48;
    ID + plain.to_string().len() + TAG + machines * BOX
}

/// Why the hub would refuse a global entry of `plain`, sealed for every machine of the members:
/// said to the memory writer before it files the entry. Nothing to weigh without a hub.
pub(crate) fn too_large(daemon: &Daemon, plain: &Value) -> Option<String> {
    let remote = crate::link::remote_of(daemon).ok()?;
    let (_, members) = remote.control.get()?.checked().ok()?;
    let machines = crate::shared::machines(&members).len();
    let size = sealed_size(plain, machines);
    (size > ENTRY_LIMIT).then(|| {
        format!(
            "refused: sealed for your {machines} machines this global entry holds {size} bytes, \
             and the hub keeps {ENTRY_LIMIT} at most an entry: shorten it"
        )
    })
}

/// `held` as this machine would hold it now: its links to entries this machine does not have are
/// none of its own (made once the entry comes).
fn as_here(held: &Value, ids: &[&str]) -> Value {
    let mut held = held.clone();
    if let Some(links) = held.get_mut("links").and_then(Value::as_array_mut) {
        links.retain(|link| link["entry"].as_str().is_some_and(|id| ids.contains(&id)));
    }
    held
}

/// When this machine's `global` changed, as it is given: the time the hub's copy has when this
/// machine has the same, else the change's own, later than that copy.
fn version(global: &Global, held: Option<&HubCopy>, ids: &[&str]) -> (u64, bool) {
    match held {
        Some(held) if as_here(&held.plain, ids) == global.plain => (held.at, true),
        Some(held) => (
            global.updated_at.unwrap_or_else(now).max(held.at + 1),
            false,
        ),
        None => (global.updated_at.unwrap_or_else(now), false),
    }
}

/// Whether the machine `hex` may write the user's memory: a member's runner or controller.
fn writes(members: &Members, hex: &str) -> bool {
    members.members().iter().any(|member| {
        member.role != Role::Viewer
            && member
                .machine
                .as_ref()
                .is_some_and(|key| hex_of(key) == hex)
    })
}

/// A page of the hub's memory taken: each copy checked, opened and kept when it is later than
/// this machine's, each removal applied, and the mark kept.
#[allow(clippy::too_many_arguments)]
fn take(
    daemon: &Daemon,
    key: &MachineKey,
    members: &Members,
    epoch: &str,
    since: u64,
    until: u64,
    mut entries: Vec<Remembered>,
    removed: Vec<Forgotten>,
) {
    let mark = daemon.read(|store| store.memory_hub_mark()).ok().flatten();
    // Another hub, or this one reset: it holds nothing of what it was given, which is given
    // again.
    if since == 0 && mark.as_ref().is_some_and(|(kept, _)| kept != epoch) {
        let _ = daemon.read(|store| store.clear_memory_hub());
    }
    // The types first: an entry is of one.
    entries.sort_by_key(|copy| !copy.id.starts_with(TYPE_PREFIX));
    let mut linked = Vec::new();
    for copy in entries {
        if let Err(why) = copy.check(members) {
            eprintln!(
                "flottille daemon: {} of the global memory is refused: {why}",
                copy.id
            );
            continue;
        }
        let Some(plain) = copy.open(key) else {
            // Sealed before this machine was paired: another seals it again for it.
            continue;
        };
        let Ok(plain) = serde_json::from_slice::<Value>(&plain) else {
            eprintln!(
                "flottille daemon: {} of the global memory is not one this version reads",
                copy.id
            );
            continue;
        };
        let (Ok(globals), Ok(held)) = (
            daemon.read(|store| store.global_memory()),
            daemon.read(|store| store.memory_hub_copies()),
        ) else {
            return;
        };
        let ids: Vec<&str> = globals.iter().map(|global| global.id.as_str()).collect();
        let held = held.into_iter().find(|held| held.id == copy.id);
        let taken = HubCopy {
            id: copy.id.clone(),
            at: copy.at,
            plain,
            sealer: hex_of(&copy.from),
            sealed_for: copy.recipients().map(hex_of).collect(),
        };
        let take = match globals.iter().find(|global| global.id == copy.id) {
            // Removed here: the removal is given.
            None if held.is_some() => false,
            None => true,
            Some(global) => {
                let (at, same) = version(global, held.as_ref(), &ids);
                // The same: what the hub holds of it is said (sealed for more machines, say).
                if same && copy.at == at {
                    let _ = daemon.read(|store| store.set_memory_hub_copy(&taken));
                }
                copy.at > at || (copy.at == at && !same)
            }
        };
        if !take {
            continue;
        }
        if taken.plain["links"]
            .as_array()
            .is_some_and(|links| !links.is_empty())
        {
            linked.push(taken.clone());
        }
        if let Err(error) = daemon.write_all(|store| Ok(((), store.take_global_memory(&taken)?))) {
            eprintln!(
                "flottille daemon: {} of the global memory is not kept: {error}",
                taken.id
            );
        }
    }
    // A link to an entry of the same page is made once both are here.
    for taken in linked {
        let _ = daemon.write_all(|store| Ok(((), store.take_global_memory(&taken)?)));
    }
    for removal in removed {
        if let Err(why) = removal.check(members) {
            eprintln!(
                "flottille daemon: the removal of {} from the global memory is refused: {why}",
                removal.id
            );
            continue;
        }
        let (Ok(globals), Ok(held)) = (
            daemon.read(|store| store.global_memory()),
            daemon.read(|store| store.memory_hub_copies()),
        ) else {
            return;
        };
        let ids: Vec<&str> = globals.iter().map(|global| global.id.as_str()).collect();
        let held = held.into_iter().find(|held| held.id == removal.id);
        let later_here = globals
            .iter()
            .find(|global| global.id == removal.id)
            .is_some_and(|global| version(global, held.as_ref(), &ids).0 > removal.at);
        if later_here {
            continue;
        }
        if let Err(error) =
            daemon.write_all(|store| Ok(((), store.forget_global_memory(&removal.id)?)))
        {
            eprintln!(
                "flottille daemon: {} is not removed from the global memory: {error}",
                removal.id
            );
        }
    }
    if let Err(error) = daemon.read(|store| store.set_memory_hub_mark(epoch, until)) {
        eprintln!("flottille daemon: the hub's mark of the global memory is not kept: {error}");
    }
}

/// What this machine kept of copies whose sealer left the members, or may only view now, dropped:
/// its signature no longer proves it the user's. A change made here since stays, and is given as
/// this machine's.
fn left(daemon: &Daemon, key: &MachineKey, members: &Members) {
    let own = hex_of(&key.public());
    let (Ok(globals), Ok(held)) = (
        daemon.read(|store| store.global_memory()),
        daemon.read(|store| store.memory_hub_copies()),
    ) else {
        return;
    };
    let ids: Vec<&str> = globals.iter().map(|global| global.id.as_str()).collect();
    for copy in held
        .iter()
        .filter(|copy| copy.sealer != own && !writes(members, &copy.sealer))
    {
        let changed_here = globals
            .iter()
            .find(|global| global.id == copy.id)
            .is_some_and(|global| !version(global, Some(copy), &ids).1);
        let dropped = match changed_here {
            true => daemon.read(|store| store.drop_memory_hub_copy(&copy.id)),
            false => {
                eprintln!(
                    "flottille daemon: {} of the global memory is dropped: the machine that \
                     sealed it is no longer a member's that may write it",
                    copy.id
                );
                daemon
                    .write_all(|store| Ok(((), store.forget_global_memory(&copy.id)?)))
                    .map(|_| ())
            }
        };
        if let Err(error) = dropped {
            eprintln!("flottille daemon: {} is not dropped: {error}", copy.id);
        }
    }
}

/// What this machine gives the hub now: each global entry and type the hub lacks, holds older or
/// holds sealed for fewer machines than the members have, sealed for every machine; each removal
/// made here. None from a machine that may only view.
fn to_give(daemon: &Daemon, key: &MachineKey, members: &Members) -> Vec<Give> {
    let own = hex_of(&key.public());
    if !writes(members, &own) {
        return Vec::new();
    }
    let (Ok(globals), Ok(held)) = (
        daemon.read(|store| store.global_memory()),
        daemon.read(|store| store.memory_hub_copies()),
    ) else {
        return Vec::new();
    };
    let machines: Vec<PublicKey> = crate::shared::machines(members);
    let sealed_for: Vec<String> = machines.iter().map(hex_of).collect();
    let ids: Vec<&str> = globals.iter().map(|global| global.id.as_str()).collect();
    let held: HashMap<&str, &HubCopy> = held.iter().map(|copy| (copy.id.as_str(), copy)).collect();
    let mut gives = Vec::new();
    for global in &globals {
        let kept = held.get(global.id.as_str()).copied();
        let (at, same) = version(global, kept, &ids);
        let missing = kept.is_some_and(|kept| {
            sealed_for
                .iter()
                .any(|machine| !kept.sealed_for.contains(machine))
        });
        if same && !missing {
            continue;
        }
        let plain = serde_json::to_vec(&global.plain).unwrap_or_default();
        let sealed = match Remembered::seal(&global.id, at, &plain, &machines, key) {
            Ok(sealed) => sealed,
            Err(error) => {
                eprintln!("flottille daemon: {} is not sealed: {error}", global.id);
                continue;
            }
        };
        if sealed.size() > ENTRY_LIMIT {
            eprintln!(
                "flottille daemon: {} is not given the hub: it holds {} bytes sealed for every \
                 machine, and the hub keeps {ENTRY_LIMIT} at most an entry",
                global.id,
                sealed.size()
            );
            continue;
        }
        let copy = HubCopy {
            id: global.id.clone(),
            at,
            plain: global.plain.clone(),
            sealer: own.clone(),
            sealed_for: sealed_for.clone(),
        };
        gives.push(Give::Remember(Box::new((sealed, copy))));
    }
    // Types last: what is removed is an entry before its type.
    let mut removed: Vec<&&HubCopy> = held
        .values()
        .filter(|copy| !ids.contains(&copy.id.as_str()))
        .collect();
    removed.sort_by_key(|copy| copy.id.starts_with(TYPE_PREFIX));
    for copy in removed {
        gives.push(Give::Forget(Box::new(Forgotten::sign(
            &copy.id,
            now().max(copy.at + 1),
            key,
        ))));
    }
    gives
}

/// Gives the hub what changed here, and keeps what it took.
async fn given(daemon: &Arc<Daemon>, key: &Arc<MachineKey>, asker: &Asker, members: &Members) {
    let (key, list) = (key.clone(), members.clone());
    let Some(gives) = blocking(daemon, move |daemon| to_give(daemon, &key, &list)).await else {
        return;
    };
    for give in gives {
        let (id, ask) = match &give {
            Give::Remember(given) => (
                given.0.id.clone(),
                Ask::Remember {
                    sealed: given.0.clone(),
                },
            ),
            Give::Forget(removed) => (
                removed.id.clone(),
                Ask::Forget {
                    removed: (**removed).clone(),
                },
            ),
        };
        match tokio::time::timeout(ASK_WAIT, asker.ask(ask)).await {
            Ok(Ok(())) => {}
            Ok(Err(ControlError::Refused { reason, .. })) => {
                eprintln!("flottille daemon: the hub did not keep {id}: {reason}");
                continue;
            }
            Ok(Err(error)) => {
                eprintln!("flottille daemon: the hub did not keep {id}: {error}");
                return;
            }
            Err(_) => {
                eprintln!("flottille daemon: the hub did not answer in time for {id}");
                return;
            }
        }
        blocking(daemon, move |daemon| {
            let kept = match &give {
                Give::Remember(given) => daemon.read(|store| store.set_memory_hub_copy(&given.1)),
                Give::Forget(removed) => {
                    daemon.read(|store| store.drop_memory_hub_copy(&removed.id))
                }
            };
            if let Err(error) = kept {
                eprintln!("flottille daemon: what the hub keeps of {id} is not kept: {error}");
            }
        })
        .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn global(plain: Value, updated_at: Option<u64>) -> Global {
        Global {
            id: "G-7Q2MXK4D".into(),
            updated_at,
            plain,
        }
    }

    fn held(plain: Value, at: u64) -> HubCopy {
        HubCopy {
            id: "G-7Q2MXK4D".into(),
            at,
            plain,
            sealer: "aa".into(),
            sealed_for: Vec::new(),
        }
    }

    #[test]
    fn an_entry_the_hub_holds_as_it_is_here_is_of_the_hubs_time() {
        let plain = json!({"title": "Squash at the merge", "links": []});
        let here = global(plain.clone(), Some(50));
        assert_eq!(version(&here, Some(&held(plain, 40)), &[]), (40, true));
    }

    #[test]
    fn a_change_made_here_is_later_than_the_copy_it_changes() {
        let here = global(json!({"title": "Squash at the merge"}), Some(30));
        let kept = held(json!({"title": "Squash by hand"}), 40);
        assert_eq!(version(&here, Some(&kept), &[]), (41, false));
        assert_eq!(version(&here, None, &[]), (30, false));
    }

    #[test]
    fn a_link_to_an_entry_not_here_yet_is_no_change() {
        let here = global(json!({"links": []}), Some(30));
        let kept = held(
            json!({"links": [{"kind": "related", "entry": "G-AAAAAAAA"}]}),
            40,
        );
        assert_eq!(version(&here, Some(&kept), &[]), (40, true));
        assert!(!version(&here, Some(&kept), &["G-AAAAAAAA"]).1);
    }

    #[test]
    fn the_size_weighed_before_a_write_is_the_size_of_its_seal() {
        let folder = tempfile::tempdir().unwrap();
        let machines: Vec<MachineKey> = (0..3)
            .map(|n| MachineKey::load_or_make(&folder.path().join(n.to_string())).unwrap())
            .collect();
        let to: Vec<PublicKey> = machines.iter().map(MachineKey::public).collect();
        let plain = json!({"title": "Squash at the merge", "body": "\u{1D11E} and more"});
        let sealed = Remembered::seal(
            "G-7Q2MXK4D",
            7,
            &serde_json::to_vec(&plain).unwrap(),
            &to,
            &machines[0],
        )
        .unwrap();
        assert_eq!(sealed_size(&plain, 3), sealed.size());
    }

    #[test]
    fn only_the_global_memorys_events_give_the_hub_anything() {
        assert!(changes_global(
            "memory.written",
            &json!({"scope": "global"})
        ));
        assert!(!changes_global(
            "memory.written",
            &json!({"scope": "project"})
        ));
        assert!(changes_global(
            "memory.changed",
            &json!({"scope": "project", "change": "moved"})
        ));
        assert!(!changes_global("agent.created", &json!({})));
    }
}
