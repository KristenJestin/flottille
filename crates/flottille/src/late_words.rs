//! What an agent says with `report` or `ask`, or as its handoff, while its place does not answer (#2536;
//! `docs/tools.md`, "Words said from a place that does not answer"). The secrets of the place, its
//! `.env` files, cannot be read then, and its words may hold one: whom they are for is told at once
//! that something came and why its words wait, never the words themselves. These follow, masked,
//! once the place answers: an event of their own, which names the first one ([`WORDS_OF`]), and a
//! delivery of their own.
//!
//! Until then they are in memory alone, kept nowhere: a daemon that stops loses them, and the first
//! telling says so. A place that does not answer in a day, or that is removed, loses them too, and
//! that is told when it happens.

use std::sync::Arc;
use std::time::Duration;

use flottille_core::agent::{Agent, AgentState, new_id};
use flottille_core::approval;
use flottille_core::protocol::Event;
use flottille_core::question::{Choice, Question};
use flottille_core::secrets;
use flottille_core::store::{AgentChange, Store};
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::mcp::{Grant, Outcome};
use crate::place::Place;
use crate::{deliveries, tree};

/// In an `agent.reported` or an `agent.asked` whose words wait: the mark its words name. `true` in a
/// report of 0.7.5-beta.54, which holds the words themselves (`subscriptions::reports_said`).
pub(crate) const UNREAD: &str = "unread";

/// In the event that says the words that waited: the mark of the one that said they did.
pub(crate) const WORDS_OF: &str = "words_of";

/// Stands for what a report waits for of a bot, while its words wait.
const HIDDEN_ACT: &str = "an act that cannot be shown yet";

/// What the agent that spoke is told beside where its words went.
const SAID_LATER: &str = " Its words wait until your place answers: its secrets cannot be read to \
     mask them before.";

/// How many of the last reports or questions of an agent are looked at.
const LOOKED_AT: usize = 200;

/// How long a place is waited for before the words said there are dropped.
fn longest() -> Duration {
    crate::test_time::tuned("FLOTTILLE_TEST_WORDS_MS", Duration::from_secs(24 * 3600))
}

/// The values that mask what `grant`'s agent says now, or why they cannot be read, both read as its
/// call arrived (`mcp::Masks::to_play`).
pub(crate) fn known(grant: &Grant) -> Result<Vec<String>, String> {
    crate::mcp::secrets_of(&grant.place)
}

pub(crate) fn mask_with(text: &str, values: &[String]) -> String {
    secrets::mask_also(text, &std::env::vars_os().collect(), values)
}

/// `questions` masked of `values`, the secrets of the place they are asked from.
pub(crate) fn questions_masked(questions: Vec<Question>, values: &[String]) -> Vec<Question> {
    let mask = |text: &str| mask_with(text, values);
    questions
        .into_iter()
        .map(|asked| Question {
            question: mask(&asked.question),
            options: asked
                .options
                .into_iter()
                .map(|option| Choice {
                    label: mask(option.label.trim()),
                    description: option.description.map(|said| mask(&said)),
                })
                .collect(),
            multiple: asked.multiple,
        })
        .collect()
}

/// The place words were said from: the one that masks them, wherever its agent is moved since.
struct SaidFrom {
    place: Place,
    /// Its workspace, by its number and when it was made: another made since under its name is not
    /// it. None for a main checkout, or one gone already.
    workspace: Option<(i64, u64)>,
}

impl SaidFrom {
    fn of(daemon: &Daemon, place: &Place) -> SaidFrom {
        SaidFrom {
            place: place.clone(),
            workspace: workspace_of(daemon, place).ok().flatten(),
        }
    }

    /// Whether it is no more: its workspace was removed.
    fn is_gone(&self, daemon: &Daemon) -> bool {
        self.place.workspace.is_some()
            && workspace_of(daemon, &self.place)
                .is_ok_and(|now| now.is_none() || now != self.workspace)
    }

    /// Whether it stands whole: a removal under way may have taken its secret files already.
    fn stands(&self, daemon: &Daemon) -> bool {
        let Some((id, _)) = self.workspace else {
            return self.place.workspace.is_none();
        };
        !daemon.removing_workspaces.lock().unwrap().contains(&id)
            && workspace_of(daemon, &self.place).is_ok_and(|now| now == self.workspace)
    }

