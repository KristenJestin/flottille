//! What an agent says with `report` or `ask` while its place does not answer (#2536;
//! `docs/tools.md`, "Words said from a place that does not answer"). The secrets of the place, its
//! `.env` files, cannot be read then, and its words may hold one: whom they are for is told at once
//! that something came and why its words wait, never the words themselves. These follow, masked,
//! once the place answers: an event of their own, which names the first one ([`WORDS_OF`]), and a
//! delivery of their own.
//!
//! The words of a report are kept meanwhile where only [`tell_report`] reads them: a child ends with
//! its report, and nobody could say it again. Those of a question are in memory alone: the agent
//! that asked is there to ask again.

use std::sync::Arc;
use std::time::Duration;

use flottille_core::agent::{Agent, AgentState, new_id};
use flottille_core::approval;
use flottille_core::protocol::Event;
use flottille_core::question::{Choice, Question};
use flottille_core::secrets;
use flottille_core::store::AgentChange;
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::mcp::{Grant, Outcome};
use crate::{deliveries, tree};

/// In an `agent.reported` or an `agent.asked` whose words wait: the mark its words name.
pub(crate) const UNREAD: &str = "unread";

/// In the event that says the words that waited: the mark of the one that said they did.
pub(crate) const WORDS_OF: &str = "words_of";

/// Stands for what a report waits for of a bot, while its words wait.
const HIDDEN_ACT: &str = "an act that cannot be shown yet";

/// What the agent that spoke is told beside where its words went.
const SAID_LATER: &str = " Its words wait until your place answers: its secrets cannot be read to \
     mask them before.";

/// How long a place is waited for before its words are said not to come by themselves any more.
fn longest() -> Duration {
    crate::test_time::tuned("FLOTTILLE_TEST_WORDS_MS", Duration::from_secs(24 * 3600))
}

/// Why what `grant`'s agent says now cannot be masked, its place not answering; `None` when it can.
pub(crate) fn silent(grant: &Grant) -> Option<String> {
    crate::mcp::secrets_of(&grant.place).err()
}

fn notice(what: &str, why: &str, source: &str) -> String {
    format!(
        "{what} cannot be shown yet, as the secrets of its place cannot be read ({why}). It comes \
         by itself once they can. Should Flottille stop before, {source}."
    )
}

/// The call that reads the words of a report of `agent` where they are kept, or how the user has
/// them.
fn source(daemon: &Daemon, agent: &Agent) -> String {
    let id = &agent.id;
    if crate::bots::is_bot_child(daemon, agent) {
        return format!("session_read {{\"session\": \"{id}\"}} reads it then");
    }
    if parented(daemon, agent) {
        return format!(
            "agent_status {{\"agent_id\": \"{id}\", \"action\": \"conversation\"}} reads it then"
        );
    }
    match agent.led {
        true => format!("session_read {{\"session\": \"{id}\"}} reads it then"),
        false => "write to the session to have it said again".to_owned(),
    }
}

/// Whether `agent` speaks to a parent, of this machine or of another.
fn parented(daemon: &Daemon, agent: &Agent) -> bool {
    agent.parent_here().is_some() || crate::across::remote_child(daemon, agent)
}

/// The report of `agent` whose `words` cannot be masked for `why`: they are kept, and this is what
/// its event says meanwhile, with the mark that names them.
pub(crate) fn report_kept(
    daemon: &Daemon,
    agent: &Agent,
    words: &Value,
    why: &str,
) -> Result<(Value, String), String> {
    let mark = new_id().map_err(|error| error.to_string())?;
    daemon
        .read(|store| store.keep_result(&mark, &agent.id, "report", &words.to_string()))
        .map_err(|error| error.to_string())?;
    let text = notice("What it reports", why, &source(daemon, agent));
    let mut said = json!({"agent": agent.id, "text": text, UNREAD: mark});
    if words["waits_for"].is_string() {
        said["waits_for"] = HIDDEN_ACT.into();
    }
    Ok((said, mark))
}

/// What the agent is answered of a report or a question whose words wait.
pub(crate) fn said_later(done: Outcome) -> Outcome {
    match done {
        Outcome::Done(text) => Outcome::Done(text + SAID_LATER),
        other => other,
    }
}

/// The words of the report `mark` of `agent` are told once its place answers.
pub(crate) fn report_comes(daemon: &Arc<Daemon>, agent: &Agent, mark: String) {
    let followed = match crate::across::remote_led(daemon, agent) {
        true => crate::across::followed(daemon, agent),
        false => tree::pilot_of(daemon, agent).is_some(),
    };
    let (daemon, id) = (daemon.clone(), agent.id.clone());
    tokio::spawn(async move {
        let read = came_back(&daemon, &id).await;
        tell_report(&daemon, &id, &mark, &read, followed);
    });
}

