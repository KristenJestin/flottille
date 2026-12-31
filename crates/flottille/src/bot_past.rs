//! What came to a bot, and what came of it (`docs/bots.md`, "What came to it"): `bot.past`. The
//! deliveries hold what told it, with its source and a short line, and the turn each went into; how
//! that turn ended is read from the turn's own events as it is asked, and kept nowhere.

use flottille_core::came::first_line;
use flottille_core::protocol::Event;
use flottille_core::store::now_ms;
use flottille_core::store::past::{Also, Asked, Told};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::projects::Failure;

/// How far back it is answered.
const KEPT_MS: u64 = 30 * 24 * 3_600_000;
/// The deliveries of a page, at most and when no number is asked.
const PAGE: usize = 50;
/// How far apart one thing is told to two agents, at most: a failed check's logs are read for one of
/// them, or a program's announcements wait for the hour's room of one of them.
const APART_MS: u64 = 3_600_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// Its id or its name; every bot of this machine when it is left out.
    bot: Option<String>,
    source: Option<Source>,
    since: Option<u64>,
    until: Option<u64>,
    /// The `next` of the page before.
    before: Option<String>,
    limit: Option<usize>,
}

/// A source as an answer gives it, less what is not said.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    kind: String,
    project: Option<String>,
    name: Option<String>,
    what: Option<String>,
}

pub(crate) fn answer(daemon: &Daemon, params: Value) -> Result<Value, Failure> {
    let params: Params = serde_json::from_value(params)?;
    let bot = params.bot.map(|bot| crate::bots::find(daemon, &bot));
    let bot = bot.transpose()?.map(|bot| bot.id);
    let before = params.before.map(|before| {
        let (at, row) = before.split_once('-')?;
        Some((at.parse().ok()?, row.parse().ok()?))
    });
    if before == Some(None) {
        return Err(Failure::new(
            "invalid-params",
            "before is the `next` of an answer",
        ));
    }
    let (kind, project, name, what) = match params.source {
        Some(source) => (Some(source.kind), source.project, source.name, source.what),
        None => Default::default(),
    };
    let asked = Asked {
        bot,
        kind,
        project,
        name,
        what,
        since: params
            .since
            .unwrap_or(0)
            .max(now_ms().saturating_sub(KEPT_MS)),
        until: params.until.unwrap_or(u64::MAX),
        before: before.flatten(),
    };
    let limit = params.limit.unwrap_or(PAGE).clamp(1, PAGE);
    let mut told = daemon.read(|store| store.past(&asked, limit + 1))?;
    let more = told.len() > limit;
    told.truncate(limit);
    let next = told.last().filter(|_| more);
    let next = next.map(|last| format!("{}-{}", last.at, last.row));
    let past = told
        .iter()
        .map(|told| shown(daemon, told))
        .collect::<Result<Vec<Value>, Failure>>()?;
    Ok(json!({"past": past, "next": next}))
}

fn shown(daemon: &Daemon, told: &Told) -> Result<Value, Failure> {
    let things: Vec<Value> = match &told.text {
        // Of before its source was kept: nothing of it is guessed.
        Some(text) => vec![json!({"source": null, "line": first_line(text), "told_to": null})],
        None => {
            let (from, to) = (told.at.saturating_sub(APART_MS), told.at + APART_MS);
            let also = daemon.read(|store| store.told_between(from, to))?;
            told.came
                .iter()
                .map(|came| {
                    let mut to: Vec<&Also> = also
                        .iter()
                        .filter(|also| also.came.contains(came))
                        .collect();
                    to.sort_by(|a, b| (&a.name, &a.agent).cmp(&(&b.name, &b.agent)));
                    to.dedup_by(|a, b| a.agent == b.agent);
                    let to: Vec<Value> = to
                        .iter()
                        .map(|also| json!({"agent": also.agent, "name": also.name}))
                        .collect();
                    json!({"source": came.source, "line": came.line, "told_to": to})
                })
                .collect()
        }
    };
    let turn = turn_of(daemon, &told.agent, told.turn)?;
    Ok(
        json!({"id": told.id, "bot": told.agent, "kind": told.kind, "at": told.at,
        "read_at": told.read_at, "things": things, "turn": turn}),
    )
}