    /// Its secrets, once it answers: or why they never come.
    async fn came_back(&self, daemon: &Daemon) -> Result<Vec<String>, &'static str> {
        let read = async {
            loop {
                if self.is_gone(daemon) {
                    return Err("its place was removed before its secrets could be read");
                }
                crate::git::held::again(&self.place.root).await;
                if let Ok(values) = self.place.secrets_there().await
                    && self.stands(daemon)
                {
                    return Ok(values);
                }
                // A file of its secrets may be what does not answer, its folder there.
                tokio::time::sleep(crate::git::held::before_again()).await;
            }
        };
        let read = tokio::time::timeout(longest(), read).await;
        read.unwrap_or(Err("its place did not answer for a day"))
    }
}

/// The number of the workspace `place` is, and when it was made.
fn workspace_of(daemon: &Daemon, place: &Place) -> flottille_core::Result<Option<(i64, u64)>> {
    let Some(name) = &place.workspace else {
        return Ok(None);
    };
    let found = daemon.read(|store| store.workspace(&place.project, name))?;
    Ok(found.map(|workspace| (workspace.id, workspace.created_at)))
}

fn notice(what: &str, why: &str, lost: &str) -> String {
    format!(
        "{what} cannot be shown yet, as the secrets of its place cannot be read ({why}). It comes \
         by itself once they can. Should Flottille stop before, its words are lost: {lost}."
    )
}

/// What is kept of a handoff meanwhile begins so.
const HANDOFF_WAITS: &str = "What it wrote cannot be shown yet";

/// What is kept of the handoff of a session whose place cannot be read, for `why`, until its words
/// come ([`handoff_comes`]).
pub(crate) fn handoff(why: &str) -> String {
    let lost = "its branch and its pull request alone say then where the work stands";
    notice("What it wrote", why, lost)
}

/// Whether `text`, kept of a handoff, says that its words wait ([`handoff`]).
pub(crate) fn handoff_waits(text: &str) -> bool {
    text.starts_with(HANDOFF_WAITS)
}

/// `tell` is given the handoff `words`, written in `place`, masked, once it answers: or why they are
/// lost.
pub(crate) fn handoff_comes(
    daemon: &Arc<Daemon>,
    place: &Place,
    words: String,
    tell: impl FnOnce(&Arc<Daemon>, Result<String, String>) + Send + 'static,
) {
    let from = SaidFrom::of(daemon, place);
    let daemon = daemon.clone();
    tokio::spawn(async move {
        let read = from.came_back(&daemon).await;
        let said = read
            .map(|values| mask_with(&words, &values))
            .map_err(|why| {
                format!("what it wrote can no longer be shown, and its words are lost: {why}")
            });
        tell(&daemon, said);
    });
}

/// How the words of a report of `agent` are had again once they are lost.
fn again(daemon: &Daemon, agent: &Agent) -> &'static str {
    match parented(daemon, agent) {
        true => "the agent ends with its report, so its work would have to be asked again",
        false => "the session would have to be asked to report again",
    }
}

/// Whether `agent` speaks to a parent, of this machine or of another.
fn parented(daemon: &Daemon, agent: &Agent) -> bool {
    agent.parent_here().is_some() || crate::across::remote_child(daemon, agent)
}

/// A report whose words wait.
pub(crate) struct Late {
    mark: String,
    text: String,
    waits_for: Option<String>,
}

/// The report `text` of `agent`, which `waits_for` an act of its bot, cannot be masked for `why`:
/// what its event says meanwhile, and its words, for [`report_comes`].
pub(crate) fn report(
    daemon: &Daemon,
    agent: &Agent,
    (text, waits_for): (&str, Option<&str>),
    why: &str,
) -> std::io::Result<(Value, Late)> {
    let mark = new_id()?;
    let said = notice("What it reports", why, again(daemon, agent));
    let mut said = json!({"agent": agent.id, "text": said, UNREAD: mark});
    if waits_for.is_some() {
        said["waits_for"] = HIDDEN_ACT.into();
    }
    let late = Late {
        mark,
        text: text.to_owned(),
        waits_for: waits_for.map(str::to_owned),
    };
    Ok((said, late))
}

