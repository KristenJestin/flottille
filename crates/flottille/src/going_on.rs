//! Whether an agent goes on (`docs/bots.md`, "What it waits for", #2231). One rule, used for a
//! session a bot leads, for its children and for the sessions it leads, whatever machine each runs
//! on: **an agent goes on while it is in a turn, or itself waits for something that will end and
//! wake it**. What never ends (a server) is no wait, nor what can no longer come (what it follows
//! cannot be read: it was told so, `subscriptions::source_read`).

use std::collections::HashSet;
use std::sync::OnceLock;

use flottille_core::agent::{Agent, AgentState};
use flottille_core::approval;
use flottille_core::store::now_ms;
use flottille_core::subscription::NO_DEADLINE;

use crate::daemon::Daemon;

/// The vault asks open, read once for all the agents looked at together, when one needs them.
pub(crate) type Asks = OnceLock<Vec<crate::vault::OpenAsk>>;

/// Something an agent waits for: what, in a few words, and until when it counts
/// ([`NO_DEADLINE`] for what ends by itself).
pub struct Wait {
    pub what: String,
    pub until: u64,
}

/// What `agent` asked and nobody answered yet: its requests held, here or on another machine, its
/// vault asks, its question.
/// The answer is delivered to it, whoever gives it. Not what it asked of its launcher unless
/// `of_launcher`: seen from the launcher, that is the launcher's to do, and waits for nothing.
pub fn asked(daemon: &Daemon, agent: &Agent, of_launcher: bool, asks: &Asks) -> Vec<String> {
    let mut waits: Vec<String> = daemon
        .read(|store| store.pending_requests_of(&agent.id))
        .unwrap_or_default()
        .iter()
        .filter(|request| of_launcher || request.held_by == approval::USER)
        .map(|request| format!("approval #{}", request.number))
        .collect();
    waits.extend(crate::across::held_elsewhere(daemon, &agent.id));
    waits.extend(
        asks.get_or_init(|| daemon.read(crate::vault::open_asks).unwrap_or_default())
            .iter()
            .filter(|ask| ask.agent == agent.id)
            .map(|ask| format!("the vault entry {}", ask.name)),
    );
    if agent.waiting_on_answer {
        let to_user = daemon
            .read(|store| store.last_agent_events(&agent.id, "agent.asked", 1))
            .is_ok_and(|asked| asked.first().is_none_or(|event| event.data["to"] == "user"));
        match to_user {
            true => waits.push("the user's answer".to_owned()),
            false if of_launcher => waits.push("its bot's answer".to_owned()),
            false => {}
        }
    }
    waits
}

/// What `agent` left going, whose end wakes it: what it follows (a pull request, a ticket, a run,
/// its own wake), here or on another machine that watches it for it, its commands that end, and its
/// agents that go on, here or on another machine.
pub fn left_going(daemon: &Daemon, agent: &Agent, asks: &Asks) -> Vec<Wait> {
    left(daemon, agent, asks, &mut HashSet::from([agent.id.clone()]))
}

fn left(daemon: &Daemon, agent: &Agent, asks: &Asks, met: &mut HashSet<String>) -> Vec<Wait> {
    let lasting = |what: String| Wait {
        what,
        until: NO_DEADLINE,
    };
    let mut waits: Vec<Wait> = Vec::new();
    if let Some(followed) = crate::subscriptions::will_wake(daemon, &agent.id) {
        waits.push(lasting(
            followed.trim_start_matches("waiting for ").to_owned(),
        ));
    }
    waits.extend(
        daemon
            .read(|store| store.task_watches(&agent.id, crate::bot_tasks::OF_A_SESSION))
            .unwrap_or_default()
            .into_iter()
            // A machine that left watches nothing for it any more.
            .filter(|watch| crate::across::runs_still(daemon, &watch.machine))
            .map(|watch| lasting(watch.named)),
    );
    waits.extend(works(daemon, agent, asks, met));
    waits
}

/// What of `agent` is at work: its commands that end, and its agents that go on, here or on another
/// machine.
fn works(daemon: &Daemon, agent: &Agent, asks: &Asks, met: &mut HashSet<String>) -> Vec<Wait> {
    let now = now_ms();
    let mut waits: Vec<Wait> = crate::runs::going_of(daemon, &agent.id)
        .into_iter()
        .filter_map(|(what, until)| {
            let until = until.filter(|until| *until > now)?;
            Some(Wait { what, until })
        })
        .collect();
    let mut agents: Vec<(String, u64)> = daemon
        .read(|store| store.children(&agent.id))
        .unwrap_or_default()
        .into_iter()
        .chain(crate::subscriptions::led_here(daemon, &agent.id))
        .filter_map(|below| {
            let until = until_met(daemon, &below, asks, met)?;
            Some((below.title.unwrap_or(below.id), until))
        })
        .collect();
    agents.extend(crate::across::going_elsewhere(daemon, &agent.id));
    if let Some(until) = agents.iter().map(|(_, until)| *until).max() {
        let named: Vec<String> = agents.into_iter().map(|(title, _)| title).collect();
        waits.push(Wait {
            what: format!("its agents: {}", named.join(", ")),
            until,
        });
    }
    waits
}

/// Whether `agent`, between turns, has done all it was given: nothing of its own is at work, it asked
/// nothing that waits, no message is queued for it, it set no wake, and no usage limit holds it. What
/// it follows outside (a pull request, a ticket) is no work of its own: that may take days, and it is
/// done meanwhile.
pub fn is_done(daemon: &Daemon, agent: &Agent) -> bool {
    let asks = Asks::new();
    agent.state == AgentState::Idle
        && !crate::deliveries::wakes_soon(daemon, &agent.id)
        && !crate::quota::waits(daemon, &agent.id)
        && !crate::subscriptions::of(daemon, &agent.id)
            .iter()
            .any(|one| one.source == crate::subscriptions::TIMER)
        && asked(daemon, agent, true, &asks).is_empty()
        && works(daemon, agent, &asks, &mut HashSet::from([agent.id.clone()])).is_empty()
}

/// Until when `agent` goes on, seen from the agent that launched it: `None` when it does not.
pub fn until(daemon: &Daemon, agent: &Agent, asks: &Asks) -> Option<u64> {
    until_met(daemon, agent, asks, &mut HashSet::new())
}

/// [`until`], each agent of `met` looked at once: two that wait on each other wait for nothing.
fn until_met(
    daemon: &Daemon,
    agent: &Agent,
    asks: &Asks,
    met: &mut HashSet<String>,
) -> Option<u64> {
    if agent.state.is_final() || !met.insert(agent.id.clone()) {
        return None;
    }
    if matches!(agent.state, AgentState::Working | AgentState::Starting)
        || crate::deliveries::wakes_soon(daemon, &agent.id)
        || !asked(daemon, agent, false, asks).is_empty()
    {
        return Some(NO_DEADLINE);
    }
    left(daemon, agent, asks, met)
        .into_iter()
        .map(|wait| wait.until)
        .max()
}

/// What of `agent` still runs and is no wait: a server, or a line whose end is not known.
pub fn no_wait(daemon: &Daemon, agent: &str) -> Vec<String> {
    let now = now_ms();
    crate::runs::going_of(daemon, agent)
        .into_iter()
        .filter(|(_, until)| until.is_none_or(|until| until <= now))
        .map(|(what, _)| what)
        .collect()
}
