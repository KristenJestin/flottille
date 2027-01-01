//! The notification centre (`docs/protocol.md`, `notifications.list`, `notifications.read`):
//! what the daemon tells the user, one list every client reads and marks (#1001).
//!
//! The centre is made of the stored events, never of what a client says: a keeper follows the
//! events, writes one row for each thing that is told or that waits for the user, and resolves it
//! once it is answered, wherever it was answered. It reads from the last event it made rows of
//! (`notification_cursor`), so that a burst of events, or a daemon that was off, loses none, and
//! a row is written once for what it is about (`source`), so that reading an event twice changes
//! nothing. Every change says `notifications.changed`.

use std::sync::Arc;

use flottille_core::agent::Agent;
use flottille_core::approval;
use flottille_core::notification::{self, New, Which};
use flottille_core::store::now_ms;
use flottille_protocol::Event;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::{broadcast, watch};

use crate::daemon::Daemon;
use crate::projects::Failure;

/// The rows given at once when the client names no limit.
const LAST: usize = 100;

/// A session of the user's ended its turn with nothing of it left going (`turn_ended`).
const DONE: &str = "agent.done";

/// The most of its last message kept with [`DONE`]: a notification says the start of it.
const DONE_TEXT: usize = 2_000;

/// The events the centre makes rows of, or resolves them with: a request held for the user and
/// its answer, a question and what answers it, a report, a session that is done, a failure, a pause, a vault entry asked
/// for, what the daemon says of a run's agent folders and of a message dropped, an outside
/// service's incident and its end.
const EVENTS: &[&str] = &[
    "approval.requested",
    "approval.forwarded",
    "approval.decided",
    "approval.cancelled",
    "agent.asked",
    "agent.answered",
    "delivery.withdrawn",
    "agent.replaced",
    "agent.resumed",
    "agent.ended",
    "agent.failed",
    "agent.reported",
    DONE,
    crate::bot_tell::TOLD,
    "vault.asked",
    "vault.ask_joined",
    "vault.ask_answered",
    crate::follows::LOST,
    crate::follows::BACK,
    "session.following_paused",
    "session.following_resumed",
    "run.agent_folders_unchecked",
    "run.agent_folders_put_back",
    "remote.delivery_dropped",
    crate::across::MODE_WAITING,
    crate::across::MODE_SETTLED,
    "routine.ran",
    "incident.opened",
    "incident.resolved",
    "forge.limited",
    "forge.limit_over",
    "provider.limited",
    "provider.limit_over",
    "workspace.removal_failed",
    "project.folder_kept",
];

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    after: Option<u64>,
    limit: Option<usize>,
    #[serde(default)]
    unread: bool,
    /// Without `after`: of the last `limit`, those before this one.
    cursor: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    ids: Option<Vec<u64>>,
    session: Option<String>,
    all: Option<bool>,
}

pub fn call(
    daemon: &std::sync::Arc<Daemon>,
    method: &str,
    params: Value,
) -> Result<Value, Failure> {
    match method {
        "notifications.list" => list(
            daemon,
            match params {
                Value::Null => List::default(),
                params => serde_json::from_value(params)?,
            },
        ),
        "notifications.read" => read(daemon, serde_json::from_value(params)?),
        "notifications.status" => Ok(status(daemon)),
        "notifications.settings" | "notifications.set_settings" => {
            crate::notification_settings::call(daemon, method, params)
        }
        method => Err(Failure::new(
            "unknown-method",
            format!("unknown method `{method}`"),
        )),
    }
}

/// Whether the desktop shows Flottille's notifications, and what the daemon knows of the window
/// (#1002) and of those of the user's other machines (#2128), and the machine the user is at, by
/// its name, where what rings rings (#2332).
fn status(daemon: &Daemon) -> Value {
    let mut status = daemon.rings.desktop();
    let desktop = status.take();
    let window = daemon.presence.current().map(|presence| {
        json!({"focused": presence.focused, "session": presence.session,
                "active": daemon.presence.active()})
    });
    let elsewhere: Vec<Value> = crate::presence::in_front_elsewhere(daemon)
        .into_iter()
        .map(|(machine, session)| json!({"machine": machine, "session": session}))
        .collect();
    use crate::presence::At;
    let remote = || daemon.link().and_then(Result::ok);
    let at = match crate::presence::at(daemon) {
        At::Here => remote().and_then(|remote| Some(remote.listed().ok()?.1)),
        At::There(key) => remote().and_then(|remote| remote.name_of(&key)),
        At::Unknown => None,
    };
    json!({"desktop": desktop, "window": window, "elsewhere": elsewhere, "at": at})
}

fn list(daemon: &Daemon, asked: List) -> Result<Value, Failure> {
    let (mut rows, (needs_you, new)) = daemon.read(|store| {
        Ok((
            store.notifications(asked.after, asked.limit.unwrap_or(LAST), asked.unread)?,
            store.unread_notifications()?,
        ))
    })?;
    if let Some(cursor) = &asked.cursor {
        let before: u64 = cursor.parse().map_err(|_| crate::fits::no_page(cursor))?;
        rows.retain(|row| row.id < before);
    }
    // The bots' names, masked once for all their messages.
    let bots: std::collections::HashMap<String, String> =
        match rows.iter().any(|row| row.kind == "told") {
            true => (daemon.read(|store| store.bots())?.into_iter())
                .map(|bot| (bot.id, crate::rings::masked(&bot.name)))
                .collect(),
            false => Default::default(),
        };
    let mut rows: Vec<Value> = rows
        .iter()
        .map(|row| {
            let mut said = json!(row);
            if row.resolved {
                return said;
            }
            // What an Allow given from the row is to, while its request waits.
            if let Some(number) = row.request
                && let Ok(Some(request)) = daemon.read(|store| store.request(number))
            {
                said["words"] = request.words().into();
                // In the words of its card: a client says the row so.
                if let Some((title, does)) = crate::rings::asked_in_words(daemon, number) {
                    said["deed"] = json!({"title": title, "does": does});
                }
            }
            // The hour in its title is this machine's: a client says it in its user's zone.
            if row.kind == "usage_limit" {
                said["resets_at"] = crate::quota::reset_told(daemon, row.id).into();
            }
            let bot = row.session.as_ref().and_then(|id| bots.get(id));
            let (offers, whole) = crate::rings::offered(daemon, row, bot.map(String::as_str));
            said["offers"] = json!(offers);
            if let Some(whole) = whole {
                said["whole"] = whole.text.into();
            }
            said
        })
        .collect();
    // As many as fit in one answer (`fits`): the first after `after`, else the newest.
    let keep = match asked.after {
        Some(_) => crate::fits::Keep::First,
        None => crate::fits::Keep::Last,
    };
    let more = crate::fits::fit(&mut rows, 0, keep);
    let next = rows
        .first()
        .filter(|_| more && asked.after.is_none())
        .map(|row| row["id"].to_string());
    let mut answer = json!({"notifications": rows,
        "unread": {"needs_you": needs_you, "new": new}, "more": more});
    if let Some(next) = next {
        answer["cursor"] = next.into();
    }
    Ok(answer)
}