/// What the agent is answered of a report or a question whose words wait.
pub(crate) fn said_later(done: Outcome) -> Outcome {
    match done {
        Outcome::Done(text) => Outcome::Done(text + SAID_LATER),
        other => other,
    }
}

/// The words of the report `late`, said by `agent` from `place`, are told once it answers.
pub(crate) fn report_comes(daemon: &Arc<Daemon>, agent: &Agent, place: &Place, late: Late) {
    let followed = match crate::across::remote_led(daemon, agent) {
        true => crate::across::followed(daemon, agent),
        false => tree::pilot_of(daemon, agent).is_some(),
    };
    let from = SaidFrom::of(daemon, place);
    let (daemon, id) = (daemon.clone(), agent.id.clone());
    tokio::spawn(async move {
        let read = from.came_back(&daemon).await;
        tell_report(&daemon, &id, &late, read, followed);
    });
}

/// Tells what became of the words of the report `late` of the agent `id`. A session that ended
/// meanwhile tells the agent that `followed` it.
fn tell_report(
    daemon: &Arc<Daemon>,
    id: &str,
    late: &Late,
    read: Result<Vec<String>, &str>,
    followed: bool,
) {
    let Ok(Some(agent)) = daemon.read(|store| store.agent(id)) else {
        return;
    };
    let (text, act) = match &read {
        Ok(values) => (
            mask_with(&late.text, values),
            late.waits_for.as_ref().map(|act| mask_with(act, values)),
        ),
        Err(why) => (
            format!(
                "What it reported can no longer be shown, and its words are lost: {why}; {}.",
                again(daemon, &agent)
            ),
            late.waits_for.as_ref().map(|_| HIDDEN_ACT.to_owned()),
        ),
    };
    let mut said = json!({"agent": id, "text": text, WORDS_OF: late.mark});
    if let Some(act) = act {
        said["waits_for"] = act.into();
    }
    let written = daemon.write(|store| {
        let event = Some(("agent.reported", said));
        let (_, event) = store.change_agent(id, AgentChange::default(), event)?;
        Ok(((), event))
    });
    if let Err(error) = written {
        // Whom it is for is told all the same.
        eprintln!("flottille daemon: agent {id}: the words of its report: {error}");
    }
    if parented(daemon, &agent) {
        let body = format!(
            "reported:\n\n{}\n\nThat is its report made while its place did not answer.",
            flottille_core::prompt::unforged(&text)
        );
        tree::tell_parent(daemon, &agent, "child-report", &body, approval::URGENT);
        return;
    }
    crate::subscriptions::report_came(daemon, &agent, &late.mark, followed);
}

/// `agent` asks `questions` from `place`, which cannot be masked for `why`: whom they are for is
/// told so, and gets them once it answers.
pub(crate) fn ask(
    daemon: &Arc<Daemon>,
    agent: &Agent,
    place: &Place,
    questions: Vec<Question>,
    routine: Option<Value>,
    why: &str,
) -> Result<Outcome, Outcome> {
    let mark = new_id().map_err(|error| Outcome::Failed(error.to_string()))?;
    let lost = "it would have to be told to ask again";
    let said = notice("What it asks", why, lost);
    let said = vec![Question {
        question: format!("{said} There is nothing to answer until then."),
        ..Question::default()
    }];
    let from = SaidFrom::of(daemon, place);
    let done = tree::put_question(daemon, agent, said, routine, (UNREAD, mark.as_str()), &[])?;
    let (daemon, id) = (daemon.clone(), agent.id.clone());
    tokio::spawn(async move {
        let read = from.came_back(&daemon).await;
        tell_question(&daemon, &id, &mark, questions, read);
    });
    Ok(said_later(done))
}

fn tell_question(
    daemon: &Arc<Daemon>,
    id: &str,
    mark: &str,
    questions: Vec<Question>,
    read: Result<Vec<String>, &str>,
) {
    let Ok(Some(agent)) = daemon.read(|store| store.agent(id)) else {
        return;
    };
    let asked = still_asked(daemon, &agent, mark);
    let Some(last) = asked.first() else {
        return;
    };
    let seqs: Vec<u64> = asked.iter().map(|event| event.seq).collect();
    let values = match read {
        Ok(values) => values,
        Err(why) => return never_shown(daemon, &agent, last, &seqs, why),
    };
    let questions = questions_masked(questions, &values);
    let routine = Some(last.data["routine"].clone()).filter(Value::is_object);
    let put = tree::put_question(daemon, &agent, questions, routine, (WORDS_OF, mark), &seqs);
    if let Err(outcome) = put {
        let why = match outcome {
            Outcome::Failed(why) => why,
            other => other.word().to_owned(),
        };
        eprintln!("flottille daemon: agent {id}: the words of its question: {why}");
        return;
    }
    // As it is now that it asked: a reply to the notice had it wait no more. The end of a turn under
    // way tells its lead.
    if let Ok(Some(agent)) = daemon.read(|store| store.agent(id))
        && agent.state != AgentState::Working
    {
        crate::subscriptions::question_came(daemon, &agent);
    }
}

