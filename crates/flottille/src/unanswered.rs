//! The reminder of what an agent asked that is still unanswered (`docs/design.md` §5.2): nothing
//! an agent asks waits for a human, it is answered at once that it is held; but an agent often
//! ends its turn to wait for the answer, and nothing would wake it until it comes. When a request
//! waits longer than the delay the user set (3 minutes unless they chose,
//! `remind_unanswered_minutes`), the agent that asked is sent one `unanswered` delivery, between
//! turns, saying it can go on with what does not need the answer.
//!
//! Every request is read from the store of the machine that holds it, whatever its kind: a call
//! the gate held (for the user or a parent, an action, a connection's or the vault's write, an
//! upload…), a vault entry asked for, a question (`ask`). Whoever asked is reminded, a stand-in of
//! another machine's agent as one of this machine's: its delivery goes to that agent by the route
//! of every delivery to a stand-in (`across::to_caller`), so the words are the same on one machine
//! and across. The delivery's id names the request: it is sent once, never again, a restart of the
//! daemon included; one still queued when its request is answered is withdrawn before it is read.
//!
//! Only what was asked since this version first started is reminded, and, at a start, nothing
//! that came due long before it: a daemon that was off does not wake every idle session at once.
//! Checked from the daemon's start and the sweep, which reads the store's clock: no timer of its
//! own.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use flottille_core::agent::Agent;
use flottille_core::approval::{self, Delivery, RequestState};
use flottille_core::secrets;
use flottille_core::store::{Store, now_ms};

use crate::daemon::Daemon;
use crate::deliveries;

/// The kind of the delivery.
pub const KIND: &str = "unanswered";

/// The longest a request is said in, in characters.
const WORDS_CHARS: usize = 300;

/// How long past its due a request may have come due before the daemon started and still be
/// reminded at the start: a restart's few minutes, not a night off.
const START_BOUND_MS: u64 = 2 * 60_000;

/// The vault's events that open an ask.
const VAULT_ASKS: [&str; 2] = ["vault.asked", "vault.ask_joined"];

/// What the reminders keep between two sweeps.
#[derive(Default)]
pub struct State {
    /// When the daemon first checked: its start. 0 before.
    started: AtomicU64,
    /// The newest vault ask's seq when the asks were last read, and whether every open ask was
    /// settled then (reminded, or never to be): while both hold, the asks are not read again.
    vault: Mutex<Option<(u64, bool)>>,
}

/// A request of an agent that waits for its answer.
struct Waiting {
    /// The delivery's id, which names the request: one reminder per request.
    id: String,
    agent: String,
    /// When it was held or asked.
    since: u64,
    /// The request in its words, masked and cut.
    words: String,
}

/// What a sweep reminds of: the delay, now, and the oldest a request may have been asked.
struct Due {
    delay: u64,
    now: u64,
    floor: u64,
}

impl Due {
    /// Whether a request asked at `since` is due now and may be reminded.
    fn due(&self, since: u64) -> bool {
        since >= self.floor && self.now.saturating_sub(since) >= self.delay
    }
}

/// From the daemon's start and the sweep: reminds whoever asked of the requests unanswered past
/// the delay, once each. Off when the user turned reminders off.
pub fn check(daemon: &Arc<Daemon>) {
    let now = now_ms();
    let started = match daemon.unanswered.started.load(Ordering::Relaxed) {
        0 => {
            daemon.unanswered.started.store(now, Ordering::Relaxed);
            now
        }
        at => at,
    };
    let Some(minutes) = crate::inactive::remind(&daemon.paths) else {
        return;
    };
    let delay = minutes * 60_000;
    let since = daemon.read(Store::unanswered_since).unwrap_or(u64::MAX);
    let due = Due {
        delay,
        now,
        floor: since.max(started.saturating_sub(delay + START_BOUND_MS)),
    };
    for waiting in waiting(daemon, &due) {
        let body = format!(
            "Still no answer to {} ({} min). Go on with what does not need it; if nothing can go \
             on without it, say what blocks you and end your turn.",
            waiting.words,
            now.saturating_sub(waiting.since) / 60_000
        );
        deliveries::deliver(
            daemon,
            &waiting.agent,
            KIND,
            Some(waiting.id),
            &body,
            approval::BETWEEN_TURNS,
        );
    }
}

/// Whether the reminder `id` was stored already.
fn sent(daemon: &Daemon, id: &str) -> bool {
    !matches!(daemon.read(|store| store.delivery(id)), Ok(None))
}