fn read(daemon: &Daemon, asked: Read) -> Result<Value, Failure> {
    let which = match (&asked.ids, &asked.session, asked.all) {
        (Some(ids), None, None) => Which::Ids(ids),
        (None, Some(session), None) => Which::Session(session),
        (None, None, Some(true)) => Which::All,
        _ => {
            return Err(Failure::new(
                "invalid-params",
                "name what to mark read, one way: `ids`, `session`, or `all: true`",
            ));
        }
    };
    let changed = daemon.read(|store| store.read_notifications(which, now_ms()))?;
    changed_event(daemon, &changed, false, "read");
    // What the phones were told of it is dismissed.
    crate::phone::check(daemon);
    Ok(json!({"read": changed}))
}

/// The page of `session` came in front of the user: its notifications are read.
pub fn seen(daemon: &Daemon, session: &str) {
    match daemon.read(|store| store.read_notifications(Which::Session(session), now_ms())) {
        Ok(changed) if !changed.is_empty() => {
            changed_event(daemon, &changed, false, "read");
            crate::phone::check(daemon);
        }
        Ok(_) => {}
        Err(error) => eprintln!(
            "flottille daemon: the notifications of {session} were not marked read: {error}"
        ),
    }
}

/// Tells the clients which notifications were added, resolved or read.
fn changed_event(daemon: &Daemon, ids: &[u64], pruned: bool, how: &str) {
    if !ids.is_empty() || pruned {
        let _ = daemon.emit(
            "notifications.changed",
            json!({"ids": ids, "pruned": pruned, "how": how}),
        );
    }
}

/// Follows the events until the daemon stops.
pub async fn run(daemon: Arc<Daemon>, mut stopping: watch::Receiver<bool>) {
    let Some(mut live) = daemon.live() else {
        return;
    };
    // The ringing follows the rows from the last the first keep leaves, and hears the events from
    // now: what waited before the daemon started is not rung again.
    let ringing = daemon.live();
    let kept = daemon.clone();
    let _ = crate::timings::spawn_blocking(move || keep(&kept)).await;
    if let Some(ringing) = ringing {
        let last = daemon
            .read(|store| store.last_notification())
            .unwrap_or_default();
        tokio::spawn(crate::rings::run(
            daemon.clone(),
            ringing,
            last,
            stopping.clone(),
        ));
    }
    loop {
        // What is awaited is not held across the `spawn_blocking` below: the guard of the watch
        // is not `Send`.
        let wakes = tokio::select! {
            received = live.recv() => match received {
                Ok(event) => relevant(&event),
                // Events were missed: the store has them.
                Err(broadcast::error::RecvError::Lagged(_)) => true,
                Err(broadcast::error::RecvError::Closed) => return,
            },
            _ = async { let _ = stopping.wait_for(|stopping| *stopping).await; } => return,
        };
        if wakes {
            let kept = daemon.clone();
            let _ = crate::timings::spawn_blocking(move || keep(&kept)).await;
        }
    }
}

/// Whether an event is one the centre makes rows of, or resolves them with. Every message piece
/// of every session goes by: only what matters wakes the keeper.
fn relevant(event: &Event) -> bool {
    EVENTS.contains(&event.name.as_str())
        || notification::forged(event).is_some()
        || crate::extensions::needs_you()
            .iter()
            .any(|(name, _, _)| *name == event.name)
}

/// Makes rows of the events since the last it saw, resolves what they answer, and forgets the
/// old. Called when an event that matters comes, and by the sweep: one at a time.
pub fn keep(daemon: &Arc<Daemon>) {
    let _keeping = daemon
        .notifying
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let Ok((cursor, upto, seeded)) = daemon.read(|store| {
        Ok((
            store.notification_cursor()?,
            store.last_seq()?,
            store.notifications_seeded()?,
        ))
    }) else {
        return;
    };
    // The migration set it: the centre starts with the events that come after it, what was told
    // before it existed is in the inbox and the window's rail, not in rows.
    let cursor = cursor.unwrap_or(upto);
    let mut names: Vec<&str> = EVENTS.to_vec();
    names.extend(["agent.tool_served"]);
    let extensions = crate::extensions::needs_you();
    names.extend(extensions.iter().map(|(event, _, _)| *event));
    let mut changed = Vec::new();
    // What waited for the user at the upgrade still does: its rows are made once.
    if !seeded {
        match seed(daemon, cursor, &extensions) {
            Ok(seeded) => changed.extend(seeded),
            Err(_) => return,
        }
        if daemon
            .read(|store| store.set_notifications_seeded())
            .is_err()
        {
            return;
        }
    }
    let Ok(events) = daemon.read(|store| store.events_named(&names, cursor)) else {
        return;
    };
    at(Point::Read);
    // A row the store failed to write stops the keeper at its event: the next keep tries again.
    let mut done = upto;
    for event in events.iter().filter(|event| event.seq <= upto) {
        match note(daemon, event, &extensions) {
            Ok(rows) => changed.extend(rows),
            Err(_) => {
                done = event.seq - 1;
                break;
            }
        }
    }
    let now = now_ms();
    let pruned = daemon
        .read(|store| match store.prunable_notifications(now)? {
            true => store.prune_notifications(now),
            false => Ok(0),
        })
        .is_ok_and(|pruned| pruned > 0);
    // At rest, nothing is written.
    if done > cursor {
        let _ = daemon.read(|store| store.set_notification_cursor(done));
    }
    changed.sort_unstable();
    changed.dedup();
    changed_event(daemon, &changed, pruned, "kept");
    crate::phone::check(daemon);
}

/// The rows of what waits for the user from before the cursor: a request still held for them,
/// a vault entry still asked for, a root's question nothing answered. What was answered makes
/// none.
fn seed(
    daemon: &Arc<Daemon>,
    cursor: u64,
    extensions: &[(&'static str, &'static str, crate::extensions::Says)],
) -> flottille_core::Result<Vec<u64>> {
    let events = daemon.read(|store| {
        store.events_named(
            &[
                "approval.requested",
                "approval.forwarded",
                "vault.asked",
                "vault.ask_joined",
                "vault.ask_answered",
                "agent.asked",
            ],
            0,
        )
    })?;
    let given: Vec<u64> = events
        .iter()
        .filter(|event| {
            event.name == "vault.ask_answered"
                || (event.name == "vault.ask_joined" && event.data["request"].is_u64())
        })
        .filter_map(|event| event.data["ask"].as_u64())
        .collect();
    let mut waiting: std::collections::HashMap<String, Vec<u64>> = Default::default();
    let mut changed = Vec::new();
    for event in events.iter().filter(|event| event.seq <= cursor) {
        let still = match event.name.as_str() {
            // `note` keeps one only while it is held for the user.
            "approval.requested" | "approval.forwarded" => true,
            "vault.asked" => !event.data["request"].is_u64() && !given.contains(&event.seq),
            // An ended session sends no event that would resolve its question later.
            "agent.asked" => match root(daemon, event.data["agent"].as_str())
                .filter(|id| !is_final(daemon, id))
            {
                Some(id) => waiting
                    .entry(id.clone())
                    .or_insert_with(|| {
                        crate::tree::waiting_for_the_user(daemon, &id)
                            .unwrap_or_default()
                            .iter()
                            .filter_map(|question| question["seq"].as_u64())
                            .collect()
                    })
                    .contains(&event.seq),
                None => false,
            },
            _ => false,
        };
        if still {
            changed.extend(note(daemon, event, extensions)?);
        }
    }
    Ok(changed)
}

/// The root of the agent's tree, its project and its workspace: the session a row belongs to.
fn session_of(daemon: &Daemon, agent: &str) -> (Option<String>, Option<String>, Option<String>) {
    let root = crate::tree::root_of(daemon, agent);
    session_at(daemon, root)
}