/// The question of `agent` whose words waited, `last` being the last ask that said so and `seqs` all
/// of them, is lost for `why`: those asks are closed, and whom it was for is told, as is the agent,
/// which alone can ask it again.
fn never_shown(daemon: &Arc<Daemon>, agent: &Agent, last: &Event, seqs: &[u64], why: &str) {
    let closed = daemon.write_all(|store| {
        let mut events = Vec::new();
        for seq in seqs {
            events.extend(tree::closed(store, &agent.id, *seq, "lost")?);
        }
        Ok(((), events))
    });
    if let Err(error) = closed {
        eprintln!(
            "flottille daemon: agent {}: its question: {error}",
            agent.id
        );
    }
    // Another it asked may wait still.
    let left = match parented(daemon, agent) {
        true => daemon
            .read(|store| store.last_agent_events(&agent.id, "agent.asked", 1))
            .is_ok_and(|asked| asked.first().is_some_and(|asked| asked.seq != last.seq)),
        false => ["user", "pilot"].into_iter().any(|to| {
            tree::unanswered_to(daemon, &agent.id, to).is_ok_and(|open| !open.is_empty())
        }),
    };
    if !left {
        let change = AgentChange {
            waiting_on_answer: Some(false),
            ..AgentChange::default()
        };
        let _ = daemon.write(|store| Ok(((), store.change_agent(&agent.id, change, None)?.1)));
    }
    let lost = format!("its question is lost: {why}. It was told to ask it again if it needs it.");
    match last.data["to"].as_str() {
        _ if parented(daemon, agent) => tree::tell_parent(
            daemon,
            agent,
            "child-question",
            &format!("asked something that can no longer be shown, and {lost}"),
            approval::BETWEEN_TURNS,
        ),
        Some("pilot") => crate::subscriptions::wake_pilots(
            daemon,
            agent,
            "asked you something that can no longer be shown.",
            &format!("What it asked: {lost}"),
        ),
        // The user's card is closed.
        _ => {}
    }
    deliveries::deliver(
        daemon,
        &agent.id,
        "reminder",
        None,
        &format!(
            "A question you asked while your place did not answer was never shown, and is lost: \
             {why}. Ask it again if you still need its answer."
        ),
        approval::BETWEEN_TURNS,
    );
}

/// The asks of `agent` that say the words `mark` wait, the last first: the one it made, and the one
/// made of it when it moved from its lead to the user. Whatever was written to it since: a reply to
/// one of them is no answer to a question nobody has read. None once the agent ended, went on without
/// its questions (a session replaced), or said itself that it was answered.
fn still_asked(daemon: &Daemon, agent: &Agent, mark: &str) -> Vec<Event> {
    if agent.state.is_final() {
        return Vec::new();
    }
    let asked = daemon.read(|store| {
        let since = store.questions_closed_at(&agent.id)?;
        let said = store.asks_said_answered(&agent.id)?;
        let mut asked = store.last_agent_events(&agent.id, "agent.asked", LOOKED_AT)?;
        asked.retain(|event| event.seq > since && event.data[UNREAD] == mark);
        if asked
            .iter()
            .any(|event| said.iter().any(|(seq, _)| *seq == event.seq))
        {
            asked.clear();
        }
        Ok(asked)
    });
    asked.unwrap_or_default()
}

/// The mark of the ask `seq` whose words wait, for what is made of it for someone else.
pub(crate) fn mark_of(daemon: &Daemon, seq: &Value) -> Value {
    seq.as_u64()
        .and_then(|seq| daemon.read(|store| store.event_numbered(seq)).ok()?)
        .map_or(Value::Null, |event| event.data[UNREAD].clone())
}