/// What waiting for a place came to.
enum Read {
    /// It answers: the values of its secret files.
    Values(Vec<String>),
    /// It is no more: they cannot be read any more.
    Gone,
    /// It still does not answer, [`longest`] after.
    Silent,
}

/// The secrets of the place of the agent `id`, which did not answer, once it does.
async fn came_back(daemon: &Daemon, id: &str) -> Read {
    let read = async {
        loop {
            if is_gone(daemon, id) {
                return Read::Gone;
            }
            if let Some(place) = place_of(daemon, id) {
                crate::git::held::again(&place.root).await;
                if let Ok(values) = place.secrets_there().await {
                    return Read::Values(values);
                }
            }
            // A file of its secrets may be what does not answer, its folder there.
            tokio::time::sleep(crate::git::held::before_again()).await;
        }
    };
    tokio::time::timeout(longest(), read)
        .await
        .unwrap_or(Read::Silent)
}

/// Whether the workspace of the agent `id` was removed, or the agent itself.
fn is_gone(daemon: &Daemon, id: &str) -> bool {
    let gone = daemon.read(|store| {
        let Some(agent) = store.agent(id)? else {
            return Ok(true);
        };
        match &agent.workspace {
            Some(name) => Ok(store.workspace(&agent.project, name)?.is_none()),
            None => Ok(false),
        }
    });
    gone.unwrap_or(false)
}

fn place_of(daemon: &Daemon, id: &str) -> Option<crate::place::Place> {
    let agent = daemon.read(|store| store.agent(id)).ok()??;
    Some(crate::mcp::grant_of(daemon, &agent).ok()?.place)
}

fn mask_with(text: &str, values: &[String]) -> String {
    secrets::mask_also(text, &std::env::vars_os().collect(), values)
}

/// Tells what became of the words of the report `mark` of the agent `id`: once, whoever asks, as
/// they are taken from where they are kept. A session that ended meanwhile tells the agent that
/// `followed` it.
fn tell_report(daemon: &Arc<Daemon>, id: &str, mark: &str, read: &Read, followed: bool) {
    let Ok(Some(agent)) = daemon.read(|store| store.agent(id)) else {
        return;
    };
    let mut said = json!({"agent": id, WORDS_OF: mark});
    let text = match read {
        Read::Silent => {
            // Read meanwhile ([`settle`]): told already.
            if !matches!(
                daemon.read(|store| store.kept_result(mark, id)),
                Ok(Some(_))
            ) {
                return;
            }
            said[UNREAD] = mark.into();
            format!(
                "What it reported still cannot be shown: its place still does not answer, and is \
                 no longer waited for. Once it does, {}.",
                source(daemon, &agent)
            )
        }
        Read::Values(_) | Read::Gone => {
            let Ok(Some(kept)) = daemon.read(|store| store.take_result(mark, id)) else {
                return;
            };
            let words: Value = serde_json::from_str(&kept).unwrap_or_default();
            let act = words["waits_for"].as_str();
            match read {
                Read::Values(values) => {
                    if let Some(act) = act {
                        said["waits_for"] = mask_with(act, values).into();
                    }
                    mask_with(words["text"].as_str().unwrap_or_default(), values)
                }
                _ => {
                    if act.is_some() {
                        said["waits_for"] = HIDDEN_ACT.into();
                    }
                    "What it reported cannot be shown any more: its place was removed before its \
                     secrets could be read, so its words were dropped."
                        .to_owned()
                }
            }
        }
    };
    said["text"] = text.clone().into();
    let written = daemon.write(|store| {
        let event = Some(("agent.reported", said));
        let (_, event) = store.change_agent(id, AgentChange::default(), event)?;
        Ok(((), event))
    });
    if let Err(error) = written {
        eprintln!("flottille daemon: agent {id}: the words of its report: {error}");
        return;
    }
    if parented(daemon, &agent) {
        let body = format!(
            "reported:\n\n{}\n\nThat is what it reported while its place did not answer.",
            flottille_core::prompt::unforged(&text)
        );
        tree::tell_parent(daemon, &agent, "child-report", &body, approval::URGENT);
        return;
    }
    crate::subscriptions::report_came(daemon, &agent, mark, followed);
}

