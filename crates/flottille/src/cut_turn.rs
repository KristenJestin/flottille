//! A turn that was cut, by the death of its process or by a stop of the daemon (`docs/agents.md`,
//! "A death"): the agent takes it up again with one `resume` delivery, which gives it again all
//! the turn held, whatever its kind, since a process may die before it reads what it was given.
//! What it answered or acted on after it was given is only quoted as told: it is not news.

use std::collections::HashSet;
use std::sync::Arc;

use flottille_core::agent::Agent;
use flottille_core::approval::{self, Delivery};
use flottille_core::protocol::Event;
use flottille_core::store::{Store, now_ms};
use serde_json::Value;

use crate::commands::Message;
use crate::daemon::Daemon;
use crate::deliveries;

/// How many cut turns in a row are gone back over.
const TURNS: usize = 20;
/// How many of the agent's last calls, and of the deliveries it was last given, are looked at.
const LOOKED_AT: usize = 200;
/// How much of a delivery already told is quoted, in characters: its words are in the session.
const QUOTED_CHARS: usize = 600;

/// Whether the delivery `id` takes up a turn that was cut.
pub fn takes_up(id: &str) -> bool {
    // `-died-`: as versions up to 0.7.3 stored it.
    id.starts_with("resume-") && (id.contains("-cut-") || id.contains("-died-"))
}

