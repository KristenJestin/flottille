//! The user's global memory through the hub (`docs/memory.md`, "Machines and the hub"): while a
//! session to a hub that keeps it is open, this machine asks for what the hub kept since its last
//! mark, opens and checks each copy and keeps it, applies each removal, and gives the hub what
//! changed here, each global entry and type signed as its author and sealed for every machine of
//! the members. A project's entry is never read here: the store gives the global ones alone. The
//! same code on every machine.
//!
//! **A page is taken whole and in order**: one that does not start at the mark this machine kept
//! (pushed while its memory was off, or after a page it could not take) is not applied, and the
//! hub is asked again from that mark. A copy whose type has not come yet waits for it; a link to an
//! entry of a later page is made once it comes.
//!
//! **What this machine gives** is found by comparing what it has with what it knows the hub holds
//! (`memory_hub` in the store): an entry it has and the hub lacks or holds older is given; one
//! sealed for fewer machines than the members have now is sealed again for them, as its author
//! signed it; a removal made here (`memory_hub_removed`, of its own time) is given as a tombstone.
//! So a change made with the hub out of reach, or before there was a hub, goes at the next session,
//! and a hub of another epoch is given everything again. A change the hub refused, or that this
//! machine holds back (it fails the clean check now, or would pass the hub's size), is said once
//! (`memory.not_shared`) and not given again until it changes. A viewer's machine gives nothing.
//!
//! **The latest change of an id wins**, by its time, then by its author's signature, on every
//! machine; the text that lost is kept as a revision. An entry stays its author's whoever seals it
//! (`flottille_link::Authored`): one written by a machine that is not a member's runner or
//! controller is **refused**, and what this machine kept of one whose author has since left the
//! members, or may only view, is **dropped**, as a value of all machines is (`crate::shared`). A
//! hub of before is asked nothing (`Asker::takes_memory`).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use flottille_core::store::{Global, HubCopy, TYPE_PREFIX, WAITS_FOR_ITS_TYPE};
use flottille_link::{
    Ask, Asker, Authored, ControlError, ENTRY_LIMIT, Forgotten, MachineKey, Members, PublicKey,
    REMOVAL_KEPT_FOR, Remembered, Role,
};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::daemon::Daemon;
use crate::link::hex_of;

/// How long the hub may take to answer an ask.
const ASK_WAIT: Duration = Duration::from_secs(10);
/// The first wait before a give that failed is tried again, and the longest.
const RETRY_FIRST: Duration = Duration::from_secs(2);
const RETRY_LONGEST: Duration = Duration::from_secs(300);
/// The most copies that wait for their type, and the longest one waits (a day), in ms.
const MOST_WAITING: usize = 200;
const WAITING_LONGEST: u64 = 24 * 60 * 60 * 1000;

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
    // Asked (again) from the mark kept while the memory is on and the list known; given to once
    // a page was taken, so that a change of another machine is weighed before this one's.
    let mut asked = false;
    let mut taken = false;
    // Asked from the start once a machine may write again (paired again, or no longer a viewer):
    // the hub's copies it wrote, dropped meanwhile, come back.
    let mut from_start = false;
    let mut writers = members.as_ref().map(writers_of).unwrap_or_default();
    // A give that failed is tried again, later each time.
    let mut retry: Option<(tokio::time::Instant, Duration)> = None;
    loop {
        if !asked && members.is_some() && crate::memory::is_on(&daemon.paths) {
            let mark = blocking(&daemon, |daemon| {
                daemon.read(|store| store.memory_hub_mark()).ok().flatten()
            })
            .await
            .flatten();
            let (epoch, mut since) = mark.unwrap_or_default();
            if from_start {
                since = 0;
            }
            match tokio::time::timeout(ASK_WAIT, asker.ask(Ask::Memory { since, epoch })).await {
                Ok(Ok(())) => {
                    asked = true;
                    from_start = false;
                }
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
                    let now_writing = writers_of(&list);
                    if again_a_writer(&writers, &now_writing) {
                        from_start = true;
                        asked = false;
                    }
                    writers = now_writing;
                    members = Some(list.clone());
                    let (daemon, key) = (daemon.clone(), key.clone());
                    blocking(&daemon, move |daemon| left(daemon, &key, &list)).await;
                    give = taken;
                }
                Some(Told::Page { epoch, since, until, entries, removed }) => {
                    // Not taken now: asked again from the mark kept, once it can be.
                    let (Some(list), true) = (members.clone(), crate::memory::is_on(&daemon.paths))
                    else {
                        asked = false;
                        continue;
                    };
                    let key = key.clone();
                    let page = Page { epoch, since, until, entries, removed };
                    let applied = blocking(&daemon, move |daemon| take(daemon, &key, &list, page))
                        .await
                        .unwrap_or(false);
                    if !applied {
                        asked = false;
                        continue;
                    }
                    taken = true;
                    give = true;
                }
            },
            event = events.recv() => match event {
                Ok(event) if !changes_global(&event.name, &event.data) => continue,
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => give = taken,
                Err(_) => return,
            },
            // The memory turned on again, or the hub did not answer: asked then.
            _ = tokio::time::sleep(ASK_WAIT), if !asked => {}
            // A give that failed, tried again.
            _ = tokio::time::sleep_until(retry.map_or_else(tokio::time::Instant::now, |(at, _)| at)),
                if retry.is_some() => give = taken,
        }
        // What came meanwhile is given in the same round.
        while let Ok(event) = events.try_recv() {
            give |= taken && changes_global(&event.name, &event.data);
        }
        if give
            && crate::memory::is_on(&daemon.paths)
            && let Some(list) = &members
        {
            retry = match given(&daemon, &key, &asker, list).await {
                true => None,
                false => {
                    let wait = retry.map_or(RETRY_FIRST, |(_, wait)| (wait * 2).min(RETRY_LONGEST));
                    Some((tokio::time::Instant::now() + wait, wait))
                }
            };
        }
    }
}