/// [`session_of`] for a request held for the user: the session at the top of the lead chain,
/// the one the user follows, where the led session is shown in its leader's Agents panel. A
/// leader of another machine is stood in for here and shown nowhere: the chain stops below it.
fn top_of(daemon: &Daemon, agent: &str) -> (Option<String>, Option<String>, Option<String>) {
    let mut root = crate::tree::root_of(daemon, agent);
    // Each session is its own root, at any length of chain: only a loop ends the walk early.
    let mut seen = std::collections::HashSet::new();
    while seen.insert(root.clone()) {
        let leader = daemon
            .read(|store| store.agent(&root))
            .ok()
            .flatten()
            .filter(is_led)
            .and_then(|agent| agent.launched_by)
            .filter(|leader| !crate::across::is_stand_in(leader));
        match leader {
            Some(leader) => root = crate::tree::root_of(daemon, &leader),
            None => break,
        }
    }
    session_at(daemon, root)
}

/// Whether `agent` is of a run a bot leads that the user did not write to: one that did is theirs.
fn run_of_a_bot(daemon: &Daemon, agent: &str) -> bool {
    let root = crate::tree::root_of(daemon, agent);
    let session = daemon.read(|store| store.agent(&root)).ok().flatten();
    session.is_some_and(|session| {
        session.routine.is_some() && crate::bot_sessions::led_by_bot(daemon, &session)
    })
}

fn session_at(daemon: &Daemon, root: String) -> (Option<String>, Option<String>, Option<String>) {
    match daemon.read(|store| store.agent(&root)).ok().flatten() {
        Some(Agent {
            id,
            project,
            workspace,
            ..
        }) => (Some(id), Some(project), workspace),
        None => (Some(root), None, None),
    }
}

/// What the row of an account's usage limit is about: the limit, since it was first said.
fn usage_limit_source(data: &Value) -> String {
    let of = |key: &str| data[key].as_str().unwrap_or_default();
    let since = data["since"].as_u64().unwrap_or_default();
    crate::quota::source(of("provider"), of("account"), of("model"), since)
}

/// Keeps one row: its number when it is new.
fn add(
    daemon: &Daemon,
    event: &Event,
    kind: &str,
    source: String,
    agent: Option<&str>,
    title: impl Into<String>,
    excerpt: impl Into<String>,
) -> flottille_core::Result<Vec<u64>> {
    add_while(
        daemon,
        event,
        kind,
        source,
        agent,
        title,
        excerpt,
        None,
        |_| Ok(true),
    )
}

/// Keeps one row while `still` holds, read in the same hold of the store as the row is written:
/// nothing changes between them. With `read_at`, the row is read in that same hold: it is never
/// unread, not even for an instant a client or the ringing could see.
#[allow(clippy::too_many_arguments)]
fn add_while(
    daemon: &Daemon,
    event: &Event,
    kind: &str,
    source: String,
    agent: Option<&str>,
    title: impl Into<String>,
    excerpt: impl Into<String>,
    read_at: Option<u64>,
    still: impl FnOnce(&flottille_core::store::Store) -> flottille_core::Result<bool>,
) -> flottille_core::Result<Vec<u64>> {
    let (session, project, workspace) = match agent {
        Some(agent) => {
            let (session, project, workspace) = match kind {
                "request" => top_of(daemon, agent),
                // A run of a bot's routine has no page the user goes to: it is its bot's.
                "routine" | "vault" if run_of_a_bot(daemon, agent) => {
                    let (session, ..) = top_of(daemon, agent);
                    let (_, project, workspace) = session_of(daemon, agent);
                    (session, project, workspace)
                }
                _ => session_of(daemon, agent),
            };
            // An agent the store no longer knows: the event says where it ran.
            (
                session,
                project.or_else(|| event.data["project"].as_str().map(str::to_owned)),
                workspace.or_else(|| event.data["workspace"].as_str().map(str::to_owned)),
            )
        }
        None => (
            None,
            event.data["project"].as_str().map(str::to_owned),
            event.data["workspace"].as_str().map(str::to_owned),
        ),
    };
    // Off for this kind in this project: not kept at all (`notification_settings.rs`).
    if crate::notification_settings::load(&daemon.paths).level(kind, project.as_deref())
        == flottille_core::notification_settings::Level::Off
    {
        return Ok(Vec::new());
    }
    let excerpt: String = excerpt.into();
    let new = New {
        at: event.at,
        kind: kind.to_owned(),
        source,
        session,
        project,
        workspace,
        title: title.into(),
        // Reduced to its words, it may hold in one part a secret that marks cut in several.
        excerpt: crate::rings::masked(&excerpt),
    };
    Ok(daemon
        .read(|store| {
            if at(Point::Add) {
                return Err(flottille_core::Error::Refused("the store failed".into()));
            }
            match still(store)? {
                true => {
                    let added = store.add_notification(&new)?;
                    if let (Some(id), Some(at)) = (added, read_at) {
                        store.read_notifications(Which::Ids(&[id]), at)?;
                    }
                    Ok(added)
                }
                false => Ok(None),
            }
        })?
        .into_iter()
        .collect())
}

/// What an answer resolves: the number of the row when it was waiting.
fn resolve(daemon: &Daemon, source: &str, at: u64) -> flottille_core::Result<Vec<u64>> {
    Ok(daemon
        .read(|store| store.resolve_notification(source, at))?
        .into_iter()
        .collect())
}

/// A root agent: the session itself. A child's report, question and failure go to its parent, never
/// to the user.
fn root(daemon: &Daemon, id: Option<&str>) -> Option<String> {
    let id = id?;
    let agent = daemon.read(|store| store.agent(id)).ok().flatten()?;
    agent.parent_here().is_none().then_some(agent.id)
}

/// [`root`] for what a session's own says, its report and its failure: a child an agent of
/// another machine launched has no parent here, and says them to that agent, not to the user. Its
/// question to the user (its parent's machine being off) is still the user's, which [`root`] keeps.
/// A led session says them to its leader, which is woken at each end of its turns: only the top
/// of a lead chain tells the user. Its question goes to the user only when its leader cannot take
/// it (`tree::pilot_of`), which [`root`] keeps too.
fn session(daemon: &Daemon, id: Option<&str>) -> Option<String> {
    let id = id?;
    let agent = daemon.read(|store| store.agent(id)).ok().flatten()?;
    (!agent.is_child() && !is_led(&agent)).then_some(agent.id)
}

/// At the end of a turn of a session the user launched: says that it is done ([`DONE`]), once, when
/// nothing of it goes on, it did not say so itself (its report, its question) and its page is not in
/// front of the user. Decided here, once all that ends with a turn was done, and not as the event of
/// the turn is read: by then its next turn may have begun. A bot is no session, one a bot leads is
/// its bot's to tell of, and a routine's run ends by its result.
pub fn turn_ended(daemon: &Daemon, id: &str, stop_reason: &str) {
    if matches!(stop_reason, "cancelled" | "interrupted" | "failed")
        || session(daemon, Some(id)).is_none()
        || crate::bots::is_bot(daemon, id)
        || crate::bot_sessions::asked_or_reported(daemon, id)
    {
        return;
    }
    let Ok(Some(agent)) = daemon.read(|store| store.agent(id)) else {
        return;
    };
    if agent.routine.is_some()
        || !crate::going_on::is_done(daemon, &agent)
        || crate::presence::in_sight(daemon, id)
    {
        return;
    }
    let last = crate::tree::last_messages(daemon, id)
        .pop()
        .unwrap_or_default();
    let text = crate::mcp::cut(&last, DONE_TEXT);
    // An event of its own, none of the conversation's: that one ends with its turn.
    if let Err(error) = daemon.emit(DONE, json!({"agent": id, "text": text})) {
        eprintln!("flottille daemon: the end of agent {id} is not said: {error}");
    }
}