/// The turn of `agent` that the event `began` started, as [`turn`] says it; `null` before there is one.
pub(crate) fn turn_of(daemon: &Daemon, agent: &str, began: Option<u64>) -> Result<Value, Failure> {
    let Some(began) = began else {
        return Ok(Value::Null);
    };
    let events = daemon.read(|store| store.turn_events(agent, began))?;
    Ok(turn(&events))
}

/// The turn whose events are `events`, the first the one that began it: when it ran, and what it
/// did, each as `docs/protocol.md` ("What the daemon says in a sentence") has it, always in this order: it
/// wrote to the user, it moved a date, it started a session, it had nothing to say, it failed. While
/// it runs, what it did so far.
fn turn(events: &[Event]) -> Value {
    let Some(began) = events.first() else {
        return Value::Null;
    };
    // What comes after its end is of no turn: the end itself, or what stopped its agent.
    let end = events.iter().position(|event| {
        matches!(
            event.name.as_str(),
            "agent.turn_ended" | "agent.released" | "agent.failed" | "agent.ended"
        )
    });
    let of_it = &events[..end.unwrap_or(events.len())];
    let said = |code: &str, says: &str| json!({"code": code, "says": says});
    let mut did = Vec::new();
    if of_it.iter().any(wrote) {
        did.push(said("wrote", "Wrote to you"));
    }
    if of_it.iter().any(moved_a_date) {
        did.push(said("moved_date", "Moved a date of its own"));
    }
    if of_it.iter().any(started_a_session) {
        did.push(said("started_session", "Started a session"));
    }
    let end = end.map(|end| &events[end]);
    if let Some((why, message)) = end.and_then(|end| failed(of_it, end)) {
        let mut failed = said("failed", why_said(why));
        failed["why"] = json!(why);
        failed["message"] = json!(message);
        did.push(failed);
    } else if end.is_some() && did.is_empty() {
        did.push(said("nothing", "Had nothing to say"));
    }
    json!({"id": began.seq, "began_at": began.at, "ended_at": end.map(|end| end.at), "did": did})
}

/// Whether it told the user something, or asked them.
fn wrote(event: &Event) -> bool {
    event.name == "agent.told" || (event.name == "agent.asked" && event.data["to"] == "user")
}

/// Whether the call `event` of `tool` was done.
fn done(event: &Event, tool: &str) -> bool {
    event.name == "agent.tool_served" && event.data["tool"] == tool && event.data["outcome"] == "ok"
}

/// Whether it set, moved or dropped a date of its own: with no argument, `wake` only lists them.
fn moved_a_date(event: &Event) -> bool {
    let asked = &event.data["arguments"];
    done(event, "wake")
        && ["minutes", "at", "why", "cancel"]
            .iter()
            .any(|key| !asked[key].is_null() && asked[key] != false)
}

fn started_a_session(event: &Event) -> bool {
    done(event, "agent_launch") && crate::tree::starts_session(&event.data["arguments"])
}

/// Why the turn that did `did` and ended with `end` failed, with the words of the provider or of the
/// daemon when it has some; `None` for one that ended well.
fn failed<'a>(did: &'a [Event], end: &'a Event) -> Option<(&'a str, Option<&'a str>)> {
    // A replay of the conversation says again what an earlier turn met.
    let met = |name: &str| {
        did.iter()
            .rfind(|event| event.name == name && event.data["replay"] != true)
            .map(|event| event.data["message"].as_str())
    };
    if let Some(message) = met("agent.provider_limit") {
        return Some(("limit", message));
    }
    if let Some(message) = met("agent.provider_error") {
        return Some(("error", message));
    }
    let reason = end.data["reason"].as_str();
    match (end.name.as_str(), end.data["stop_reason"].as_str()) {
        ("agent.turn_ended", Some("end_turn")) => None,
        // Its process died, and Flottille was there to see it.
        ("agent.turn_ended", Some("interrupted")) => Some(("died", None)),
        ("agent.turn_ended", Some("failed") | None) => Some(("error", None)),
        ("agent.turn_ended", Some(why)) => Some((why, None)),
        // The daemon that ran it was gone: the machine stopped, or Flottille did.
        ("agent.released", _) if reason == Some("restart") => Some(("stopped", None)),
        ("agent.ended", _) => Some(("cancelled", reason)),
        _ => Some(("error", reason)),
    }
}