/// The requests due and not reminded yet, of every agent that has not ended, stand-ins included.
fn waiting(daemon: &Daemon, due: &Due) -> Vec<Waiting> {
    // A bot's agent record is in no list of sessions: its questions wait for the user as a
    // root's do, and it is reminded of them the same way.
    let agents = daemon
        .read(|store| {
            let mut agents = store.live_agents_and_stand_ins()?;
            agents.extend(
                store
                    .bot_records()?
                    .into_iter()
                    .filter(|bot| !bot.state.is_final()),
            );
            Ok(agents)
        })
        .unwrap_or_default();
    if agents.is_empty() {
        return Vec::new();
    }
    let env = std::env::vars_os().collect();
    let words = |text: String| {
        let text = secrets::mask(&text, &env);
        match text.chars().count() > WORDS_CHARS {
            true => format!("{}…", text.chars().take(WORDS_CHARS).collect::<String>()),
            false => text,
        }
    };
    let mut waiting = Vec::new();
    let mut keep = |id: String, agent: &str, since: u64, said: &dyn Fn() -> String| {
        if due.due(since) && !sent(daemon, &id) {
            waiting.push(Waiting {
                id,
                agent: agent.to_owned(),
                since,
                words: words(said()),
            });
        }
    };
    for agent in &agents {
        let held = daemon
            .read(|store| store.pending_requests_of(&agent.id))
            .unwrap_or_default();
        for request in held {
            keep(
                format!("{KIND}-request-{}", request.number),
                &agent.id,
                request.created_at,
                &|| {
                    format!(
                        "request #{}, {}",
                        request.number,
                        crate::subscriptions::request_said(&request)
                    )
                },
            );
        }
        if agent.waiting_on_answer {
            for (seq, at, text) in questions(daemon, agent, due) {
                keep(ask_id(seq), &agent.id, at, &|| {
                    format!("your question: {text}")
                });
            }
        }
    }
    for ask in vault_asks(daemon, due) {
        if !agents.iter().any(|agent| agent.id == ask.agent) {
            continue;
        }
        keep(
            vault_id(ask.number, &ask.agent),
            &ask.agent,
            ask.at,
            &|| {
                format!(
                    "request #{}, a vault entry asked: {}: {}",
                    ask.number, ask.name, ask.why
                )
            },
        );
    }
    waiting
}

/// What an agent reads beside a message of the user's that left the questions `open` waiting
/// (#2219): that it answers none of them when what the user had in front of them is `known`, else
/// to say whether it does. `None` when none waits.
pub fn still_waits(open: &[serde_json::Value], known: bool) -> Option<String> {
    let text = open.first()?["question"].as_str().unwrap_or_default();
    let mut text: String = match text.chars().count() > WORDS_CHARS {
        true => format!("{}…", text.chars().take(WORDS_CHARS).collect::<String>()),
        false => text.to_owned(),
    };
    let number = |open: &serde_json::Value| open["seq"].as_u64().unwrap_or_default();
    let first = number(&open[0]);
    if open.len() > 1 {
        let others: Vec<String> = open[1..]
            .iter()
            .map(|open| format!("#{}", number(open)))
            .collect();
        text = format!("{text}\n(and {} more: {})", others.len(), others.join(", "));
    }
    Some(match known {
        true => format!(
            "Your question still waits (#{first}): the user's message does not answer it, and its \
             answer comes apart: {text}"
        ),
        false => format!(
            "The user wrote this while your question waits (#{first}): {text}\n\nIf it answers it, \
             go on with it and say so with ask {{\"answered\": {first}}}; else it still waits."
        ),
    })
}

/// What the id of [`still_waits`] holds between the ask and the message.
const WITH: &str = "-with-";

/// The id of what [`still_waits`] says with the user's message `message`: it names the ask, as a
/// reminder's does, and is dropped as one once that ask is answered.
pub fn still_id(seq: u64, message: &str) -> String {
    format!("{}{WITH}{message}", ask_id(seq))
}

/// Whether the delivery `id` is what [`still_waits`] says.
pub fn is_still(id: &str) -> bool {
    id.starts_with(&format!("{KIND}-ask-")) && id.contains(WITH)
}

fn ask_id(seq: u64) -> String {
    format!("{KIND}-ask-{seq}")
}

fn vault_id(number: u64, agent: &str) -> String {
    format!("{KIND}-vault-{number}-{agent}")
}