fn ids(prompted: &Event) -> impl Iterator<Item = &str> {
    prompted.data["deliveries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

/// The prompts the agent's last turn answers, the newest first: its own and, while one takes up a
/// turn that was cut, those of that turn, given again with it ([`with_before`]).
pub fn prompts(store: &Store, agent: &str) -> flottille_core::Result<Vec<Event>> {
    let last = store.last_agent_events(agent, "agent.prompted", 1)?;
    match last.iter().any(|prompted| ids(prompted).any(takes_up)) {
        true => with_before(store, agent),
        false => Ok(last),
    }
}

/// The prompts of what the agent's last turn does, the newest first: its own and those it goes on
/// with, however many times it was tried again. Those of a turn that was cut ([`prompts`]), that a
/// usage limit or a failure stopped, or in which its session was replaced.
pub fn gone_on_with(store: &Store, agent: &str) -> flottille_core::Result<Vec<Event>> {
    let (mut found, mut cut): (Vec<Event>, bool) = (Vec::new(), false);
    loop {
        let next = found.last().map_or(END, |event| event.seq);
        let before = store.agent_events_named_before(agent, "agent.prompted", next, 1)?;
        let Some(prompted) = before.into_iter().next() else {
            return Ok(found);
        };
        if let Some(after) = found.last()
            && !goes_on(after)
            && !(ids(after).any(replaces) && stopped(store, agent, &prompted, after.seq)?)
            // What takes up a cut turn gives again what was refused before it too.
            && !(cut && undone(store, agent, &prompted, after.seq)?)
        {
            return Ok(found);
        }
        cut |= ids(&prompted).any(takes_up);
        found.push(prompted);
    }
}

/// Whether the delivery `id` starts a session that replaces the agent's, lost or compacted.
fn replaces(id: &str) -> bool {
    id.starts_with("resume-") && !takes_up(id)
}

/// Whether the prompt only has the agent go on with the turn before it: one that was cut, or that a
/// usage limit refused, tried again (`quota::KIND`), whatever else it holds.
fn goes_on(prompted: &Event) -> bool {
    ids(prompted).any(|id| takes_up(id) || tries(id))
}

/// Whether the delivery `id` has the agent try again after a usage limit.
fn tries(id: &str) -> bool {
    id.starts_with("quota-")
}

/// Whether the turn of `prompted`, over before the event `until`, left what it was given undone: a
/// usage limit refused it, or it only went on with one before and did not end well either.
fn undone(
    store: &Store,
    agent: &str,
    prompted: &Event,
    until: u64,
) -> flottille_core::Result<bool> {
    if during(store, agent, prompted, until, "agent.provider_limit")?.is_some() {
        return Ok(true);
    }
    Ok(goes_on(prompted) && stopped(store, agent, prompted, until)?)
}

/// Whether the turn of `prompted`, over before the event `until`, did not end well.
fn stopped(
    store: &Store,
    agent: &str,
    prompted: &Event,
    until: u64,
) -> flottille_core::Result<bool> {
    let during = |name: &str| during(store, agent, prompted, until, name);
    let well = during("agent.turn_ended")?.is_some_and(|ended| {
        !matches!(
            ended.data["stop_reason"].as_str(),
            Some("failed" | "interrupted")
        )
    });
    Ok(!well
        || during("agent.provider_limit")?.is_some()
        || during("agent.provider_error")?.is_some())
}

/// The last event `name` of the turn of `prompted`, over before the event `until`.
fn during(
    store: &Store,
    agent: &str,
    prompted: &Event,
    until: u64,
    name: &str,
) -> flottille_core::Result<Option<Event>> {
    let last = store.agent_events_named_before(agent, name, until, 1)?;
    Ok(last.into_iter().find(|event| event.seq > prompted.seq))
}

/// The end of the agent's events: past any number, which the store keeps signed.
const END: u64 = i64::MAX as u64;

/// The prompt of the agent's last turn, and the one before it as long as the next goes on with it
/// or it was left undone. However many times it only tried again, the turn it tried is reached.
fn with_before(store: &Store, agent: &str) -> flottille_core::Result<Vec<Event>> {
    let (mut found, mut turns): (Vec<Event>, usize) = (Vec::new(), 0);
    loop {
        let next = found.last().map_or(END, |event| event.seq);
        let page = store.agent_events_named_before(agent, "agent.prompted", next, LOOKED_AT)?;
        if page.is_empty() {
            return Ok(found);
        }
        for prompted in page {
            if let Some(after) = found.last()
                && !goes_on(after)
                && !undone(store, agent, &prompted, after.seq)?
            {
                return Ok(found);
            }
            turns += usize::from(!ids(&prompted).any(tries));
            found.push(prompted);
            if turns == TURNS {
                return Ok(found);
            }
        }
    }
}

/// A delivery the cut turn was given, and whether the agent plainly read it.
struct Given {
    delivery: Delivery,
    read: bool,
}

/// All the agent's cut turn was given, its `prompts`, in order: what each held and the notes its
/// calls brought it.
fn given(store: &Store, agent: &str, prompts: &[Event]) -> flottille_core::Result<Vec<Given>> {
    let Some(first) = prompts.last() else {
        return Ok(Vec::new());
    };
    let notes = store.last_agent_events(agent, "delivery.sent", LOOKED_AT)?;
    let mut givings: Vec<&Event> = notes
        .iter()
        .filter(|sent| sent.data["how"] == "note" && sent.seq > first.seq)
        .chain(prompts)
        .collect();
    givings.sort_by_key(|event| event.seq);
    let said = store
        .last_agent_events(agent, "agent.message", 1)?
        .first()
        .map_or(0, |event| event.seq);
    let calls = store.last_agent_events(agent, "agent.tool_served", LOOKED_AT)?;
    // A message, or a call made after it: one that was under way when it was given says nothing.
    let read = |given: &Event| {
        said > given.seq
            || calls.iter().any(|call| {
                let took = call.data["duration_ms"].as_u64().unwrap_or(0);
                call.seq > given.seq && call.at.saturating_sub(took) >= given.at
            })
    };
    let (mut held, mut seen) = (Vec::new(), HashSet::new());
    for giving in givings {
        let read = read(giving);
        for id in ids(giving).filter(|id| !takes_up(id)) {
            if !seen.insert(id) {
                continue;
            }
            if let Some(delivery) = store.delivery(id)?.filter(|given| given.state == "sent") {
                held.push(Given { delivery, read });
            }
        }
    }
    Ok(held)
}

/// Whether `delivery` no longer holds, so that giving it again would mislead: a reminder of what
/// was answered since, a notebook (given anew at each start of the process), or what a compaction
/// that ended with the turn asked for.
fn is_over(daemon: &Daemon, delivery: &Delivery) -> bool {
    let of_compaction = [
        crate::compaction::HANDOFF_KIND,
        crate::compaction::bot::KIND,
    ]
    .iter()
    .any(|kind| {
        delivery
            .id
            .starts_with(&format!("{kind}-{}-", delivery.agent))
    });
    of_compaction
        || delivery.kind == crate::bots::NOTEBOOK_KIND
        || crate::unanswered::overtaken(daemon, delivery)
}

/// The agent's turn was cut, for `why`, its deliveries marked sent: it is woken to take it up,
/// and given again what that turn held.
pub fn take_up(daemon: &Arc<Daemon>, agent: &Agent, why: &str) {
    let held = held(daemon, agent, prompts);
    let (body, images) = given_again(why, held, Some(QUOTED_CHARS));
    deliveries::deliver_message(
        daemon,
        &agent.id,
        "resume",
        Some(id_of(agent, agent.epoch)),
        &Message::plain(&body),
        approval::BETWEEN_TURNS,
        images,
    );
}

/// What `agent` was given last and never answered, for its session `epoch` on another account, which
/// has none of what was said: the turn a usage limit refused, with those refused before it and
/// whatever became of the tries since, or one
/// that was cut and not taken up yet. One delivery of it, built from what happened: what was still
/// to take up those turns says the same, and goes. `None` when its last turn ended well.
pub fn left_behind(daemon: &Daemon, agent: &Agent, epoch: u64) -> Option<Delivery> {
    let (refused, cut) = daemon
        .read(|store| {
            let prompted = store.last_agent_events(&agent.id, "agent.prompted", 1)?;
            let left = match prompted.first() {
                Some(prompted) => undone(store, &agent.id, prompted, END)?,
                None => false,
            };
            let stopped = store
                .quota_wait(&agent.id)?
                .is_some_and(|wait| wait.stopped);
            let mut waiting = store.deliveries(&agent.id, "queued")?;
            waiting.extend(store.deliveries(&agent.id, "sending")?);
            Ok((
                left || stopped,
                waiting.iter().any(|delivery| takes_up(&delivery.id)),
            ))
        })
        .ok()?;
    let why = match (refused, cut) {
        (true, _) => "Your provider refused your last turn, its usage limit reached",
        (false, true) => "Your session was stopped",
        (false, false) => return None,
    };
    let first = format!("brief-{}-", agent.id);
    let resume = format!("resume-{}-", agent.id);
    let mut held = held(daemon, agent, with_before);
    held.retain(|given| {
        let id = &given.delivery.id;
        // What starts a session is given anew to this one, and the limit is behind it.
        given.delivery.kind != crate::quota::KIND
            && !id.starts_with(&first)
            && !id.starts_with(&resume)
            && !crate::memory::digest::is_digest(&agent.id, id)
    });
    // All of it was given back, and goes by itself.
    if held.is_empty() && !cut {
        return None;
    }
    let (body, images) = given_again(why, held, None);
    Some(deliveries::delivery_of(
        &agent.id,
        "resume",
        Some(id_of(agent, epoch)),
        &Message::plain(&body),
        approval::BETWEEN_TURNS,
        images,
    ))
}

fn id_of(agent: &Agent, epoch: u64) -> String {
    format!("resume-{}-{epoch}-cut-{}", agent.id, now_ms())
}

/// What the turn of `prompts` held and still holds.
fn held(
    daemon: &Daemon,
    agent: &Agent,
    prompts: fn(&Store, &str) -> flottille_core::Result<Vec<Event>>,
) -> Vec<Given> {
    let mut held = daemon
        .read(|store| given(store, &agent.id, &prompts(store, &agent.id)?))
        .unwrap_or_else(|error| {
            eprintln!(
                "flottille daemon: agent {}: what its cut turn held cannot be read: {error}",
                agent.id
            );
            Vec::new()
        });
    held.retain(|given| !is_over(daemon, &given.delivery));
    held
}

/// The words that take up a turn cut for `why`, which `held` that, and its pictures. What was told
/// already is quoted at `most` that long; whole, its pictures with it, for a session that never had it.
fn given_again(why: &str, held: Vec<Given>, most: Option<usize>) -> (String, Vec<String>) {
    let (read, again): (Vec<Given>, Vec<Given>) = held.into_iter().partition(|given| given.read);
    let mut body = format!(
        "{why}, and your last turn was cut: check the real state of your place, then go on."
    );
    if !again.is_empty() {
        body.push_str(" What that turn was given is given again, as it may not have reached you:");
        for given in &again {
            body.push_str(&format!(
                "\n\n<cut_message kind=\"{}\">\n{}\n</cut_message>",
                given.delivery.kind,
                crate::compaction::escaped(&given.delivery.body)
            ));
        }
    }
    if !read.is_empty() {
        body.push_str(
            "\n\nYou were told this already, and went on after it: it is quoted, it is not new.",
        );
        for given in &read {
            let words: Vec<&str> = given.delivery.body.split_whitespace().collect();
            body.push_str(&format!(
                "\n- {}: \"{}\"",
                given.delivery.kind,
                crate::mcp::cut(&words.join(" "), most.unwrap_or(usize::MAX))
            ));
        }
    }
    let quoted = read.into_iter().filter(|_| most.is_none());
    let images = again
        .into_iter()
        .chain(quoted)
        .flat_map(|given| given.delivery.images)
        .collect();
    (body, images)
}