fn why_said(why: &str) -> &'static str {
    match why {
        "limit" => "Not answered: its account was at its limit",
        "stopped" => "Cut: Flottille stopped",
        "died" => "Cut: its program stopped",
        "cancelled" => "Cut before its end",
        _ => "Failed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The codes of a turn begun, then of these events, each with why when it failed.
    fn did(events: &[(&str, Value)]) -> Vec<String> {
        let began = ("agent.prompted", json!({}));
        let events: Vec<Event> = std::iter::once(&began)
            .chain(events)
            .enumerate()
            .map(|(seq, (name, data))| Event {
                seq: seq as u64 + 1,
                at: 1,
                name: (*name).to_owned(),
                data: data.clone(),
            })
            .collect();
        turn(&events)["did"]
            .as_array()
            .unwrap()
            .iter()
            .map(|did| match did["why"].as_str() {
                Some(why) => format!("failed: {why}"),
                None => did["code"].as_str().unwrap().to_owned(),
            })
            .collect()
    }

    fn call(tool: &str, outcome: &str, arguments: Value) -> (&'static str, Value) {
        let data = json!({"tool": tool, "outcome": outcome, "arguments": arguments});
        ("agent.tool_served", data)
    }

    fn ended(stop_reason: &str) -> (&'static str, Value) {
        ("agent.turn_ended", json!({"stop_reason": stop_reason}))
    }

    #[test]
    fn a_turn_says_all_it_did_in_one_order_and_why_it_failed() {
        let told = || ("agent.told", json!({"text": "Done."}));
        let dated = || call("wake", "ok", json!({"minutes": 5, "why": "look"}));
        let launched = || call("agent_launch", "ok", json!({"kind": "led"}));
        let limit = || {
            let data = json!({"message": "at its limit", "replay": false});
            ("agent.provider_limit", data)
        };
        for (events, expected) in [
            (
                vec![launched(), dated(), told(), ended("end_turn")],
                &["wrote", "moved_date", "started_session"][..],
            ),
            // It asked them; a question to its pilot is none of theirs.
            (
                vec![("agent.asked", json!({"to": "user"})), ended("end_turn")],
                &["wrote"],
            ),
            (
                vec![("agent.asked", json!({"to": "pilot"})), ended("end_turn")],
                &["nothing"],
            ),
            // It listed its dates, was refused one, and started a helper of its own.
            (
                vec![
                    call("wake", "ok", json!({})),
                    call("wake", "refused", json!({"minutes": 5})),
                    call("agent_launch", "ok", json!({"kind": "child"})),
                    ended("end_turn"),
                ],
                &["nothing"],
            ),
            // The provider refused it: the program ends its turn as any other.
            (vec![limit(), ended("end_turn")], &["failed: limit"]),
            (
                vec![told(), limit(), ended("end_turn")],
                &["wrote", "failed: limit"],
            ),
            (
                vec![
                    ("agent.provider_error", json!({"message": "refused"})),
                    ended("end_turn"),
                ],
                &["failed: error"],
            ),
            (vec![ended("interrupted")], &["failed: died"]),
            (vec![ended("cancelled")], &["failed: cancelled"]),
            (vec![ended("max_tokens")], &["failed: max_tokens"]),
            (
                vec![("agent.released", json!({"reason": "restart"}))],
                &["failed: stopped"],
            ),
            // What comes after its end is not of it.
            (vec![ended("end_turn"), told()], &["nothing"]),
            // It runs still.
            (vec![told()], &["wrote"]),
            (vec![], &[]),
        ] {
            assert_eq!(did(&events), expected, "{events:?}");
        }
    }
}