/// A session another agent started and still leads, on this machine or another (its leader stood
/// in for here): not one handed to the user, nor one they detached.
fn is_led(agent: &Agent) -> bool {
    agent.led && agent.launched_by.is_some()
}

/// Whether the session ended or failed.
fn is_final(daemon: &Daemon, id: &str) -> bool {
    let agent = daemon.read(|store| store.agent(id)).ok().flatten();
    agent.is_some_and(|agent| agent.state.is_final())
}

/// Whether the request waits for the user: held by them, and nothing answered it.
fn waits(request: &approval::Request) -> bool {
    request.held_by == approval::USER && request.state == approval::RequestState::Pending
}

/// The rows an event makes or resolves.
fn note(
    daemon: &Arc<Daemon>,
    event: &Event,
    extensions: &[(&'static str, &'static str, crate::extensions::Says)],
) -> flottille_core::Result<Vec<u64>> {
    let data = &event.data;
    let agent = data["agent"].as_str();
    if let Some((_, kind, text)) = extensions.iter().find(|(name, _, _)| *name == event.name) {
        // An extension says what happened, and no event of its says when it is over: the row
        // tells, it does not wait for the user.
        return add(
            daemon,
            event,
            kind,
            format!("event:{}", event.seq),
            None,
            format!("From {kind}"),
            notification::first_line(&text(data)),
        );
    }
    Ok(match event.name.as_str() {
        "approval.requested" | "approval.forwarded" => {
            let Some(number) = data["number"].as_u64() else {
                return Ok(Vec::new());
            };
            let held = daemon.read(|store| store.request(number))?;
            match held {
                // It waits for the user as long as the user holds it and nothing answered it: one
                // the judge or the user answered before the keeper looked never waited, nor one
                // answered while it looked.
                Some(request) if waits(&request) => {
                    at(Point::SeenPending);
                    add_while(
                        daemon,
                        event,
                        "request",
                        format!("request:{number}"),
                        Some(request.agent.as_str()),
                        format!("Request #{number} waits for you"),
                        notification::excerpt(&notification::asked(&request.tool, &request.shown)),
                        None,
                        |store| Ok(store.request(number)?.is_some_and(|now| waits(&now))),
                    )?
                }
                _ => Vec::new(),
            }
        }
        "approval.decided" | "approval.cancelled" => match data["number"].as_u64() {
            Some(number) => resolve(daemon, &format!("request:{number}"), event.at)?,
            None => Vec::new(),
        },
        "agent.asked" if data["to"] == "user" => {
            let Some(id) = root(daemon, agent) else {
                return Ok(Vec::new());
            };
            let questions = flottille_core::question::of(data);
            add(
                daemon,
                event,
                "question",
                format!("question:{id}:{}", event.seq),
                Some(id.as_str()),
                "Asks you a question",
                // Its first line, as words: the rest and the options under it are the card's.
                notification::asks(&questions),
            )?
        }
        // An answer taken back before it was read: its question waits again.
        "delivery.withdrawn" => {
            let Some(id) = agent else {
                return Ok(Vec::new());
            };
            let waiting = crate::tree::waiting_for_the_user(daemon, id).unwrap_or_default();
            let mut changed = Vec::new();
            for delivery in data["deliveries"].as_array().into_iter().flatten() {
                let delivery = delivery.as_str().unwrap_or_default();
                let Some(message) = daemon.read(|store| store.delivery(delivery))? else {
                    continue;
                };
                for question in &waiting {
                    if crate::tree::answers_one(&message, question) {
                        let source = format!("question:{id}:{}", question["seq"]);
                        changed.extend(daemon.read(|store| store.reopen_notification(&source))?);
                    }
                }
            }
            changed
        }
        "agent.answered" | "agent.replaced" | "agent.resumed" | "agent.ended" | "agent.failed" => {
            let mut changed = match (event.name.as_str(), session(daemon, agent)) {
                ("agent.failed", Some(id)) => add(
                    daemon,
                    event,
                    "failure",
                    format!("event:{}", event.seq),
                    Some(id.as_str()),
                    "Failed",
                    notification::first_line(data["reason"].as_str().unwrap_or_default()),
                )?,
                _ => Vec::new(),
            };
            if let Some(id) = agent {
                changed.extend(reconcile_questions(daemon, id, event.at)?);
            }
            changed
        }
        "agent.reported" => match session(daemon, agent) {
            Some(id) => add(
                daemon,
                event,
                "report",
                format!("event:{}", event.seq),
                Some(id.as_str()),
                "Reported",
                notification::message(data["text"].as_str().unwrap_or_default()),
            )?,
            None => Vec::new(),
        },
        DONE => add(
            daemon,
            event,
            "report",
            format!("event:{}", event.seq),
            agent,
            "Is done",
            notification::message(data["text"].as_str().unwrap_or_default()),
        )?,
        // What a bot tells the user is its message to them: the rest of its turns rings nothing.
        // Told while its page is in front in a focused window, on whichever machine, it is read as
        // it arrives.
        crate::bot_tell::TOLD => {
            let in_front = agent.is_some_and(|bot| crate::presence::in_sight(daemon, bot));
            add_while(
                daemon,
                event,
                "told",
                format!("event:{}", event.seq),
                agent,
                "Tells you",
                notification::message(data["text"].as_str().unwrap_or_default()),
                in_front.then(now_ms),
                |_| Ok(true),
            )?
        }
        // One with its agent's request, which has its own row.
        "vault.asked" if data["request"].is_u64() => Vec::new(),
        "vault.ask_joined" if !data["request"].is_u64() => Vec::new(),
        "vault.asked" => add(
            daemon,
            event,
            "vault",
            format!("vault:{}", event.seq),
            agent,
            match (data["proposal"].as_str(), data["edit"].is_object()) {
                (Some("follow"), _) if data["follow"]["id"].is_null() => "Asks you for a link",
                (Some("follow"), _) => "Asks to follow",
                (Some("remove"), _) => "Proposes to remove a vault entry",
                (Some("merge"), _) => "Proposes to merge two vault entries",
                (_, true) => "Proposes a vault edit",
                (_, false) => "Asks you for a vault entry",
            },
            notification::excerpt(data["name"].as_str().unwrap_or_default()),
        )?,
        "vault.ask_answered" | "vault.ask_joined" => match data["ask"].as_u64() {
            Some(ask) => resolve(daemon, &format!("vault:{ask}"), event.at)?,
            None => Vec::new(),
        },
        // A followed address that does not answer: told once, resolved when it does.
        crate::follows::LOST => add(
            daemon,
            event,
            "incident",
            format!("follow:{}", data["follow"].as_str().unwrap_or_default()),
            None,
            format!(
                "{} no longer answers",
                data["name"].as_str().unwrap_or_default()
            ),
            "What was read last stays. It is tried again by itself.",
        )?,
        crate::follows::BACK => resolve(
            daemon,
            &format!("follow:{}", data["follow"].as_str().unwrap_or_default()),
            event.at,
        )?,
        "session.following_paused" => add(
            daemon,
            event,
            "paused",
            format!(
                "paused:{}:{}:{}",
                agent.unwrap_or_default(),
                data["follower"].as_str().unwrap_or_default(),
                event.seq
            ),
            agent,
            "A session stopped waking",
            "It and the agent that started it talk without you",
        )?,
        "session.following_resumed" => {
            // Every pause of that pair that still waits.
            let prefix = format!(
                "paused:{}:{}:",
                agent.unwrap_or_default(),
                data["follower"].as_str().unwrap_or_default()
            );
            let open = daemon.read(|store| store.unresolved_notifications("paused"))?;
            let mut changed = Vec::new();
            for source in open.iter().filter(|source| source.starts_with(&prefix)) {
                changed.extend(resolve(daemon, source, event.at)?);
            }
            changed
        }
        "run.agent_folders_unchecked" => add(
            daemon,
            event,
            "unchecked",
            format!("event:{}", event.seq),
            agent,
            "Agent folders were not all checked",
            notification::first_line(&format!(
                "Its run in {} ended",
                data["folder"].as_str().unwrap_or_default()
            )),
        )?,
        "run.agent_folders_put_back" => add(
            daemon,
            event,
            "put_back",
            format!("event:{}", event.seq),
            agent,
            "Agent folders were put back",
            notification::first_line(&format!(
                "A run in {} wrote in them",
                data["folder"].as_str().unwrap_or_default()
            )),
        )?,
        "remote.delivery_dropped" => add(
            daemon,
            event,
            "dropped",
            format!("event:{}", event.seq),
            None,
            "A message for another machine was dropped",
            notification::first_line(&crate::across::dropped_text(data)),
        )?,
        "project.folder_kept" => {
            let project = data["project"].as_str().unwrap_or_default();
            let (what, text) = match data["why"].as_str() {
                Some(why) => ("is not deleted yet", why.to_owned()),
                None => (
                    "is kept",
                    format!(
                        "{} is in {}",
                        data["found"].as_str().unwrap_or_default(),
                        data["folder"].as_str().unwrap_or_default()
                    ),
                ),
            };
            add(
                daemon,
                event,
                "failure",
                format!("event:{}", event.seq),
                None,
                format!("The folder of {project} {what}, its launch did not start"),
                notification::first_line(&text),
            )?
        }
        // The agent that asked for it is told by a delivery.
        "workspace.removal_failed" if agent.is_none() => add(
            daemon,
            event,
            "failure",
            format!("event:{}", event.seq),
            None,
            format!(
                "The workspace {} is not removed",
                data["workspace"].as_str().unwrap_or_default()
            ),
            notification::first_line(data["why"].as_str().unwrap_or_default()),
        )?,
        // One notice an agent at most: another reason takes the place of the one before.
        crate::across::MODE_WAITING => {
            let source = |id: &Value| format!("mode:{}", id.as_str().unwrap_or_default());
            let mut changed = match data["replaces"].is_string() {
                true => resolve(daemon, &source(&data["replaces"]), event.at)?,
                false => Vec::new(),
            };
            changed.extend(add(
                daemon,
                event,
                "dropped",
                source(&data["id"]),
                None,
                "An agent on another machine keeps its mode",
                notification::first_line(&crate::across::mode_waiting_text(data)),
            )?);
            // The last word of a machine removed waits for nothing, and is the user's to read.
            if data["why"] == crate::across::REMOVED {
                daemon.read(|store| store.close_notification(&source(&data["id"])))?;
            }
            changed
        }
        crate::across::MODE_SETTLED => resolve(
            daemon,
            &format!("mode:{}", data["id"].as_str().unwrap_or_default()),
            event.at,
        )?,
        // A routine's run rings when it has something to say, and its routine rings then; one
        // that could not start says so. Nothing, a skip, and a routine that never rings, are its
        // history alone.
        "routine.ran" => {
            let run = &data["run"];
            let name = data["routine"]["name"].as_str().unwrap_or_default();
            let summary = run["summary"].as_str().unwrap_or_default();
            let rings = match data["routine"]["rings"].as_str() {
                Some(flottille_core::routine::RINGS_SOMETHING) => true,
                // Only a list with an item the last run's had not: one without a list has none.
                Some(flottille_core::routine::RINGS_NEW) => run["items"]
                    .as_array()
                    .is_some_and(|items| items.iter().any(|item| item["new"] == true)),
                _ => false,
            };
            let source = format!("routine-run:{}", run["id"]);
            match run["outcome"].as_str().unwrap_or_default() {
                flottille_core::routine::SOMETHING if rings => add(
                    daemon,
                    event,
                    "routine",
                    source,
                    run["session"].as_str(),
                    name,
                    notification::message(summary),
                )?,
                flottille_core::routine::GOES_ON if rings => add(
                    daemon,
                    event,
                    "routine",
                    source,
                    run["session"].as_str(),
                    name,
                    notification::first_line(&format!("{summary} · its session goes on")),
                )?,
                flottille_core::routine::FAILED if run["session"].is_null() => add(
                    daemon,
                    event,
                    "failure",
                    source,
                    None,
                    format!("{name} could not run"),
                    notification::first_line(run["why"].as_str().unwrap_or_default()),
                )?,
                _ => Vec::new(),
            }
        }
        // An outside service's incident: the user is told while it is open, and its row is
        // resolved when the page says it is over.
        "incident.opened" => add(
            daemon,
            event,
            "incident",
            format!(
                "{}{}",
                crate::incidents::SOURCE,
                data["incident"]["link"].as_str().unwrap_or_default()
            ),
            None,
            format!(
                "{} reports an incident",
                data["name"].as_str().unwrap_or_default()
            ),
            notification::excerpt(data["incident"]["excerpt"].as_str().unwrap_or_default()),
        )?,
        // A forge's limit: told once, resolved at its reset.
        "forge.limited" => {
            let source = format!("{}{}", crate::forge::budget::SOURCE, data["since"]);
            let title = data["title"].as_str().unwrap_or_default();
            // The same notice says another time, or comes back: its row, not a second one.
            match daemon.read(|store| store.renew_notification(&source, title))? {
                Some(id) => vec![id],
                None => add(
                    daemon,
                    event,
                    "limit",
                    source,
                    None,
                    title,
                    "What was read last is shown meanwhile",
                )?,
            }
        }
        "forge.limit_over" => resolve(
            daemon,
            &format!("{}{}", crate::forge::budget::SOURCE, data["since"]),
            event.at,
        )?,
        // An account's usage limit: told once for all that waits on it, resolved when it is over.
        "provider.limited" => {
            let source = usage_limit_source(data);
            let title = data["title"].as_str().unwrap_or_default();
            match daemon.read(|store| store.renew_notification(&source, title))? {
                Some(id) => vec![id],
                None => add(
                    daemon,
                    event,
                    "usage_limit",
                    source,
                    None,
                    title,
                    data["says"].as_str().unwrap_or_default(),
                )?,
            }
        }
        "provider.limit_over" => resolve(daemon, &usage_limit_source(data), event.at)?,
        "incident.resolved" => resolve(
            daemon,
            &format!(
                "{}{}",
                crate::incidents::SOURCE,
                data["incident"]["link"].as_str().unwrap_or_default()
            ),
            event.at,
        )?,
        "agent.tool_served" => match notification::forged(event) {
            Some(forged) => add(
                daemon,
                event,
                if forged.ticket {
                    "ticket"
                } else {
                    "pull_request"
                },
                format!("event:{}", event.seq),
                Some(forged.agent.as_str()),
                forged.said,
                forged.excerpt,
            )?,
            None => Vec::new(),
        },
        _ => Vec::new(),
    })
}

