//! `agent.messages` (`docs/protocol.md`): the last messages of a conversation as data, for a
//! program that shows a short one or a script that wants the last answer. What is a message is
//! decided by the code that shows the conversation: the window's model folds the events, and the
//! rule of a bot's work, the phone's too, says what its page hides.

use flottille_core::agent::Agent;
use flottille_core::protocol::Event;
use flottille_core::question;
use flottille_window::conversation::{Block, Conversation, USER};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::projects::Failure;

/// The messages given when no number is asked, and the most a page holds.
const LAST: usize = 20;
const MOST: usize = 1_000;
/// The events read first; twice as many each time they hold too few messages.
const READ: usize = 1_000;
/// The asks read before those events, for the answers given to them later.
const ASKS: usize = 50;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    agent: String,
    #[serde(default)]
    last: Option<usize>,
    #[serde(default)]
    before: Option<u64>,
}

/// The last messages of the conversation, or the last before the event `before`, oldest first.
pub fn page(daemon: &Daemon, params: Value) -> Result<Value, Failure> {
    let asked: Asked = serde_json::from_value(params)?;
    let agent = match crate::agents::find(daemon, &asked.agent) {
        Ok(agent) => agent,
        // A bot by its name, as the `bot.*` methods take it.
        Err(missing) => match crate::bots::find(daemon, &asked.agent) {
            Ok(bot) => crate::agents::find(daemon, &bot.id)?,
            Err(_) => return Err(missing),
        },
    };
    let last = asked.last.unwrap_or(LAST).clamp(1, MOST);
    let before = asked.before.unwrap_or(u64::MAX);
    let mut read = READ;
    let (mut messages, mut more) = loop {
        let mut events =
            daemon.read(|store| store.conversation_events_before(&agent.id, before, read + 1))?;
        let whole = events.len() <= read;
        if !whole {
            events.remove(0);
        }
        let mut messages = messages_of(daemon, &agent, events)?;
        let start = start_of(&messages, last);
        // The first message of events that are not all of them may have begun before them.
        if whole || start > 0 {
            break (messages.split_off(start), start > 0);
        }
        read *= 2;
    };
    let seqs: Vec<Value> = messages.iter().map(|m| m["seq"].clone()).collect();
    if crate::fits::fit(&mut messages, 0, crate::fits::Keep::Last) {
        more = true;
        // Those of the event the cut fell in go together, so that `before` finds them all.
        let cut = &seqs[seqs.len() - messages.len() - 1];
        if messages.iter().any(|m| m["seq"] != *cut) {
            messages.retain(|m| m["seq"] != *cut);
        }
    }
    Ok(json!({"agent": agent.id, "messages": messages, "more": more}))
}

/// Where the last `last` messages start. One event may hold several (a prompt of two deliveries):
/// they are never in two pages, since a page is asked for by an event's number.
fn start_of(messages: &[Value], last: usize) -> usize {
    let mut start = messages.len().saturating_sub(last);
    while start > 0 && messages[start - 1]["seq"] == messages[start]["seq"] {
        start -= 1;
    }
    start
}

/// The messages `events` hold, as the window's page of the agent shows them.
fn messages_of(
    daemon: &Daemon,
    agent: &Agent,
    events: Vec<Event>,
) -> flottille_core::Result<Vec<Value>> {
    let mut conversation = Conversation::new(crate::tree::named(agent), agent.parent.clone());
    if crate::bots::is_bot(daemon, &agent.id) {
        conversation.set_bot();
    }
    let first = events.first().map_or(0, |event| event.seq);
    let mut asks = Vec::new();
    for name in ["agent.asked", "agent.answered"] {
        asks.extend(
            daemon.read(|store| store.agent_events_named_before(&agent.id, name, first, ASKS))?,
        );
    }
    asks.sort_by_key(|event| event.seq);
    for event in asks.iter().chain(&events) {
        if !crate::compaction::is_quiet(event) {
            conversation.apply(event);
        }
    }
    let launcher = launcher(daemon, agent);
    Ok((0..conversation.blocks().len())
        .filter(|&at| conversation.seq_of(at) >= first && !conversation.is_work(at))
        .filter_map(|at| message(&conversation, at, &launcher))
        .collect())
}