/// The machines of the members that may write the user's memory.
fn writers_of(members: &Members) -> Vec<String> {
    members
        .members()
        .iter()
        .filter(|member| member.role != Role::Viewer)
        .filter_map(|member| member.machine.as_ref().map(hex_of))
        .collect()
}

/// Whether a machine may write that could not before (paired again, or no longer a viewer).
fn again_a_writer(before: &[String], now: &[String]) -> bool {
    now.iter().any(|machine| !before.contains(machine))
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

/// What a copy of `authored` holds once sealed for `machines` machines (`Remembered::size`): its
/// id, what it holds encrypted with its tag, and each machine's key with its box.
fn sealed_size(authored: &Authored, machines: usize) -> usize {
    const TAG: usize = 16;
    const BOX: usize = 32 + 48;
    let plain = serde_json::to_vec(authored).map_or(usize::MAX / 2, |plain| plain.len());
    authored.id.len() + plain + TAG + machines * BOX
}

/// Why the hub would refuse a global entry of `plain` (`flottille_core::store::global_plain`),
/// written here and sealed for every machine of the members: said to the memory writer and to the
/// user before the entry is written. Nothing to weigh without a hub.
pub(crate) fn too_large(daemon: &Daemon, plain: &Value) -> Option<String> {
    let remote = crate::link::remote_of(daemon).ok()?;
    let (_, members) = remote.control.get()?.checked().ok()?;
    let machines = crate::shared::machines(&members);
    // A key and a signature are as long whoever's they are: the size is the copy's.
    let authored = Authored {
        id: "G-7Q2MXK4D".to_owned(),
        at: now(),
        author: *machines.first()?,
        text: plain.to_string(),
        sig: flottille_link::Signature([0; 64]),
    };
    let size = sealed_size(&authored, machines.len());
    (size > ENTRY_LIMIT).then(|| too_large_why(machines.len(), size))
}

/// A global entry the user is about to write, as it would travel
/// (`flottille_core::store::global_plain`): what the hub's size is weighed against.
pub(crate) fn draft_plain(
    kind: &str,
    at: u64,
    title: &str,
    body: &str,
    fields: &Value,
    links: Vec<Value>,
) -> Value {
    json!({
        "type": kind,
        "at": at,
        "written_at": now(),
        "by": "user",
        "noted_by": [],
        "title": title,
        "body": body,
        "fields": fields,
        "state": "current",
        "corrected": false,
        "outside": [],
        "pinned": false,
        "links": links,
    })
}

fn too_large_why(machines: usize, size: usize) -> String {
    format!(
        "refused: sealed for your {machines} machines this global entry holds {size} bytes, and \
         the hub keeps {ENTRY_LIMIT} at most an entry: shorten it"
    )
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

/// When this machine's `global` changed, as it is given, and whether the hub's copy `held` is
/// the same: that copy's time when it is, else the change's own, later than that copy.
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

/// Whether another machine's change `theirs` wins over this machine's `ours`, of the time `at`:
/// the later, then, of the same time, the larger signature of its author, so that every machine
/// keeps the same.
fn wins(theirs: &Authored, at: u64, ours: &Authored) -> bool {
    theirs.at > at || (theirs.at == at && theirs.sig.0 > ours.sig.0)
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

/// What this machine keeps beside its entries, read once for a decision.
struct Here {
    globals: Vec<Global>,
    held: Vec<HubCopy>,
    /// The removals made here: id, when, whether the hub took it.
    removals: Vec<(String, u64, bool)>,
}

impl Here {
    fn read(daemon: &Daemon) -> Option<Here> {
        daemon
            .read(|store| {
                Ok(Here {
                    globals: store.global_memory()?,
                    held: store.memory_hub_copies()?,
                    removals: store.memory_hub_removals()?,
                })
            })
            .map_err(|error| eprintln!("flottille daemon: the global memory is not read: {error}"))
            .ok()
    }

    fn ids(&self) -> Vec<&str> {
        self.globals
            .iter()
            .map(|global| global.id.as_str())
            .collect()
    }

    fn global(&self, id: &str) -> Option<&Global> {
        self.globals.iter().find(|global| global.id == id)
    }

    fn held(&self, id: &str) -> Option<&HubCopy> {
        self.held.iter().find(|held| held.id == id)
    }

    fn removal(&self, id: &str) -> Option<u64> {
        self.removals
            .iter()
            .find(|(removed, _, _)| removed == id)
            .map(|(_, at, _)| *at)
    }
}

struct Page {
    epoch: String,
    since: u64,
    until: u64,
    entries: Vec<Remembered>,
    removed: Vec<Forgotten>,
}

/// A page of the hub's memory taken, when it starts where the last one taken ended (or from the
/// start): each copy checked, opened and kept when it wins over this machine's, the copies waiting
/// for their type tried again, the links made, each removal applied, and the mark kept. Whether
/// it was taken.
fn take(daemon: &Daemon, key: &MachineKey, members: &Members, mut page: Page) -> bool {
    let Ok(kept) = daemon.read(|store| store.memory_hub_mark()) else {
        return false;
    };
    let follows = kept
        .as_ref()
        .is_some_and(|(epoch, mark)| *epoch == page.epoch && *mark == page.since);
    if page.since != 0 && !follows {
        return false;
    }
    // Another hub, or this one reset: it holds nothing of what it was given.
    if kept.as_ref().is_none_or(|(epoch, _)| *epoch != page.epoch)
        && let Err(error) = daemon.read(|store| store.memory_hub_new_epoch())
    {
        eprintln!("flottille daemon: the global memory is not given again: {error}");
        return false;
    }
    // The types first: an entry is of one.
    page.entries
        .sort_by_key(|copy| !copy.id.starts_with(TYPE_PREFIX));
    for copy in &page.entries {
        match Authored::of(copy, key, members) {
            // Sealed before this machine was paired: another seals it again for it.
            None => {}
            Some(Err(why)) => eprintln!(
                "flottille daemon: {} of the global memory is refused: {why}",
                copy.id
            ),
            Some(Ok(authored)) => {
                let sealed_for = copy.recipients().map(hex_of).collect();
                consider(daemon, key, &authored, sealed_for);
            }
        }
    }
    retry_waiting(daemon, key, members);
    if let Err(error) = daemon.write(|store| Ok((store.relink_global_memory()?, None))) {
        eprintln!("flottille daemon: the global memory's links are not made: {error}");
    }
    for removal in &page.removed {
        if let Err(why) = removal.check(members) {
            eprintln!(
                "flottille daemon: the removal of {} from the global memory is refused: {why}",
                removal.id
            );
            continue;
        }
        let Some(here) = Here::read(daemon) else {
            return false;
        };
        let ids = here.ids();
        let later_here = here
            .global(&removal.id)
            .is_some_and(|global| version(global, here.held(&removal.id), &ids).0 > removal.at);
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
    if let Err(error) = daemon.read(|store| store.set_memory_hub_mark(&page.epoch, page.until)) {
        eprintln!("flottille daemon: the hub's mark of the global memory is not kept: {error}");
        return false;
    }
    true
}

/// Another machine's change, opened and checked: kept when it wins over this machine's (the
/// later, then the larger signature of its author), else noted as what the hub holds, so that this
/// machine's change is given later than it. One whose type is not here yet waits for it.
fn consider(daemon: &Daemon, key: &MachineKey, authored: &Authored, sealed_for: Vec<String>) {
    let Ok(plain) = serde_json::from_str::<Value>(&authored.text) else {
        eprintln!(
            "flottille daemon: {} of the global memory is not one this version reads",
            authored.id
        );
        return;
    };
    let Some(here) = Here::read(daemon) else {
        return;
    };
    let ids = here.ids();
    let held = here.held(&authored.id);
    let copy = HubCopy {
        id: authored.id.clone(),
        at: authored.at,
        plain,
        authored: serde_json::to_string(authored).unwrap_or_default(),
        author: hex_of(&authored.author),
        sealed_for,
        at_hub: true,
    };
    let take = match here.global(&authored.id) {
        // Removed here: the later of the removal and the change wins.
        None => here
            .removal(&authored.id)
            .is_none_or(|removed| authored.at > removed),
        Some(global) => {
            let (at, same) = version(global, held, &ids);
            let theirs_wins = |ours: &Authored| wins(authored, at, ours);
            match (same, held) {
                (true, Some(held))
                    if authored.at == at && as_here(&copy.plain, &ids) == global.plain =>
                {
                    // The same change: what the hub holds of it is said (sealed for more
                    // machines, say), as its author signed it.
                    let copy = HubCopy {
                        authored: held.authored.clone(),
                        author: held.author.clone(),
                        ..copy.clone()
                    };
                    let _ = daemon.read(|store| store.set_memory_hub_copy(&copy));
                    false
                }
                (true, Some(held)) => match serde_json::from_str::<Authored>(&held.authored) {
                    Ok(ours) if !theirs_wins(&ours) => {
                        let kept = match authored.at == at {
                            // Of the same time, this one wins: it is given later than theirs, so
                            // that the hub keeps it too.
                            true => copy.clone(),
                            // The hub holds an older one: this one is given again.
                            false => HubCopy {
                                at_hub: false,
                                ..held.clone()
                            },
                        };
                        let _ = daemon.read(|store| store.set_memory_hub_copy(&kept));
                        false
                    }
                    _ => authored.at >= at,
                },
                _ => {
                    let ours = Authored::sign(&authored.id, at, global.plain.to_string(), key);
                    if theirs_wins(&ours) {
                        true
                    } else {
                        // The hub holds theirs: this machine's change is given later than it.
                        let _ = daemon.read(|store| store.set_memory_hub_copy(&copy));
                        false
                    }
                }
            }
        }
    };
    if !take {
        return;
    }
    match daemon.write_all(|store| Ok(((), store.take_global_memory(&copy)?))) {
        Ok(()) => {}
        Err(flottille_core::Error::Refused(why)) if why.contains(WAITS_FOR_ITS_TYPE) => {
            let waiting = daemon
                .read(|store| store.memory_hub_waiting())
                .unwrap_or_default();
            if waiting.len() >= MOST_WAITING && waiting.iter().all(|(id, ..)| *id != copy.id) {
                eprintln!(
                    "flottille daemon: {} of the global memory is not kept: {MOST_WAITING} copies \
                     wait for their type already ({why})",
                    copy.id
                );
                return;
            }
            if let Err(error) = daemon.read(|store| {
                store.set_memory_hub_waiting(&copy.id, &copy.authored, &copy.sealed_for, now())
            }) {
                eprintln!(
                    "flottille daemon: {} cannot wait for its type: {error}",
                    copy.id
                );
            }
        }
        Err(error) => eprintln!(
            "flottille daemon: {} of the global memory is not kept: {error}",
            copy.id
        ),
    }
}

/// The copies that waited for their type, tried again: those whose author is no longer a member's
/// that may write are dropped.
fn retry_waiting(daemon: &Daemon, key: &MachineKey, members: &Members) {
    let Ok(waiting) = daemon.read(|store| store.memory_hub_waiting()) else {
        return;
    };
    for (id, authored, sealed_for, since) in waiting {
        if now().saturating_sub(since) > WAITING_LONGEST {
            eprintln!(
                "flottille daemon: {id} of the global memory is dropped: its type did not come \
                 in a day, or is of the project scope here"
            );
            let _ = daemon.read(|store| store.drop_memory_hub_waiting(&id));
            continue;
        }
        let checked = serde_json::from_str::<Authored>(&authored)
            .map_err(|error| error.to_string())
            .and_then(|authored| authored.check(members).map(|()| authored));
        match checked {
            Ok(authored) => consider(daemon, key, &authored, sealed_for),
            Err(why) => {
                eprintln!("flottille daemon: {id} of the global memory is refused: {why}");
                let _ = daemon.read(|store| store.drop_memory_hub_waiting(&id));
            }
        }
    }
}

/// What this machine kept of entries whose author left the members, or may only view now,
/// dropped: its signature no longer proves it the user's. A change made here since stays, and is
/// given as this machine's.
fn left(daemon: &Daemon, key: &MachineKey, members: &Members) {
    let Some(here) = Here::read(daemon) else {
        return;
    };
    let ids = here.ids();
    for copy in here
        .held
        .iter()
        .filter(|copy| !writes(members, &copy.author))
    {
        let changed_here = here
            .global(&copy.id)
            .is_some_and(|global| !version(global, Some(copy), &ids).1);
        if changed_here {
            continue;
        }
        eprintln!(
            "flottille daemon: {} of the global memory is dropped: the machine that wrote it is no \
             longer a member's that may write it",
            copy.id
        );
        if let Err(error) =
            daemon.write_all(|store| Ok(((), store.forget_global_memory(&copy.id)?)))
        {
            eprintln!("flottille daemon: {} is not dropped: {error}", copy.id);
        }
    }
    retry_waiting(daemon, key, members);
}

/// Why a global entry or type `global` of this machine is held back now: it names what is proper
/// to a project this machine knows (a private word added since, say).
fn unclean(daemon: &Daemon, global: &Global) -> Option<String> {
    let plain = &global.plain;
    let mut owned = Vec::new();
    if let Some(name) = global.id.strip_prefix(TYPE_PREFIX) {
        owned.push(name.replace('_', " "));
        owned.extend(
            plain["fields"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|field| field["name"].as_str())
                .map(|field| field.replace('_', " ")),
        );
        owned.push(plain["when"].as_str().unwrap_or_default().to_owned());
    } else {
        owned.push(plain["title"].as_str().unwrap_or_default().to_owned());
        owned.push(plain["body"].as_str().unwrap_or_default().to_owned());
        owned.extend(
            plain["fields"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(_, value)| value.as_str())
                .map(str::to_owned),
        );
    }
    let texts: Vec<&str> = owned.iter().map(String::as_str).collect();
    crate::memory_clean::refused(daemon, &texts)
}

/// Whether the hub has each global entry of this machine, by its id (`memory.list`'s `hub`):
/// `held` when it holds this machine's version, `not_shared` with why when that version was held
/// back here or refused by the hub, `waiting` while it waits here to be given. `None` without a
/// hub. Found as what is given is (`to_give`).
pub(crate) fn hub_states(daemon: &Daemon) -> Option<HashMap<String, Value>> {
    let remote = crate::link::remote_of(daemon).ok()?;
    remote.control.get()?.checked().ok()?;
    let here = Here::read(daemon)?;
    let refused: HashMap<String, (u64, String)> = daemon
        .read(|store| store.memory_hub_refused_why())
        .ok()?
        .into_iter()
        .map(|(id, at, why)| (id, (at, why)))
        .collect();
    let ids = here.ids();
    let mut states = HashMap::new();
    for global in here
        .globals
        .iter()
        .filter(|g| !g.id.starts_with(TYPE_PREFIX))
    {
        let held = here.held(&global.id);
        let (at, same) = version(global, held, &ids);
        let state = match refused.get(&global.id) {
            _ if same && held.is_some_and(|held| held.at_hub) => json!({"state": "held"}),
            Some((refused_at, why)) if *refused_at == at => {
                json!({"state": "not_shared", "why": why})
            }
            _ => json!({"state": "waiting"}),
        };
        states.insert(global.id.clone(), state);
    }
    Some(states)
}

/// The change `at` of `id` not given the hub, said once: kept so that it is not given again
/// until it changes, in the log, and as `memory.not_shared`.
fn not_shared(daemon: &Daemon, id: &str, at: u64, why: &str) {
    eprintln!("flottille daemon: {id} of the global memory is {why}");
    if let Err(error) = daemon.read(|store| store.set_memory_hub_refused(id, at, why)) {
        eprintln!("flottille daemon: {error}");
    }
    let _ = daemon.emit("memory.not_shared", json!({"id": id, "why": why}));
}

/// What this machine gives the hub now: each global type and entry the hub lacks, holds older, or
/// holds sealed for fewer machines than the members have, signed as its author signed it, sealed
/// for every machine; each removal made here of what the hub held, of its own time. None from a
/// machine that may only view.
fn to_give(daemon: &Daemon, key: &MachineKey, members: &Members) -> Vec<Give> {
    let own = hex_of(&key.public());
    if !writes(members, &own) {
        return Vec::new();
    }
    let (Some(here), Ok(refused)) = (
        Here::read(daemon),
        daemon.read(|store| store.memory_hub_refused()),
    ) else {
        return Vec::new();
    };
    let refused: HashMap<String, u64> = refused.into_iter().collect();
    let machines: Vec<PublicKey> = crate::shared::machines(members);
    let sealed_for: Vec<String> = machines.iter().map(hex_of).collect();
    let ids = here.ids();
    let mut gives = Vec::new();
    for global in &here.globals {
        let held = here.held(&global.id);
        let (at, same) = version(global, held, &ids);
        if refused.get(&global.id) == Some(&at) {
            continue;
        }
        let missing = held.is_some_and(|held| {
            sealed_for
                .iter()
                .any(|machine| !held.sealed_for.contains(machine))
        });
        if same && held.is_some_and(|held| held.at_hub) && !missing {
            continue;
        }
        if let Some(why) = unclean(daemon, global) {
            not_shared(daemon, &global.id, at, &format!("held back: {why}"));
            continue;
        }
        // The same as the hub's: as its author signed it.
        let authored = match held
            .filter(|_| same)
            .and_then(|held| serde_json::from_str::<Authored>(&held.authored).ok())
        {
            Some(authored) => authored,
            None => Authored::sign(&global.id, at, global.plain.to_string(), key),
        };
        let size = sealed_size(&authored, machines.len());
        if size > ENTRY_LIMIT {
            not_shared(
                daemon,
                &global.id,
                at,
                &format!("held back: {}", too_large_why(machines.len(), size)),
            );
            continue;
        }
        let sealed = match authored.seal(&machines, key) {
            Ok(sealed) => sealed,
            Err(error) => {
                eprintln!("flottille daemon: {} is not sealed: {error}", global.id);
                continue;
            }
        };
        let copy = HubCopy {
            id: global.id.clone(),
            at,
            plain: global.plain.clone(),
            authored: serde_json::to_string(&authored).unwrap_or_default(),
            author: hex_of(&authored.author),
            sealed_for: sealed_for.clone(),
            at_hub: true,
        };
        gives.push(Give::Remember(Box::new((sealed, copy))));
    }
    // A removal is kept as long as the hub keeps a tombstone.
    let year_ago = now().saturating_sub(REMOVAL_KEPT_FOR * 1000);
    if let Err(error) = daemon.read(|store| store.expire_memory_hub_removals(year_ago)) {
        eprintln!("flottille daemon: {error}");
    }
    // An entry's removal before its type's.
    let mut removals: Vec<_> = here
        .removals
        .iter()
        .filter(|(_, at, given)| !given && *at >= year_ago)
        .collect();
    removals.sort_by_key(|(id, ..)| id.starts_with(TYPE_PREFIX));
    for (id, at, _) in removals {
        if refused.get(id) == Some(at) {
            continue;
        }
        gives.push(Give::Forget(Box::new(Forgotten::sign(id, *at, key))));
    }
    gives
}

/// Gives the hub what changed here, and keeps what it took. Whether each give was answered (a
/// refusal is an answer): one that was not is tried again.
async fn given(
    daemon: &Arc<Daemon>,
    key: &Arc<MachineKey>,
    asker: &Asker,
    members: &Members,
) -> bool {
    let (key, list) = (key.clone(), members.clone());
    let Some(gives) = blocking(daemon, move |daemon| to_give(daemon, &key, &list)).await else {
        return false;
    };
    for give in gives {
        let (id, at, ask) = match &give {
            Give::Remember(given) => (
                given.0.id.clone(),
                given.0.at,
                Ask::Remember {
                    sealed: given.0.clone(),
                },
            ),
            Give::Forget(removed) => (
                removed.id.clone(),
                removed.at,
                Ask::Forget {
                    removed: (**removed).clone(),
                },
            ),
        };
        let refused = match tokio::time::timeout(ASK_WAIT, asker.ask(ask)).await {
            Ok(Ok(())) => None,
            Ok(Err(ControlError::Refused { reason, .. })) => Some(reason),
            Ok(Err(error)) => {
                eprintln!("flottille daemon: the hub did not keep {id}, tried again: {error}");
                return false;
            }
            Err(_) => {
                eprintln!("flottille daemon: the hub did not answer in time for {id}, tried again");
                return false;
            }
        };
        blocking(daemon, move |daemon| {
            if let Some(why) = refused {
                not_shared(daemon, &id, at, &format!("refused by the hub: {why}"));
                return;
            }
            let kept = match &give {
                Give::Remember(given) => daemon.read(|store| store.set_memory_hub_copy(&given.1)),
                Give::Forget(removed) => {
                    daemon.read(|store| store.memory_hub_removal_given(&removed.id))
                }
            };
            match kept {
                Err(error) => {
                    eprintln!("flottille daemon: what the hub keeps of {id} is not kept: {error}");
                }
                // The window says on its row that the hub has it.
                Ok(()) if matches!(give, Give::Remember(_)) => {
                    let _ = daemon.emit("memory.shared", json!({"id": id}));
                }
                Ok(()) => {}
            }
        })
        .await;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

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
            authored: "{}".into(),
            author: "aa".into(),
            sealed_for: Vec::new(),
            at_hub: true,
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
        let text = json!({"title": "Squash at the \"merge\"", "body": "\u{1D11E} and more"});
        let authored = Authored::sign("G-7Q2MXK4D", 7, text.to_string(), &machines[1]);
        let sealed = authored.seal(&to, &machines[0]).unwrap();
        assert_eq!(sealed_size(&authored, 3), sealed.size());
    }

    #[test]
    fn of_two_changes_of_the_same_time_every_machine_keeps_the_same() {
        let folder = tempfile::tempdir().unwrap();
        let (pc, server) = (
            MachineKey::load_or_make(&folder.path().join("pc")).unwrap(),
            MachineKey::load_or_make(&folder.path().join("server")).unwrap(),
        );
        let on_pc = Authored::sign("G-7Q2MXK4D", 7, "{\"title\":\"a\"}".into(), &pc);
        let on_server = Authored::sign("G-7Q2MXK4D", 7, "{\"title\":\"b\"}".into(), &server);

        // Each machine weighs the other's against its own: exactly one wins, the same on both.
        assert_ne!(wins(&on_server, 7, &on_pc), wins(&on_pc, 7, &on_server));
        // A later change wins whatever its signature.
        let later = Authored::sign("G-7Q2MXK4D", 8, "{}".into(), &pc);
        assert!(wins(&later, 7, &on_server));
        assert!(!wins(&on_server, 8, &later));
    }

    #[test]
    fn a_machine_that_may_write_again_is_asked_from_the_start() {
        let before = vec!["aa".to_owned(), "bb".to_owned()];
        assert!(!again_a_writer(&before, &["aa".to_owned()]));
        assert!(!again_a_writer(&before, &before));
        assert!(again_a_writer(&["aa".to_owned()], &before));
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