/// The questions of a root that nothing waits on any more are resolved: the store says which are
/// open, whatever event told the keeper to look (`tree::unanswered`).
fn reconcile_questions(
    daemon: &Arc<Daemon>,
    agent: &str,
    at: u64,
) -> flottille_core::Result<Vec<u64>> {
    let prefix = format!("question:{agent}:");
    let open: Vec<String> = daemon
        .read(|store| store.unresolved_notifications("question"))?
        .into_iter()
        .filter(|source| source.starts_with(&prefix))
        .collect();
    if open.is_empty() {
        return Ok(Vec::new());
    }
    let final_agent = daemon
        .read(|store| store.agent(agent))
        .ok()
        .flatten()
        .is_none_or(|agent| agent.state.is_final());
    let waiting: Vec<u64> = match final_agent {
        true => Vec::new(),
        false => crate::tree::waiting_for_the_user(daemon, agent)
            .unwrap_or_default()
            .iter()
            .filter_map(|question| question["seq"].as_u64())
            .collect(),
    };
    let mut changed = Vec::new();
    for source in open.iter().filter(|source| {
        let seq = source
            .rsplit(':')
            .next()
            .and_then(|seq| seq.parse::<u64>().ok());
        !seq.is_some_and(|seq| waiting.contains(&seq))
    }) {
        changed.extend(resolve(daemon, source, at)?);
    }
    Ok(changed)
}