/// The agent whose words the first message of this one is, when it is not the user's: its name,
/// and its id when known.
fn launcher(daemon: &Daemon, agent: &Agent) -> (String, Option<String>) {
    let id = agent
        .parent
        .as_ref()
        .or(agent.launched_by.as_ref())
        .or(agent.detached_from.as_ref());
    let Some(id) = id else {
        return ("an agent".into(), None);
    };
    let title = || {
        let agent = daemon.read(|store| store.agent(id)).ok().flatten()?;
        agent.title
    };
    let name = crate::bot_sessions::bot_named(daemon, id)
        .or_else(title)
        .unwrap_or_else(|| format!("agent {id}"));
    (name, Some(id.clone()))
}

/// The row `at` as a message, when it is one: what the user, the agent or another agent wrote to
/// this conversation, or a question to the user. Its steps, its thoughts, Flottille's lines and
/// cards, and what it wrote to another session are none.
fn message(
    conversation: &Conversation,
    at: usize,
    launcher: &(String, Option<String>),
) -> Option<Value> {
    let said = |from: &str, kind: &str, text: &str| {
        json!({
            "seq": conversation.seq_of(at),
            "at": conversation.at(at),
            "from": from,
            "kind": kind,
            "text": text,
        })
    };
    let message = match &conversation.blocks()[at] {
        Block::Message {
            from,
            text,
            images,
            commands,
            quotes,
        } => {
            let mut message = match from == USER {
                true => said("user", "message", text),
                false => {
                    let (name, id) = launcher;
                    let mut message = said(name, "message", text);
                    if let Some(id) = id {
                        message["agent"] = id.as_str().into();
                    }
                    message
                }
            };
            if !images.is_empty() {
                message["images"] = json!(images);
            }
            if let Some(commands) = commands {
                message["commands"] = json!(commands.names);
            }
            if !quotes.is_empty() {
                message["quotes"] = json!(quotes);
            }
            message
        }
        Block::Relayed {
            peer,
            agent,
            sent: false,
            text,
        } => {
            let mut message = said(peer, "message", text);
            if let Some(agent) = agent {
                message["agent"] = agent.as_str().into();
            }
            message
        }
        Block::Text { text } => said("agent", "message", text),
        Block::Question {
            text, questions, ..
        } => {
            let mut message = said("agent", "question", text);
            message["questions"] = json!(questions);
            message
        }
        Block::GivenAnswers {
            seq,
            questions,
            answers,
            ..
        } => {
            let mut message = said("user", "answer", &question::message(questions, answers));
            message["asked"] = (*seq).into();
            message
        }
        _ => return None,
    };
    // A picture sent alone has no words, and is a message all the same.
    let empty = message["text"]
        .as_str()
        .is_none_or(|text| text.trim().is_empty());
    (!empty || message["images"].is_array()).then_some(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(seq: u64, name: &str, data: Value) -> Event {
        Event {
            seq,
            at: seq * 10,
            name: name.to_owned(),
            data,
        }
    }

    #[test]
    fn what_another_agent_wrote_to_a_session_is_from_that_agent() {
        let mut conversation = Conversation::new("agent a1".into(), None);
        for event in [
            event(
                1,
                "agent.prompted",
                json!({"text": "[flottille:launched]\nAda started this session for the user with \
                    this message:\n\nFix the export."}),
            ),
            event(
                2,
                "agent.prompted",
                json!({"text": "[flottille:session]\nthe session \"Docs\" (agent 0123456789ab) \
                    wrote to this session:\n\nThe page is up."}),
            ),
        ] {
            conversation.apply(&event);
        }
        let launcher = ("Ada".to_owned(), Some("b1".to_owned()));
        let messages: Vec<Value> = (0..conversation.blocks().len())
            .filter_map(|at| message(&conversation, at, &launcher))
            .collect();
        assert_eq!(
            messages,
            [
                json!({"seq": 1, "at": 10, "from": "Ada", "agent": "b1", "kind": "message",
                    "text": "Fix the export."}),
                json!({"seq": 2, "at": 20, "from": "Docs", "agent": "0123456789ab",
                    "kind": "message", "text": "The page is up."}),
            ]
        );
    }

    #[test]
    fn the_messages_of_one_event_are_never_in_two_pages() {
        let messages: Vec<Value> = [1, 2, 2, 3].map(|seq| json!({"seq": seq})).into();
        assert_eq!(start_of(&messages, 1), 3);
        assert_eq!(start_of(&messages, 2), 1);
        assert_eq!(start_of(&messages, 3), 1);
        assert_eq!(start_of(&messages, 9), 0);
        assert_eq!(start_of(&[], 9), 0);
    }
}
