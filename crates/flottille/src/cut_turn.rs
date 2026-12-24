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
/// turn that was cut, the prompt of that turn, given again with it.
pub fn prompts(store: &Store, agent: &str) -> flottille_core::Result<Vec<Event>> {
    let last = store.last_agent_events(agent, "agent.prompted", 1)?;
    if !last.iter().any(|prompted| ids(prompted).any(takes_up)) {
        return Ok(last);
    }
    let mut prompts = store.last_agent_events(agent, "agent.prompted", TURNS)?;
    let taking_up = prompts
        .iter()
        .take_while(|prompted| ids(prompted).any(takes_up))
        .count();
    prompts.truncate(taking_up + 1);
    Ok(prompts)
}

/// A delivery the cut turn was given, and whether the agent plainly read it.
struct Given {
    delivery: Delivery,
    read: bool,
}

/// All the agent's cut turn was given, in order: what its prompt held and the notes its calls
/// brought it.
fn given(store: &Store, agent: &str) -> flottille_core::Result<Vec<Given>> {
    let prompts = prompts(store, agent)?;
    let Some(first) = prompts.last() else {
        return Ok(Vec::new());
    };
    let notes = store.last_agent_events(agent, "delivery.sent", LOOKED_AT)?;
    let mut givings: Vec<&Event> = notes
        .iter()
        .filter(|sent| sent.data["how"] == "note" && sent.seq > first.seq)
        .chain(&prompts)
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
    let mut held = daemon
        .read(|store| given(store, &agent.id))
        .unwrap_or_else(|error| {
            eprintln!(
                "flottille daemon: agent {}: what its cut turn held cannot be read: {error}",
                agent.id
            );
            Vec::new()
        });
    held.retain(|given| !is_over(daemon, &given.delivery));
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
                crate::mcp::cut(&words.join(" "), QUOTED_CHARS)
            ));
        }
    }
    let images = again
        .into_iter()
        .flat_map(|given| given.delivery.images)
        .collect();
    deliveries::deliver_message(
        daemon,
        &agent.id,
        "resume",
        Some(format!(
            "resume-{}-{}-cut-{}",
            agent.id,
            agent.epoch,
            now_ms()
        )),
        &Message::plain(&body),
        approval::BETWEEN_TURNS,
        images,
    );
}