/// The points of the keeper a test stops at, or makes fail (`tests::at`).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Point {
    /// The events after the cursor are read, none noted yet.
    Read,
    /// A request was seen waiting for the user, its row not kept yet.
    SeenPending,
    /// A row is about to be kept: `true` makes the store fail.
    Add,
}

#[cfg(not(test))]
fn at(_: Point) -> bool {
    false
}

#[cfg(test)]
fn at(point: Point) -> bool {
    tests::at(point)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flottille_core::approval::{Decision, Kind, Request, RequestState};
    use serde_json::json;
    use std::cell::RefCell;
    use std::sync::mpsc;
    use std::time::Duration;

    type Hook = Box<dyn FnMut() -> bool>;

    thread_local! {
        /// What the keeper does at each point, on the thread that keeps: each test sets its own.
        static SEAMS: RefCell<Vec<(Point, Hook)>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn at(point: Point) -> bool {
        SEAMS.with(|seams| {
            let mut seams = seams.borrow_mut();
            let mut fails = false;
            for (at, hook) in seams.iter_mut() {
                if *at == point {
                    fails |= hook();
                }
            }
            fails
        })
    }

    fn on(point: Point, hook: impl FnMut() -> bool + 'static) {
        SEAMS.with(|seams| seams.borrow_mut().push((point, Box::new(hook))));
    }

    /// A daemon on a throwaway store with the root agent `a`, no bus.
    fn a_daemon(dir: &std::path::Path) -> Arc<Daemon> {
        let paths = flottille_core::paths::Paths {
            runtime: dir.join("runtime"),
            state: dir.join("state"),
            config: dir.join("config"),
            data: dir.join("data"),
        };
        // The keyring is the daemon's memory, never the user's.
        std::fs::create_dir_all(&paths.config).unwrap();
        std::fs::write(paths.config.join("keyring.toml"), "backend = \"memory\"\n").unwrap();
        let mut store = flottille_core::store::Store::open_in_memory().unwrap();
        store
            .create_agent(
                &crate::daemon::tests::an_agent("a"),
                ("agent.created", json!({})),
            )
            .unwrap();
        let projects = crate::projects::Projects::open(&paths).unwrap();
        Arc::new(Daemon::new(&paths, store, projects, 0, None))
    }

    /// A request of `a` held for the user: its number.
    fn held(daemon: &Daemon) -> u64 {
        held_in(daemon, "a")
    }

    /// A request of `agent` held for the user: its number.
    fn held_in(daemon: &Daemon, agent: &str) -> u64 {
        daemon
            .write(|store| {
                let (request, event) = store.ask(&Request {
                    number: 0,
                    agent: agent.into(),
                    call_key: None,
                    tool: "fs_read".into(),
                    arguments: json!({"path": ".env"}),
                    shown: json!({"path": ".env"}),
                    reasons: Vec::new(),
                    base: true,
                    kind: Kind::Call,
                    says: Vec::new(),
                    judgement: None,
                    held_by: approval::USER.into(),
                    forwards: Vec::new(),
                    state: RequestState::Pending,
                    decision: None,
                    created_at: 0,
                    decided_at: None,
                    place: None,
                    digest: None,
                    does: None,
                    deed: None,
                })?;
                Ok((request.number, event))
            })
            .unwrap()
    }

    fn deny(daemon: &Daemon, number: u64) {
        daemon
            .write(|store| {
                let (_, event) = store
                    .decide(number, Decision::Deny, approval::USER)?
                    .unwrap();
                Ok(((), Some(event)))
            })
            .unwrap();
    }

    fn cursor(daemon: &Daemon) -> u64 {
        daemon
            .read(|store| store.notification_cursor())
            .unwrap()
            .unwrap()
    }

    fn last(daemon: &Daemon) -> u64 {
        daemon.read(|store| store.last_seq()).unwrap()
    }

    fn rows(daemon: &Daemon) -> Vec<notification::Notification> {
        daemon
            .read(|store| store.notifications(None, 100, false))
            .unwrap()
    }

    /// A keep on a thread of its own that stops at `point` until it is let go: the keep, the
    /// word that it stopped, and what lets it go.
    fn stopped_at(
        daemon: &Arc<Daemon>,
        point: Point,
    ) -> (std::thread::JoinHandle<()>, mpsc::Sender<()>) {
        let (stopped, stop) = mpsc::channel();
        let (go, going) = mpsc::channel::<()>();
        let kept = daemon.clone();
        let keeping = std::thread::spawn(move || {
            let mut once = Some((stopped, going));
            on(point, move || {
                if let Some((stopped, going)) = once.take() {
                    stopped.send(()).unwrap();
                    let _ = going.recv();
                }
                false
            });
            keep(&kept);
        });
        stop.recv_timeout(Duration::from_secs(10))
            .expect("the keep stopped where it was asked to");
        (keeping, go)
    }

    /// Another keep while the first is stopped: it is given time to run, or to wait for the
    /// first.
    fn another_keep(daemon: &Arc<Daemon>) -> (std::thread::JoinHandle<()>, mpsc::Receiver<()>) {
        let (done, finished) = mpsc::channel();
        let kept = daemon.clone();
        let keeping = std::thread::spawn(move || {
            keep(&kept);
            let _ = done.send(());
        });
        let _ = finished.recv_timeout(Duration::from_millis(300));
        (keeping, finished)
    }

    #[test]
    fn two_keeps_at_once_never_take_the_cursor_back() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        keep(&daemon);
        daemon.emit("remote.delivery_dropped", json!({})).unwrap();
        let (first, go) = stopped_at(&daemon, Point::Read);

        let later = daemon.emit("remote.delivery_dropped", json!({})).unwrap();
        let (second, _) = another_keep(&daemon);
        go.send(()).unwrap();
        first.join().unwrap();
        second.join().unwrap();

        assert!(cursor(&daemon) >= later.seq, "the cursor went back");
        assert_eq!(rows(&daemon).len(), 2);
    }

    #[test]
    fn a_request_decided_while_the_keeper_looks_waits_for_nobody() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        keep(&daemon);
        let number = held(&daemon);
        let (first, go) = stopped_at(&daemon, Point::SeenPending);

        // Answered between the keeper's look and its row.
        deny(&daemon, number);
        let (second, _) = another_keep(&daemon);
        go.send(()).unwrap();
        first.join().unwrap();
        second.join().unwrap();

        assert!(
            daemon
                .read(|store| store.unresolved_notifications("request"))
                .unwrap()
                .is_empty(),
            "a row waits for an answered request: {:?}",
            rows(&daemon)
        );
    }

    #[test]
    fn a_keep_with_nothing_new_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        daemon.emit("remote.delivery_dropped", json!({})).unwrap();
        keep(&daemon);
        // The keep after a change passes the keeper's own `notifications.changed`.
        keep(&daemon);
        let before = daemon.read(|store| Ok(store.changes_made())).unwrap();

        keep(&daemon);

        assert_eq!(
            daemon.read(|store| Ok(store.changes_made())).unwrap(),
            before
        );
    }

    #[test]
    fn what_waits_at_the_upgrade_is_in_the_centre_after_it() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        let waiting = held(&daemon);
        let answered = held(&daemon);
        deny(&daemon, answered);
        let asked = daemon
            .emit(
                "vault.asked",
                json!({"agent": "a", "project": "app", "name": "DEPLOY_TOKEN"}),
            )
            .unwrap();
        let given = daemon
            .emit(
                "vault.asked",
                json!({"agent": "a", "project": "app", "name": "OTHER_TOKEN"}),
            )
            .unwrap();
        daemon
            .emit("vault.ask_answered", json!({"ask": given.seq}))
            .unwrap();
        daemon
            .write(|store| {
                let event = store.append_agent_event(
                    "a",
                    "agent.asked",
                    json!({"agent": "a", "to": "user", "question": "Which branch?"}),
                    false,
                )?;
                Ok(((), Some(event)))
            })
            .unwrap();
        // As the migration leaves it: at the last event there was.
        let upto = last(&daemon);
        daemon
            .read(|store| store.set_notification_cursor(upto))
            .unwrap();

        keep(&daemon);

        let mut kept: Vec<(String, String, bool)> = rows(&daemon)
            .into_iter()
            .map(|row| (row.kind, row.title, row.resolved))
            .collect();
        kept.sort();
        assert_eq!(
            kept,
            [
                (
                    "question".to_owned(),
                    "Asks you a question".to_owned(),
                    false
                ),
                (
                    "request".to_owned(),
                    format!("Request #{waiting} waits for you"),
                    false
                ),
                (
                    "vault".to_owned(),
                    "Asks you for a vault entry".to_owned(),
                    false
                ),
            ],
            "{asked:?}"
        );
    }

    #[test]
    fn a_question_of_a_session_that_ended_before_the_upgrade_is_not_in_the_centre() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        let mut gone = crate::daemon::tests::an_agent("gone");
        gone.state = flottille_core::agent::AgentState::Ended;
        daemon
            .write(|store| {
                let event = store.create_agent(&gone, ("agent.created", json!({})))?;
                Ok(((), Some(event)))
            })
            .unwrap();
        daemon
            .write(|store| {
                let event = store.append_agent_event(
                    "gone",
                    "agent.asked",
                    json!({"agent": "gone", "to": "user", "question": "Which branch?"}),
                    false,
                )?;
                Ok(((), Some(event)))
            })
            .unwrap();
        let upto = last(&daemon);
        daemon
            .read(|store| store.set_notification_cursor(upto))
            .unwrap();

        keep(&daemon);

        assert!(
            rows(&daemon).is_empty(),
            "a question of an ended session waits in the centre: {:?}",
            rows(&daemon)
        );
    }

    #[test]
    fn a_failed_write_keeps_its_event_for_the_next_keep() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        keep(&daemon);
        let dropped = daemon.emit("remote.delivery_dropped", json!({})).unwrap();
        on(Point::Add, || true);
        keep(&daemon);
        SEAMS.with(|seams| seams.borrow_mut().clear());
        assert!(rows(&daemon).is_empty());
        assert!(cursor(&daemon) < dropped.seq, "the cursor passed the event");

        keep(&daemon);

        assert_eq!(rows(&daemon).len(), 1);
    }

    #[test]
    fn what_an_extension_says_does_not_claim_to_need_the_user() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        keep(&daemon);
        daemon
            .emit(
                "connection.signed_out",
                json!({"name": "tracker", "why": "its token expired"}),
            )
            .unwrap();

        keep(&daemon);

        let kept = rows(&daemon);
        assert_eq!(kept.len(), 1);
        assert_ne!(kept[0].title, "Needs you");
        assert!(!kept[0].needs_you);
        assert_eq!(
            daemon.read(|store| store.unread_notifications()).unwrap(),
            (0, 1)
        );
    }

    #[test]
    fn a_session_message_piece_wakes_nothing_and_a_request_does() {
        let piece = Event {
            seq: 1,
            at: 1,
            name: "agent.message".into(),
            data: json!({"agent": "a1", "text": "hello"}),
        };
        assert!(!relevant(&piece));
        let request = Event {
            name: "approval.requested".into(),
            ..piece.clone()
        };
        assert!(relevant(&request));
        let served = Event {
            name: "agent.tool_served".into(),
            data: json!({"agent": "a1", "tool": "forge", "outcome": "ok",
                "arguments": {"action": "create", "title": "x"}}),
            ..piece.clone()
        };
        assert!(relevant(&served));
        let read = Event {
            data: json!({"agent": "a1", "tool": "forge", "outcome": "ok",
                "arguments": {"action": "list"}}),
            ..served
        };
        assert!(!relevant(&read));
    }

    /// The chain of the user's session `a`: it leads `b`, which leads `c`, each a root its leader
    /// launched.
    fn a_lead_chain(daemon: &Daemon) {
        for (id, leader) in [("b", "a"), ("c", "b")] {
            let mut led = crate::daemon::tests::an_agent(id);
            led.launched_by = Some(leader.into());
            led.led = true;
            daemon
                .write(|store| {
                    let event = store.create_agent(&led, ("agent.created", json!({})))?;
                    Ok(((), Some(event)))
                })
                .unwrap();
        }
    }

    /// `agent` says `name` with `data`, as its own event.
    fn says(daemon: &Daemon, agent: &str, name: &str, data: Value) -> Event {
        daemon
            .write(|store| {
                let event = store.append_agent_event(agent, name, data, false)?;
                Ok((event.clone(), Some(event)))
            })
            .unwrap()
    }

    fn reports(daemon: &Daemon, agent: &str, text: &str) {
        says(
            daemon,
            agent,
            "agent.reported",
            json!({"agent": agent, "text": text}),
        );
    }

    fn kept(daemon: &Daemon) -> Vec<(String, Option<String>, String)> {
        rows(daemon)
            .into_iter()
            .map(|row| (row.kind, row.session, row.excerpt))
            .collect()
    }

    /// The turn of `agent` ended well, with what it says last.
    fn ends_its_turn(daemon: &Daemon, agent: &str, last: &str) {
        says(
            daemon,
            agent,
            "agent.prompted",
            json!({"agent": agent, "text": "Go on", "deliveries": []}),
        );
        says(
            daemon,
            agent,
            "agent.message",
            json!({"agent": agent, "text": last}),
        );
        is_idle(daemon, agent);
        turn_ended(daemon, agent, "end_turn");
    }

    fn is_idle(daemon: &Daemon, agent: &str) {
        daemon
            .write(|store| {
                let change = flottille_core::store::AgentChange {
                    state: Some(flottille_core::agent::AgentState::Idle),
                    ..Default::default()
                };
                let (_, event) = store.change_agent(agent, change, None)?;
                Ok(((), event))
            })
            .unwrap();
    }

    fn done(agent: &str, last: &str) -> (String, Option<String>, String) {
        ("report".to_owned(), Some(agent.to_owned()), last.to_owned())
    }

    #[test]
    fn a_session_done_with_no_report_says_it_once_for_each_time_it_was_given_work() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        keep(&daemon);

        ends_its_turn(&daemon, "a", "Login fixed.");
        keep(&daemon);
        assert_eq!(kept(&daemon), [done("a", "Login fixed.")]);

        ends_its_turn(&daemon, "a", "Logout too.");
        keep(&daemon);
        assert_eq!(kept(&daemon).len(), 2, "{:?}", kept(&daemon));
    }

    #[test]
    fn a_session_that_reported_is_not_said_done_once_more() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        keep(&daemon);

        says(
            &daemon,
            "a",
            "agent.prompted",
            json!({"agent": "a", "text": "Go on", "deliveries": []}),
        );
        reports(&daemon, "a", "Login fixed.");
        is_idle(&daemon, "a");
        turn_ended(&daemon, "a", "end_turn");
        keep(&daemon);

        assert_eq!(kept(&daemon), [done("a", "Login fixed.")]);
    }

    #[test]
    fn a_led_session_done_says_it_to_its_leader_alone() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        a_lead_chain(&daemon);
        keep(&daemon);

        ends_its_turn(&daemon, "b", "Prototype ready.");
        keep(&daemon);

        assert!(kept(&daemon).is_empty(), "{:?}", kept(&daemon));
    }

    #[test]
    fn a_turn_cut_or_failed_is_not_the_end_of_a_session() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        keep(&daemon);
        is_idle(&daemon, "a");

        for stop in ["cancelled", "interrupted", "failed"] {
            turn_ended(&daemon, "a", stop);
        }
        keep(&daemon);

        assert!(kept(&daemon).is_empty(), "{:?}", kept(&daemon));
    }

    #[test]
    fn a_session_with_something_going_on_is_not_done() {
        // A message queued for it.
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        keep(&daemon);
        crate::deliveries::queue(&daemon, "a", "user", None, "And the logout?");
        ends_its_turn(&daemon, "a", "Login fixed.");
        keep(&daemon);
        assert!(kept(&daemon).is_empty(), "queued: {:?}", kept(&daemon));

        // A request the user holds.
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        keep(&daemon);
        held(&daemon);
        ends_its_turn(&daemon, "a", "I wait for you.");
        keep(&daemon);
        assert!(
            kept(&daemon).iter().all(|(kind, ..)| kind == "request"),
            "held: {:?}",
            kept(&daemon)
        );

        // A child at work; once it is over, the next end is said.
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        keep(&daemon);
        let mut child = crate::daemon::tests::an_agent("c");
        child.parent = Some("a".into());
        child.depth = 1;
        daemon
            .write(|store| {
                let event = store.create_agent(&child, ("agent.created", json!({})))?;
                Ok(((), Some(event)))
            })
            .unwrap();
        ends_its_turn(&daemon, "a", "My helper works.");
        keep(&daemon);
        assert!(kept(&daemon).is_empty(), "child: {:?}", kept(&daemon));
        is_idle(&daemon, "c");
        ends_its_turn(&daemon, "a", "All is there.");
        keep(&daemon);
        assert_eq!(kept(&daemon), [done("a", "All is there.")]);
    }

    #[test]
    fn only_the_top_of_a_lead_chain_notifies_its_reports() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        a_lead_chain(&daemon);
        keep(&daemon);

        reports(&daemon, "c", "Layout fixed");
        reports(&daemon, "b", "Prototype ready");
        reports(&daemon, "a", "Dashboard done");
        keep(&daemon);

        assert_eq!(
            kept(&daemon),
            [(
                "report".to_owned(),
                Some("a".to_owned()),
                "Dashboard done".to_owned()
            )]
        );
    }

    #[test]
    fn only_the_top_of_a_lead_chain_notifies_its_failure() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        a_lead_chain(&daemon);
        keep(&daemon);

        says(
            &daemon,
            "b",
            "agent.failed",
            json!({"agent": "b", "reason": "b broke"}),
        );
        says(
            &daemon,
            "a",
            "agent.failed",
            json!({"agent": "a", "reason": "a broke"}),
        );
        keep(&daemon);

        assert_eq!(
            kept(&daemon),
            [(
                "failure".to_owned(),
                Some("a".to_owned()),
                "a broke".to_owned()
            )]
        );
    }

    #[test]
    fn a_detached_session_notifies_its_next_report() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        a_lead_chain(&daemon);
        reports(&daemon, "b", "Before");
        keep(&daemon);

        daemon
            .write(|store| {
                let (_, event) = store.change_agent(
                    "b",
                    flottille_core::store::AgentChange {
                        detached_from: Some("a".into()),
                        ..Default::default()
                    },
                    Some(("agent.detached", json!({"agent": "b", "from": "a"}))),
                )?;
                Ok(((), event))
            })
            .unwrap();
        reports(&daemon, "b", "After");
        keep(&daemon);

        assert_eq!(
            kept(&daemon),
            [(
                "report".to_owned(),
                Some("b".to_owned()),
                "After".to_owned()
            )]
        );
    }

    #[test]
    fn a_request_held_in_a_led_session_notifies_and_opens_the_top_of_the_chain() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        a_lead_chain(&daemon);
        keep(&daemon);

        let number = held_in(&daemon, "c");
        keep(&daemon);

        let kept = rows(&daemon);
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(kept[0].title, format!("Request #{number} waits for you"));
        assert_eq!(kept[0].session.as_deref(), Some("a"));
    }

    #[test]
    fn a_question_a_led_session_asks_the_user_is_the_users() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        a_lead_chain(&daemon);
        keep(&daemon);

        // Its leader follows it: the question went to the leader.
        says(
            &daemon,
            "b",
            "agent.asked",
            json!({"agent": "b", "to": "pilot", "pilot": "a", "question": "Which chart?"}),
        );
        // Its leader cannot take it: the question is the user's.
        says(
            &daemon,
            "b",
            "agent.asked",
            json!({"agent": "b", "to": "user", "pilot": null, "question": "Which colour?"}),
        );
        keep(&daemon);

        assert_eq!(
            kept(&daemon),
            [(
                "question".to_owned(),
                Some("b".to_owned()),
                "Which colour?".to_owned()
            )]
        );
    }

    #[test]
    fn the_startup_seed_brings_back_no_row_from_a_led_sessions_report() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path());
        a_lead_chain(&daemon);
        reports(&daemon, "c", "Layout fixed");
        reports(&daemon, "b", "Prototype ready");
        says(
            &daemon,
            "b",
            "agent.failed",
            json!({"agent": "b", "reason": "b broke"}),
        );
        let upto = last(&daemon);
        daemon
            .read(|store| store.set_notification_cursor(upto))
            .unwrap();

        keep(&daemon);

        assert!(kept(&daemon).is_empty(), "{:?}", kept(&daemon));
    }
}