/// `reports` without those that said words wait, once one after them said what became of these.
pub(crate) fn without_shown(reports: &mut Vec<Event>) {
    let shown: Vec<String> = reports
        .iter()
        .filter_map(|event| Some(event.data[WORDS_OF].as_str()?.to_owned()))
        .collect();
    reports.retain(|event| {
        event.data[UNREAD]
            .as_str()
            .is_none_or(|mark| !shown.iter().any(|of| of == mark))
    });
}

/// When `report`, one of `reports`, was made: the number of its event, or, for one whose words waited,
/// of the event that said they did.
fn made_at(report: &Event, reports: &[Event]) -> u64 {
    let Some(mark) = report.data[WORDS_OF].as_str() else {
        return report.seq;
    };
    reports
        .iter()
        .filter(|notice| notice.data[UNREAD] == mark)
        .map(|notice| notice.seq)
        .min()
        .unwrap_or(report.seq)
}

/// The last report `agent` made, and when, by the number of an event ([`made_at`]): words that waited
/// are not its last report for having come last.
pub(crate) fn last_report(
    store: &Store,
    agent: &str,
) -> flottille_core::Result<Option<(u64, Event)>> {
    let last = store.last_agent_events(agent, "agent.reported", 1)?;
    let waited = |event: &Event| event.data[WORDS_OF].is_string();
    let reports = match last.first().is_some_and(waited) {
        true => store.last_agent_events(agent, "agent.reported", LOOKED_AT)?,
        false => last,
    };
    let last = reports
        .iter()
        .map(|report| (made_at(report, &reports), report))
        .max_by_key(|(made, report)| (*made, report.seq));
    Ok(last.map(|(made, report)| (made, report.clone())))
}

/// Whether `report`, an `agent.reported`, says words that waited while its agent reported again: that
/// one is its last report still.
pub(crate) fn overtaken(store: &Store, report: &Event) -> bool {
    if !report.data[WORDS_OF].is_string() {
        return false;
    }
    let agent = report.data["agent"].as_str().unwrap_or_default();
    let reports = store
        .last_agent_events(agent, "agent.reported", LOOKED_AT)
        .unwrap_or_default();
    let made = made_at(report, &reports);
    reports
        .iter()
        .any(|other| other.seq < report.seq && made_at(other, &reports) > made)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_kept_of_a_handoff_that_waits_is_known_for_it() {
        assert!(handoff_waits(&handoff("work/app does not answer")));
        assert!(!handoff_waits("Done: the form."));
    }

    fn report(seq: u64, data: Value) -> Event {
        Event {
            seq,
            at: seq,
            name: "agent.reported".into(),
            data,
        }
    }

    #[test]
    fn words_that_waited_are_of_when_they_were_said() {
        let waits = report(3, json!({"text": "It waits.", UNREAD: "a"}));
        let newer = report(5, json!({"text": "Merged."}));
        let words = report(9, json!({"text": "Pushed.", WORDS_OF: "a"}));
        let mut reports = vec![words, newer, waits];

        assert_eq!(made_at(&reports[0], &reports), 3);
        assert_eq!(made_at(&reports[1], &reports), 5);
        without_shown(&mut reports);
        let left: Vec<u64> = reports.iter().map(|report| report.seq).collect();
        assert_eq!(left, [9, 5]);
    }

    #[test]
    fn a_newer_report_stays_the_last_when_older_words_come() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("flottille.db")).unwrap();
        let agent = crate::daemon::tests::an_agent("p");
        store
            .create_agent(&agent, ("agent.created", json!({})))
            .unwrap();
        let mut say = |data: Value| {
            store
                .append_agent_event("p", "agent.reported", data, false)
                .unwrap()
        };
        say(json!({"agent": "p", "text": "It waits.", UNREAD: "a"}));
        let newer = say(json!({"agent": "p", "text": "Merged.", "waits_for": "merge #12"}));
        let late = say(json!({"agent": "p", "text": "Pushed.", WORDS_OF: "a"}));

        let (made, last) = last_report(&store, "p").unwrap().unwrap();
        assert_eq!((made, last.seq), (newer.seq, newer.seq));
        assert!(overtaken(&store, &late));
        assert!(!overtaken(&store, &newer));
    }
}