/// The words of the reports of the agent `id` that still wait, told now if its place answers: for
/// who reads its conversation, after a restart of the daemon above all, which waits for none.
pub(crate) async fn settle(daemon: &Arc<Daemon>, id: &str) {
    let mut reports = daemon
        .read(|store| store.last_agent_events(id, "agent.reported", 16))
        .unwrap_or_default();
    without_shown(&mut reports);
    reports.retain(|report| report.data[UNREAD].is_string());
    if reports.is_empty() {
        return;
    }
    let Some(place) = place_of(daemon, id) else {
        return;
    };
    let Ok(values) = place.secrets_there().await else {
        return;
    };
    let read = Read::Values(values);
    for report in reports.iter().rev() {
        let mark = report.data[UNREAD].as_str().unwrap_or_default();
        tell_report(daemon, id, mark, &read, false);
    }
}

/// `agent` asks `questions`, which cannot be masked for `why`: whom they are for is told so, and
/// gets them once its place answers, if the question still waits then.
pub(crate) fn ask(
    daemon: &Arc<Daemon>,
    agent: &Agent,
    questions: Vec<Question>,
    why: &str,
) -> Result<Outcome, Outcome> {
    let mark = new_id().map_err(|error| Outcome::Failed(error.to_string()))?;
    let source = "have it ask again";
    let said = vec![Question {
        question: notice("What it asks", why, source),
        ..Question::default()
    }];
    let done = tree::put_question(daemon, agent, said, (UNREAD, mark.as_str()), &[])?;
    let (daemon, id) = (daemon.clone(), agent.id.clone());
    tokio::spawn(async move {
        let read = came_back(&daemon, &id).await;
        tell_question(&daemon, &id, &mark, questions, &read);
    });
    Ok(said_later(done))
}

fn tell_question(
    daemon: &Arc<Daemon>,
    id: &str,
    mark: &str,
    questions: Vec<Question>,
    read: &Read,
) {
    let Ok(Some(agent)) = daemon.read(|store| store.agent(id)) else {
        return;
    };
    let open = still_open(daemon, &agent, mark);
    if open.is_empty() {
        return;
    }
    let Read::Values(values) = read else {
        // It alone still has its words.
        deliveries::deliver(
            daemon,
            id,
            "reminder",
            Some(format!("reminder-{id}-{mark}")),
            "A question you asked while your place did not answer was never shown: its secrets \
             could not be read to mask it, and it is no longer waited for. Ask it again if you \
             still need its answer.",
            approval::BETWEEN_TURNS,
        );
        return;
    };
    let mask = |text: &str| mask_with(text, values);
    let questions = questions
        .into_iter()
        .map(|asked| Question {
            question: mask(&asked.question),
            options: asked
                .options
                .into_iter()
                .map(|option| Choice {
                    label: mask(&option.label),
                    description: option.description.map(|said| mask(&said)),
                })
                .collect(),
            multiple: asked.multiple,
        })
        .collect();
    let put = tree::put_question(daemon, &agent, questions, (WORDS_OF, mark), &open);
    // The end of a turn under way tells its lead.
    if put.is_ok() && agent.state != AgentState::Working {
        crate::subscriptions::question_came(daemon, &agent);
    }
}

/// The asks of `agent` that say the words `mark` wait, when they still wait for their answer: the
/// one it made, and the one made of it when it moved from its lead to the user.
fn still_open(daemon: &Daemon, agent: &Agent, mark: &str) -> Vec<u64> {
    if agent.state.is_final() || !agent.waiting_on_answer {
        return Vec::new();
    }
    let mut asked: Vec<u64> = daemon
        .read(|store| store.last_agent_events(&agent.id, "agent.asked", 50))
        .unwrap_or_default()
        .iter()
        .filter(|event| event.data[UNREAD] == mark)
        .map(|event| event.seq)
        .collect();
    if !parented(daemon, agent) {
        let mut open = tree::waiting_for_the_user(daemon, &agent.id).unwrap_or_default();
        open.extend(tree::unanswered_to(daemon, &agent.id, "pilot").unwrap_or_default());
        asked.retain(|seq| open.iter().any(|question| question["seq"] == *seq));
    }
    asked
}

/// The mark of the ask `seq` whose words wait, for what is made of it for someone else.
pub(crate) fn mark_of(daemon: &Daemon, seq: &Value) -> Value {
    seq.as_u64()
        .and_then(|seq| daemon.read(|store| store.event_numbered(seq)).ok()?)
        .map_or(Value::Null, |event| event.data[UNREAD].clone())
}

/// `events` without those that said words wait, once an event after them said the words.
pub(crate) fn without_shown(events: &mut Vec<Event>) {
    let shown: Vec<(String, u64)> = events
        .iter()
        .filter_map(|event| Some((event.data[WORDS_OF].as_str()?.to_owned(), event.seq)))
        .collect();
    events.retain(|event| {
        event.data[UNREAD]
            .as_str()
            .is_none_or(|mark| !shown.iter().any(|(of, at)| of == mark && *at > event.seq))
    });
}
