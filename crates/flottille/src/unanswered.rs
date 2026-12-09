//! The reminder of what an agent asked that is still unanswered (`docs/design.md` §5.2): nothing
//! an agent asks waits for a human, it is answered at once that it is held; but an agent often
//! ends its turn to wait for the answer, and nothing would wake it until it comes. When a request
//! of an agent of this machine waits longer than the delay the user set (3 minutes unless they
//! chose, `remind_unanswered_minutes` of `sessions.toml`), the agent is sent one `unanswered`
//! delivery, between turns, saying it can go on with what does not need the answer.
//!
//! Every request is read from the store, whatever its kind: a call the gate held (for the user or
//! a parent, an action, a connection's write, an upload…), a vault entry asked for, a question
//! (`ask`), and a call held on another machine whose answer an agent of this one awaits (it is
//! reminded here, where it runs). The delivery's id names the request: it is sent once, never
//! again, a restart of the daemon included. Checked from the daemon's start and the sweep, which
//! reads the store's clock: no timer of its own.

use std::sync::Arc;

use flottille_core::agent::Agent;
use flottille_core::approval;
use flottille_core::secrets;
use flottille_core::store::{Store, now_ms};

use crate::daemon::Daemon;
use crate::deliveries;

/// The kind of the delivery: made only by the daemon of the agent it reminds.
pub const KIND: &str = "unanswered";

/// The longest a request is said in, in characters.
const WORDS_CHARS: usize = 300;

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

/// From the daemon's start and the sweep: reminds each agent of the requests unanswered past the
/// delay, once each. Off when the user turned reminders off; a file that cannot be read reminds
/// as the default does.
pub fn check(daemon: &Arc<Daemon>) {
    let Some(minutes) = crate::inactive::read(&daemon.paths)
        .unwrap_or_default()
        .remind
    else {
        return;
    };
    let delay = minutes * 60_000;
    let now = now_ms();
    for waiting in waiting(daemon) {
        if now.saturating_sub(waiting.since) < delay {
            continue;
        }
        let sent = daemon.read(|store| store.delivery(&waiting.id));
        if !matches!(sent, Ok(None)) {
            continue;
        }
        let waited = now.saturating_sub(waiting.since) / 60_000;
        let body = format!(
            "Still no answer to {} ({waited} min). Go on with what does not need it; if nothing \
             can go on without it, say what blocks you and end your turn.",
            waiting.words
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

/// Every request an agent running here waits on, of every kind.
fn waiting(daemon: &Daemon) -> Vec<Waiting> {
    // Stand-ins are left out: the machine their agent runs on reminds it.
    let agents = daemon.read(Store::live_agents).unwrap_or_default();
    if agents.is_empty() {
        return Vec::new();
    }
    let here = |id: &str| agents.iter().any(|agent| agent.id == id);
    let env = std::env::vars_os().collect();
    let words = |text: String| {
        let text = secrets::mask(&text, &env);
        match text.chars().count() > WORDS_CHARS {
            true => format!("{}…", text.chars().take(WORDS_CHARS).collect::<String>()),
            false => text,
        }
    };
    let mut waiting = Vec::new();
    for agent in &agents {
        let held = daemon
            .read(|store| store.pending_requests_of(&agent.id))
            .unwrap_or_default();
        waiting.extend(held.into_iter().map(|request| Waiting {
            id: format!("{KIND}-request-{}", request.number),
            agent: agent.id.clone(),
            since: request.created_at,
            words: words(format!(
                "request #{}, {}",
                request.number,
                crate::subscriptions::request_said(&request)
            )),
        }));
        if agent.waiting_on_answer {
            waiting.extend(
                questions(daemon, agent)
                    .into_iter()
                    .map(|(seq, at, text)| Waiting {
                        id: format!("{KIND}-ask-{seq}"),
                        agent: agent.id.clone(),
                        since: at,
                        words: words(format!("your question: {text}")),
                    }),
            );
        }
    }
    let asks = daemon.read(crate::vault::open_asks).unwrap_or_default();
    waiting.extend(
        asks.into_iter()
            .filter(|ask| here(&ask.agent))
            .map(|ask| Waiting {
                id: format!("{KIND}-vault-{}-{}", ask.number, ask.agent),
                agent: ask.agent,
                since: ask.at,
                words: words(format!(
                    "request #{}, a vault entry asked: {}: {}",
                    ask.number, ask.name, ask.why
                )),
            }),
    );
    let awaited = daemon.read(Store::awaited_answers).unwrap_or_default();
    waiting.extend(
        awaited
            .into_iter()
            .filter(|(_, _, agent, _)| here(agent))
            .map(|(machine, request, agent, at)| Waiting {
                words: words(format!(
                    "request #{request} on {}, a call held there for approval",
                    crate::across::machine_named(daemon, &machine)
                )),
                id: format!("{KIND}-awaited-{machine}-{request}-{agent}"),
                agent,
                since: at,
            }),
    );
    waiting
}

/// The questions `agent` asked that wait for their answer: (the event's seq, when, the text). A
/// root's, to the user or its pilot, each until answered; another's, its last, while it waits.
fn questions(daemon: &Daemon, agent: &Agent) -> Vec<(u64, u64, String)> {
    let said = |question: &serde_json::Value| question.as_str().unwrap_or_default().to_owned();
    let root = agent.parent_here().is_none() && !crate::across::remote_child(daemon, agent);
    if !root {
        return daemon
            .read(|store| store.last_agent_events(&agent.id, "agent.asked", 1))
            .unwrap_or_default()
            .into_iter()
            .map(|event| (event.seq, event.at, said(&event.data["question"])))
            .collect();
    }
    ["user", "pilot"]
        .into_iter()
        .flat_map(|to| crate::tree::unanswered_to(daemon, &agent.id, to).unwrap_or_default())
        .map(|open| {
            (
                open["seq"].as_u64().unwrap_or_default(),
                open["at"].as_u64().unwrap_or_default(),
                said(&open["question"]),
            )
        })
        .collect()
}