/// The open vault asks, read only when one may be due and not settled: the asks' history is
/// decoded once a new ask came, or while one waits for its due.
fn vault_asks(daemon: &Daemon, due: &Due) -> Vec<crate::vault::OpenAsk> {
    let Ok(Some((newest, at))) = daemon.read(|store| store.newest_event_of(&VAULT_ASKS)) else {
        return Vec::new();
    };
    // Every ask is older than what may be reminded.
    if at < due.floor {
        return Vec::new();
    }
    if *daemon.unanswered.vault.lock().unwrap() == Some((newest, true)) {
        return Vec::new();
    }
    let asks = daemon.read(crate::vault::open_asks).unwrap_or_default();
    // Settled: each open ask reminded already, or never to be (too old).
    let settled = asks.iter().all(|ask| {
        ask.at < due.floor || (due.due(ask.at) && sent(daemon, &vault_id(ask.number, &ask.agent)))
    });
    *daemon.unanswered.vault.lock().unwrap() = Some((newest, settled));
    asks
}

/// The questions `agent` asked that may be due and wait for their answer: (the event's seq, when,
/// the text). A root's, to the user or its pilot, each until answered; another's, its last, while
/// it waits. The open ones are worked out only when an asked one is due and not reminded.
fn questions(daemon: &Daemon, agent: &Agent, due: &Due) -> Vec<(u64, u64, String)> {
    let asked = daemon
        .read(|store| store.last_agent_events(&agent.id, "agent.asked", 50))
        .unwrap_or_default();
    let candidates: Vec<u64> = asked
        .iter()
        .filter(|event| due.due(event.at) && !sent(daemon, &ask_id(event.seq)))
        .map(|event| event.seq)
        .collect();
    if candidates.is_empty() {
        return Vec::new();
    }
    let said = |question: &serde_json::Value| question.as_str().unwrap_or_default().to_owned();
    let open: Vec<(u64, u64, String)> = match is_root(daemon, agent) {
        false => asked
            .first()
            .map(|event| (event.seq, event.at, said(&event.data["question"])))
            .into_iter()
            .collect(),
        true => ["user", "pilot"]
            .into_iter()
            .flat_map(|to| crate::tree::unanswered_to(daemon, &agent.id, to).unwrap_or_default())
            .map(|open| {
                (
                    open["seq"].as_u64().unwrap_or_default(),
                    open["at"].as_u64().unwrap_or_default(),
                    said(&open["question"]),
                )
            })
            .collect(),
    };
    open.into_iter()
        .filter(|(seq, _, _)| candidates.contains(seq))
        .collect()
}

/// Whether `agent` asks the user or its pilot, not a parent.
fn is_root(daemon: &Daemon, agent: &Agent) -> bool {
    agent.parent_here().is_none() && !crate::across::remote_child(daemon, agent)
}

/// Whether the reminder `delivery` was overtaken: its request was answered while it waited to be
/// read. A reminder that names no request it knows is kept.
pub fn overtaken(daemon: &Daemon, delivery: &Delivery) -> bool {
    if delivery.kind != KIND {
        return false;
    }
    let Some(rest) = delivery.id.strip_prefix(&format!("{KIND}-")) else {
        return false;
    };
    let number = |text: &str| text.split('-').next().and_then(|n| n.parse::<u64>().ok());
    if let Some(number) = rest.strip_prefix("request-").and_then(number) {
        return daemon
            .read(|store| store.request(number))
            .ok()
            .flatten()
            .is_some_and(|request| request.state != RequestState::Pending);
    }
    if let Some(seq) = rest.strip_prefix("ask-").and_then(number) {
        let Ok(Some(agent)) = daemon.read(|store| store.agent(&delivery.agent)) else {
            return false;
        };
        if !agent.waiting_on_answer {
            return true;
        }
        if !is_root(daemon, &agent) {
            return false;
        }
        return !["user", "pilot"].into_iter().any(|to| {
            crate::tree::unanswered_to(daemon, &agent.id, to)
                .unwrap_or_default()
                .iter()
                .any(|open| open["seq"].as_u64() == Some(seq))
        });
    }
    if let Some(number) = rest.strip_prefix("vault-").and_then(number) {
        return !daemon
            .read(crate::vault::open_asks)
            .unwrap_or_default()
            .iter()
            .any(|ask| ask.number == number && ask.agent == delivery.agent);
    }
    false
}

/// Withdraws the reminders of `queued` that were overtaken, and gives back the others.
pub fn drop_overtaken(daemon: &Daemon, agent: &str, queued: Vec<Delivery>) -> Vec<Delivery> {
    queued
        .into_iter()
        .filter(|delivery| {
            if !overtaken(daemon, delivery) {
                return true;
            }
            let _ = daemon.write(|store| {
                let (_, event) = store.withdraw_of(agent, &delivery.id, KIND)?;
                Ok(((), event))
            });
            false
        })
        .collect()
}
