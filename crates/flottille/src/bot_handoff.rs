//! A stopped task's handoff (#2077; `docs/bots.md`, "Its tasks"). A session its bot stops before
//! the work of its task is done does not end at once: it is given one more turn, capped in time,
//! to write a short handoff with `report` (what is done, what is left, the branch, the pull
//! request and its state, the traps met, the next step), kept on the task, not in the session.
//! What it waited for goes to the bot meanwhile, about that task (`subscriptions::hand_to_bot`).
//! The bot's next session for the task is a new one, given that handoff in its brief, never the
//! old one resumed. A session that cannot write it (killed, failed, out of time) leaves none, and
//! the task says so.
//!
//! Machines are one: the stop runs on the session's machine, through this code, whether the bot
//! is of that machine or stood in for there; the bot's call names the tasks the session serves
//! (`carried`). The session's machine keeps where its handoff stands in the session's own events,
//! and tells the bot's machine each step (`TOLD`) as a delivery to the bot, which a stand-in's
//! reaches on its machine; there, the handoff is kept on the task (`told`).
//!
//! One written in a place that does not answer waits as a report's words do (`late_words`): its task
//! keeps meanwhile that it does, and the words are told apart once they come (`words_told`).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use flottille_core::agent::{Agent, AgentState};
use flottille_core::approval;
use flottille_core::bot::{BotTask, HandoffState, TaskHandoff};
use flottille_core::store::{Store, now_ms};
use flottille_link::BotTaskRef;
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::mcp::Outcome;

/// The kind of the message that asks the session for its handoff.
pub const KIND: &str = "handoff";

/// The kind of what the session's machine tells the bot's of where the handoff stands.
pub const TOLD: &str = "handoff-told";

/// The kind of the words of a handoff that waited, given to a session that started without them.
const WORDS: &str = "handoff-words";

/// The longest handoff kept, in characters: about 500 tokens, a few lines of a brief. A longer one
/// is cut, said.
pub const CHARS: usize = 2_000;

/// How long the session has to write it, as long as a compaction's turn: past it, its turn is
/// cancelled and it leaves none.
const TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// The session's events that say where its handoff stands: asked, then written or given up.
const ASKED: &str = "agent.handoff_asked";
const ENDED: &str = "agent.handoff_ended";

/// [`TIMEOUT`], shortened by the tests.
fn timeout() -> Duration {
    std::env::var("FLOTTILLE_HANDOFF_TIMEOUT_MS")
        .ok()
        .and_then(|ms| ms.parse().ok())
        .map_or(TIMEOUT, Duration::from_millis)
}

/// The id of the message that asks `session` for its handoff: one per session, which ends with it.
fn delivery(session: &str) -> String {
    format!("{KIND}-{session}")
}

/// The tasks each stop named, by (stand-in, session).
type Carried = Vec<((String, String), Vec<BotTaskRef>)>;

/// The tasks a bot's stop of a session named, by the bot's stand-in and the session: what its
/// call carried (`carried_in`), read by the stop it plays.
static CARRIED: crate::locks::Lock<Carried> =
    crate::locks::Lock::named("HANDOFF_CARRIED", Vec::new());

/// The most stops of bots of other machines whose tasks are remembered.
const CARRIED_MOST: usize = 256;

/// The open tasks of the bot `bot` of this machine the session `session` serves: what its stop of
/// that session names, here or in its call to the session's machine.
pub fn carried(daemon: &Daemon, bot: &str, session: &str) -> Vec<BotTaskRef> {
    daemon
        .read(|store| store.bot_tasks(bot))
        .unwrap_or_default()
        .into_iter()
        .filter(|task| task.state.is_open() && task.sessions.iter().any(|id| id == session))
        .map(|task| BotTaskRef {
            id: task.id,
            title: task.title,
        })
        .collect()
}

/// A bot of another machine, stood in for here as `stand_in`, calls on `session` naming `tasks`.
pub fn carried_in(stand_in: &str, session: &str, tasks: &[BotTaskRef]) {
    let mut carried = CARRIED.lock().unwrap();
    let key = (stand_in.to_owned(), session.to_owned());
    carried.retain(|(each, _)| *each != key);
    if tasks.is_empty() {
        return;
    }
    if carried.len() >= CARRIED_MOST {
        carried.remove(0);
    }
    carried.push((key, tasks.to_vec()));
}

/// The open tasks of the bot `caller` (of this machine, or stood in for here) `session` serves.
fn served(daemon: &Daemon, caller: &str, session: &str) -> Vec<BotTaskRef> {
    if crate::bots::is_bot(daemon, caller) {
        return carried(daemon, caller, session);
    }
    CARRIED
        .lock()
        .unwrap()
        .iter()
        .find(|((stand_in, each), _)| stand_in == caller && each == session)
        .map(|(_, tasks)| tasks.clone())
        .unwrap_or_default()
}

/// The handoff asked of a session: the bot that asked it (its id here, a stand-in for one of
/// another machine), its name, the tasks it is for, when, and the event that says it.
struct Asked {
    pilot: String,
    bot: String,
    tasks: Vec<BotTaskRef>,
    at: u64,
    seq: u64,
}

fn last(daemon: &Daemon, session: &str, name: &str) -> Option<flottille_core::protocol::Event> {
    daemon
        .read(|store| store.last_agent_events(session, name, 1))
        .ok()?
        .into_iter()
        .next()
}

/// The handoff asked of `session`, if one was.
fn asked_of(daemon: &Daemon, session: &str) -> Option<Asked> {
    let event = last(daemon, session, ASKED)?;
    Some(Asked {
        pilot: event.data["pilot"].as_str()?.to_owned(),
        bot: event.data["bot"].as_str().unwrap_or_default().to_owned(),
        tasks: serde_json::from_value(event.data["tasks"].clone()).unwrap_or_default(),
        at: event.data["at"].as_u64().unwrap_or(event.at),
        seq: event.seq,
    })
}

/// The event that asked `session` for its handoff, if one did: no end of a turn after it wakes the
/// session's lead (`turn_ended`).
pub fn asked_at(daemon: &Daemon, session: &str) -> Option<u64> {
    last(daemon, session, ASKED).map(|event| event.seq)
}

/// The handoff asked of `session` that it has not written nor given up yet.
fn waiting(daemon: &Daemon, session: &str) -> Option<Asked> {
    let asked = asked_of(daemon, session)?;
    let ended = last(daemon, session, ENDED).map_or(0, |event| event.seq);
    (ended < asked.seq).then_some(asked)
}

/// What the session is asked, naming the bot that stops it.
fn asking(bot: &str, tasks: &[BotTaskRef]) -> String {
    let named: Vec<String> = tasks
        .iter()
        .map(|task| format!("\"{}\"", task.title))
        .collect();
    format!(
        "The bot {bot} is stopping this session before the work of its task {} is done; a new \
         session will take it up from what you write now. Write your handoff now with report, \
         in 2,000 characters at most: what is done, what is left, the branch, the pull request \
         and its state, the traps you met, and the next step. Then end your turn: this session \
         ends with it.",
        named.join(", "),
    )
}

/// The bot `caller` (of this machine, or stood in for here) ends the session `session` of this
/// machine with `agent_stop`: when the session serves open tasks of the bot's, it is asked for its
/// handoff and ends after that turn, and the answer to the bot says so. `None` when it ends at
/// once, as any other.
pub fn ask(daemon: &Arc<Daemon>, caller: &Agent, session: &Agent) -> Option<String> {
    if !crate::bots::acts_as_bot(daemon, &caller.id) || session.state.is_final() {
        return None;
    }
    let title = session.title.clone().unwrap_or_else(|| session.id.clone());
    if waiting(daemon, &session.id).is_some() {
        return Some(format!(
            "\"{title}\" is writing its handoff already: it ends after this turn."
        ));
    }
    let tasks = served(daemon, &caller.id, &session.id);
    if tasks.is_empty() {
        return None;
    }
    let bot = crate::bot_sessions::bot_named(daemon, &caller.id)
        .unwrap_or_else(|| "that leads this session".to_owned());
    let now = now_ms();
    crate::agents::record(
        daemon,
        &session.id,
        ASKED,
        json!({"pilot": caller.id, "bot": bot, "tasks": tasks, "at": now}),
        false,
    );
    tell_pilot(
        daemon,
        &caller.id,
        session,
        &tasks,
        &handoff_of(session, HandoffState::Asked, None, None),
        false,
    );
    crate::subscriptions::hand_to_bot(daemon, &session.id, &caller.id, &tasks);
    // The turn under way is cut: the stop leaves the session the one turn of its handoff.
    if matches!(session.state, AgentState::Working | AgentState::Starting) {
        let (answer, _) = tokio::sync::oneshot::channel();
        crate::agents::order(daemon, &session.id, crate::agents::Order::Cancel(answer));
    }
    let sent = crate::deliveries::deliver(
        daemon,
        &session.id,
        KIND,
        Some(delivery(&session.id)),
        &asking(&bot, &tasks),
        approval::BETWEEN_TURNS,
    );
    if sent.is_none() {
        give_up(
            daemon,
            &session.id,
            "the message asking for it could not be stored",
        );
        return Some(format!(
            "Ended the session \"{title}\": it could not be asked for its handoff."
        ));
    }
    let (daemon, id) = (daemon.clone(), session.id.clone());
    tokio::spawn(async move {
        tokio::time::sleep(timeout()).await;
        if waiting(&daemon, &id).is_none() {
            return;
        }
        let (answer, _) = tokio::sync::oneshot::channel();
        crate::agents::order(&daemon, &id, crate::agents::Order::Cancel(answer));
        give_up(&daemon, &id, "it did not write it in its time");
    });
    let ids: Vec<String> = tasks.iter().map(|task| task.id.to_string()).collect();
    Some(format!(
        "Asked \"{title}\" for its handoff: it writes it in its last turn and ends, within {} min. \
         The handoff is kept on task {}, and the next session you launch for it is given it in \
         its brief. What it waited for (its pull request's events) comes to you meanwhile.",
        timeout().as_secs().div_ceil(60),
        ids.join(", ")
    ))
}

/// A handoff of `session` in `state`, as of now.
fn handoff_of(
    session: &Agent,
    state: HandoffState,
    text: Option<String>,
    why: Option<String>,
) -> TaskHandoff {
    TaskHandoff {
        session: session.id.clone(),
        title: session.title.clone().unwrap_or_else(|| session.id.clone()),
        state,
        text,
        why,
        at: now_ms(),
    }
}

/// Tells the bot `pilot` where the handoff of `session` for `tasks` stands: kept on its tasks here
/// when it is a bot of this machine, sent to its machine as a delivery to its stand-in otherwise,
/// which keeps it there by the same code (`told`). `late` when it is what became of words that waited.
fn tell_pilot(
    daemon: &Arc<Daemon>,
    pilot: &str,
    session: &Agent,
    tasks: &[BotTaskRef],
    handoff: &TaskHandoff,
    late: bool,
) {
    let ids: Vec<u64> = tasks.iter().map(|task| task.id).collect();
    let mut body = json!({"tasks": ids, "handoff": handoff});
    if late {
        body["late"] = true.into();
    }
    let body = body.to_string();
    if crate::bots::is_bot(daemon, pilot) {
        return told(daemon, pilot, &body);
    }
    let state = serde_json::to_value(handoff.state).unwrap_or_default();
    let step = match late {
        true => "words",
        false => state.as_str().unwrap_or_default(),
    };
    crate::deliveries::deliver(
        daemon,
        pilot,
        TOLD,
        Some(format!("{TOLD}-{}-{step}", session.id)),
        &body,
        approval::BETWEEN_TURNS,
    );
}

/// What the session's machine tells the bot `bot` of this machine of the handoff of one of its
/// sessions (`body`): kept on each of the bot's open tasks it names that the session serves.
/// Anything else is ignored: a machine changes no task the session does not serve.
pub fn told(daemon: &Arc<Daemon>, bot: &str, body: &str) {
    let Ok(told) = serde_json::from_str::<Value>(body) else {
        return;
    };
    let Ok(mut handoff) = serde_json::from_value::<TaskHandoff>(told["handoff"].clone()) else {
        return;
    };
    // Bounded and masked here too: it is given to the next session.
    handoff.text = handoff.text.map(|text| {
        let text = flottille_core::secrets::mask(&text, &std::env::vars_os().collect());
        crate::mcp::cut(&text, CHARS)
    });
    let ids: Vec<u64> = serde_json::from_value(told["tasks"].clone()).unwrap_or_default();
    if told["late"] == true {
        return words_told(daemon, bot, &ids, &handoff);
    }
    let tasks: Vec<BotTask> = daemon
        .read(|store| store.bot_tasks(bot))
        .unwrap_or_default()
        .into_iter()
        .filter(|task| {
            ids.contains(&task.id)
                && task.state.is_open()
                && task.sessions.contains(&handoff.session)
        })
        .collect();
    keep(daemon, &tasks, &handoff);
}

/// The words of a handoff that waited came, or are lost: they take their place on each of the bot's
/// tasks that still says they wait, and go to the sessions of the task started since, whose brief
/// said they come; one that starts now is given them as it is attached (`launched`). A session whose
/// own handoff took their place is ending: it is given nothing. The bot itself is told those that
/// neither a task nor a session has.
fn words_told(daemon: &Arc<Daemon>, bot: &str, ids: &[u64], handoff: &TaskHandoff) {
    let words = words_said(handoff);
    let tasks: Vec<BotTask> = daemon
        .read(|store| store.bot_tasks(bot))
        .unwrap_or_default()
        .into_iter()
        .filter(|task| ids.contains(&task.id) && task.sessions.contains(&handoff.session))
        .collect();
    let mut left = !tasks.is_empty();
    let kept: Vec<&str> = tasks
        .iter()
        .filter_map(|task| Some(task.handoff.as_ref()?.session.as_str()))
        .collect();
    for task in &tasks {
        let since = task
            .sessions
            .iter()
            .skip_while(|id| **id != handoff.session)
            .filter(|id| **id != handoff.session && !kept.contains(&id.as_str()));
        for session in since {
            left &= !give(daemon, bot, session, &handoff.session, &words);
        }
        if task
            .handoff
            .as_ref()
            .is_some_and(|kept| kept.session == handoff.session)
        {
            keep(daemon, std::slice::from_ref(task), handoff);
            left = false;
        }
    }
    if left {
        let id = format!("{WORDS}-{}-{bot}", handoff.session);
        crate::deliveries::deliver(
            daemon,
            bot,
            WORDS,
            Some(id),
            &words,
            approval::BETWEEN_TURNS,
        );
    }
}

/// What is said of a handoff that waited to one that started, or goes on, without its words.
fn words_said(handoff: &TaskHandoff) -> String {
    let from = format!("\"{}\" (agent {})", handoff.title, handoff.session);
    match &handoff.text {
        Some(text) => format!(
            "The handoff of the previous session of this task, {from}, which could not be shown \
             before: check it against the branch and the pull request.\n\n<handoff>\n{}\n</handoff>",
            crate::compaction::escaped(text)
        ),
        None => format!(
            "The handoff of the previous session of this task, {from}, does not come: {}. Go on \
             from the branch and the pull request.",
            handoff.why.as_deref().unwrap_or_default()
        ),
    }
}

/// Gives `words`, of the handoff of the session `from`, to `session` of the bot, wherever it runs:
/// `false` for one that ended.
fn give(daemon: &Arc<Daemon>, bot: &str, session: &str, from: &str, words: &str) -> bool {
    let to = match daemon.read(|store| store.agent(session)) {
        Ok(Some(agent)) if agent.state.is_final() => return false,
        Ok(Some(agent)) => agent.id,
        _ => match crate::across::reached_there(daemon, bot, session) {
            Some(stand_in) => stand_in,
            None => return false,
        },
    };
    let id = format!("{WORDS}-{from}-{to}");
    // It works on that task meanwhile.
    crate::deliveries::deliver(daemon, &to, WORDS, Some(id), words, approval::URGENT).is_some()
}

/// `session` was launched for the task `task` of the bot, and is attached to it: the handoff its brief
/// said to wait is given to it when its words came, or were lost, as it started. The task still says
/// they wait otherwise, and they come to it as to any session of the task (`words_told`).
pub(crate) fn launched(daemon: &Arc<Daemon>, bot: &str, task: u64, session: &str) {
    let told = match daemon.read(|store| store.agent(session)) {
        Ok(Some(agent)) => agent.brief.as_deref().is_some_and(said_to_wait),
        _ => crate::across::said_to_wait(daemon, bot, session),
    };
    if !told {
        return;
    }
    let task = daemon.read(|store| store.bot_task(task)).ok().flatten();
    let Some(handoff) = task.and_then(|task| task.handoff) else {
        return;
    };
    let waits = |text: &String| crate::late_words::handoff_waits(text);
    if handoff.state != HandoffState::Asked && !handoff.text.as_ref().is_some_and(waits) {
        let words = words_said(&handoff);
        give(daemon, bot, session, &handoff.session, &words);
    }
}

/// How a brief opens on a handoff whose words wait, before what is kept of it meanwhile.
const GIVEN_WAITING: &str = "was stopped before its work was done and wrote a handoff.";

/// Whether `brief`, as [`brief`] made it, says that the handoff's words wait.
pub(crate) fn said_to_wait(brief: &str) -> bool {
    brief
        .split(GIVEN_WAITING)
        .skip(1)
        .any(|kept| crate::late_words::handoff_waits(kept.trim_start()))
}

/// Keeps `handoff` on each of `tasks`, and tells the window.
fn keep(daemon: &Daemon, tasks: &[BotTask], handoff: &TaskHandoff) {
    for task in tasks {
        if let Err(error) = daemon.write(|store| {
            store.bot_task_handoff(task.id, Some(handoff))?;
            Ok(((), None::<flottille_core::protocol::Event>))
        }) {
            eprintln!("flottille daemon: task {}: {error}", task.id);
            continue;
        }
        crate::bot_tasks::changed(
            daemon,
            &BotTask {
                handoff: Some(handoff.clone()),
                ..task.clone()
            },
        );
    }
}

/// The handoff asked of `session` is written (`text`) or given up (`why`): said in its events and
/// told its bot. The session goes on to the end of its turn.
fn finish(
    daemon: &Arc<Daemon>,
    session: &str,
    asked: &Asked,
    text: Option<String>,
    why: Option<String>,
) {
    let Ok(Some(agent)) = daemon.read(|store| store.agent(session)) else {
        return;
    };
    let state = match text {
        Some(_) => HandoffState::Written,
        None => HandoffState::None,
    };
    // Read as Flottille starts again, which has lost the words then (`settle_at_start`).
    let waits = text
        .as_deref()
        .is_some_and(crate::late_words::handoff_waits);
    crate::agents::record(
        daemon,
        session,
        ENDED,
        json!({"state": state, "why": why, "waits": waits}),
        false,
    );
    let handoff = handoff_of(&agent, state, text, why);
    tell_pilot(daemon, &asked.pilot, &agent, &asked.tasks, &handoff, false);
}

/// `session` wrote `words`, its handoff, in `place`: kept masked of the secrets `known` of it, cut to
/// [`CHARS`]. When these cannot be read, what is kept says why its words wait, and they follow once
/// they can (`late_words`). Whether they wait.
fn written(
    daemon: &Arc<Daemon>,
    session: &Agent,
    asked: Asked,
    words: &str,
    (place, known): (&crate::place::Place, Result<Vec<String>, String>),
) -> bool {
    let why = match known {
        Ok(values) => {
            let text = crate::late_words::mask_with(words, &values);
            let text = crate::mcp::cut(&text, CHARS);
            finish(daemon, &session.id, &asked, Some(text), None);
            return false;
        }
        Err(why) => why,
    };
    let waits = crate::late_words::handoff(&why);
    finish(daemon, &session.id, &asked, Some(waits), None);
    let session = session.clone();
    crate::late_words::handoff_comes(daemon, place, words.to_owned(), move |daemon, said| {
        settled(daemon, &session, &asked, said);
    });
    true
}

/// The words of the handoff of `session`, which waited, are `said`, masked, or lost, and why: said in
/// its events and told its bot.
fn settled(
    daemon: &Arc<Daemon>,
    session: &Agent,
    asked: &Asked,
    said: std::result::Result<String, String>,
) {
    let (state, text, why) = match said {
        Ok(text) => (
            HandoffState::Written,
            Some(crate::mcp::cut(&text, CHARS)),
            None,
        ),
        Err(why) => (HandoffState::None, None, Some(why)),
    };
    crate::agents::record(
        daemon,
        &session.id,
        ENDED,
        json!({"state": state, "why": why}),
        false,
    );
    let handoff = handoff_of(session, state, text, why);
    tell_pilot(daemon, &asked.pilot, session, &asked.tasks, &handoff, true);
}

/// The words that waited as Flottille stopped were in memory alone: each handoff of a session of
/// this machine that still says they come is told lost.
pub fn settle_at_start(daemon: &Arc<Daemon>) {
    let ended = daemon
        .read(|store| store.events_named(&[ENDED], 0))
        .unwrap_or_default();
    // The last one of each session.
    let last: HashMap<&str, bool> = ended
        .iter()
        .filter_map(|event| Some((event.data["agent"].as_str()?, event.data["waits"] == true)))
        .collect();
    for (session, _) in last.into_iter().filter(|(_, waits)| *waits) {
        let Some(asked) = asked_of(daemon, session) else {
            continue;
        };
        if let Ok(Some(session)) = daemon.read(|store| store.agent(session)) {
            let why = "Flottille stopped before what it wrote could be masked, and its words are \
                       lost";
            settled(daemon, &session, &asked, Err(why.to_owned()));
        }
    }
}

/// The session `caller` reports: when its handoff is asked, the report is it, cut to [`CHARS`]
/// and masked, and the answer says the session ends with its turn. `None` for any other report.
pub fn reported(
    daemon: &Arc<Daemon>,
    grant: &crate::mcp::Grant,
    caller: &Agent,
    text: &str,
) -> Option<Outcome> {
    let asked = waiting(daemon, &caller.id)?;
    let cut = text.trim().chars().count() > CHARS;
    let ids: Vec<String> = asked.tasks.iter().map(|task| task.id.to_string()).collect();
    let from = (&grant.place, crate::late_words::known(grant));
    let waits = written(daemon, caller, asked, text.trim(), from);
    let said = Outcome::Done(format!(
        "Your handoff is kept on task {}{}. End your turn now: this session ends with it.",
        ids.join(", "),
        match cut {
            true => format!(", cut to its first {CHARS} characters"),
            false => String::new(),
        }
    ));
    Some(match waits {
        true => crate::late_words::said_later(said),
        false => said,
    })
}

/// The session leaves no handoff, for `why`, and ends.
fn give_up(daemon: &Arc<Daemon>, session: &str, why: &str) {
    let Some(asked) = waiting(daemon, session) else {
        return;
    };
    finish(daemon, session, &asked, None, Some(why.to_owned()));
    let reason = format!("ended by the bot {}, with no handoff: {why}", asked.bot);
    crate::tree::stop_tree(daemon, session, &reason);
}

/// A turn of `session` ended: once its handoff is asked, the turn it was asked in, or the one that
/// takes that turn up when it was cut (`cut_turn`), ends the session, its last message taken for
/// the handoff when it reported none. Whether the session's handoff was asked, so that nothing else
/// follows the end of its turn (no wake of its pilot, no reminder).
pub fn turn_ended(daemon: &Arc<Daemon>, session: &Agent, stop_reason: &str) -> bool {
    let Some(asked) = asked_of(daemon, &session.id) else {
        return false;
    };
    let bot = asked.bot.clone();
    let prompts = daemon
        .read(|store| crate::cut_turn::prompts(store, &session.id))
        .unwrap_or_default();
    let Some(prompted) = prompts.first() else {
        return true;
    };
    let id = delivery(&session.id);
    let took = prompts.iter().any(|prompt| {
        prompt.data["deliveries"]
            .as_array()
            .is_some_and(|ids| ids.iter().any(|each| each == id.as_str()))
    });
    // The turn cut to make room for it ends first.
    if !took {
        return true;
    }
    if waiting(daemon, &session.id).is_some() {
        let said = last_message(daemon, &session.id, prompted.seq);
        match (stop_reason, said.trim()) {
            ("end_turn", "") => finish(
                daemon,
                &session.id,
                &asked,
                None,
                Some("it wrote nothing".into()),
            ),
            ("end_turn", said) => match crate::mcp::grant_of(daemon, session) {
                Ok(grant) => {
                    let known = crate::mcp::secrets_read(&grant.place);
                    written(daemon, session, asked, said, (&grant.place, known));
                }
                Err(why) => {
                    let why = format!("what it wrote cannot be shown: {why}");
                    finish(daemon, &session.id, &asked, None, Some(why));
                }
            },
            (stop, _) => finish(
                daemon,
                &session.id,
                &asked,
                None,
                Some(format!("its last turn ended {stop}")),
            ),
        }
    }
    let written =
        last(daemon, &session.id, ENDED).is_some_and(|event| event.data["state"] == "written");
    let reason = match written {
        true => format!("ended by the bot {bot}, its handoff kept on its task"),
        false => format!("ended by the bot {bot}, with no handoff"),
    };
    crate::tree::stop_tree(daemon, &session.id, &reason);
    true
}

/// The session's last message since the event `after`: what it said after its last tool call.
fn last_message(daemon: &Daemon, session: &str, mut after: u64) -> String {
    let mut said = String::new();
    while let Ok(page) = daemon.read(|store| store.agent_events(session, after, 1_000)) {
        let Some(last) = page.last() else {
            break;
        };
        after = last.seq;
        for event in &page {
            match event.name.as_str() {
                "agent.tool_call" => said.clear(),
                "agent.message" => said.push_str(event.data["text"].as_str().unwrap_or_default()),
                _ => {}
            }
        }
    }
    said
}

/// The process of `session` died for `reason`: one asked for its handoff leaves none and ends, not
/// brought back. Whether it was.
pub fn died(daemon: &Arc<Daemon>, session: &str, reason: &str) -> bool {
    if waiting(daemon, session).is_none() {
        return false;
    }
    give_up(daemon, session, reason);
    true
}

/// The session `session` ended or failed for `reason`: one still asked for its handoff leaves
/// none, its task saying why.
pub fn ended(daemon: &Arc<Daemon>, session: &str, state: AgentState, reason: &str) {
    let Some(asked) = waiting(daemon, session) else {
        return;
    };
    let why = match state {
        AgentState::Failed => format!("it failed before writing it: {reason}"),
        _ => format!("it ended before writing it: {reason}"),
    };
    finish(daemon, session, &asked, None, Some(why));
}

/// The sessions of this machine whose handoff is asked and not written yet: as the daemon stops,
/// each is let write it, as a bot is let compact (`compaction::bot::at_stop`).
pub fn handing(daemon: &Daemon) -> Vec<String> {
    daemon
        .read(Store::live_agents)
        .unwrap_or_default()
        .into_iter()
        .filter(|agent| waiting(daemon, &agent.id).is_some())
        .map(|agent| agent.id)
        .collect()
}

/// The daemon stops past its cap while `session` still writes its handoff: it leaves none.
pub fn cut_at_stop(daemon: &Arc<Daemon>, session: &str) {
    give_up(daemon, session, "the daemon stopped before it wrote it");
}

/// From the sweep: a handoff asked longer ago than its time, whose timer a restart of the daemon
/// lost, is given up.
pub fn sweep(daemon: &Arc<Daemon>) {
    let now = now_ms();
    let cap = timeout().as_millis() as u64;
    for session in handing(daemon) {
        let late =
            waiting(daemon, &session).is_some_and(|asked| now.saturating_sub(asked.at) > cap);
        if late {
            give_up(daemon, &session, "it did not write it in its time");
        }
    }
}

/// The brief of a session the bot launches for its task `task`, with what the last session it
/// stopped left: its handoff, framed as data, or that it left none.
pub fn brief(daemon: &Daemon, task: u64, brief: &str) -> String {
    let Ok(Some(task)) = daemon.read(|store| store.bot_task(task)) else {
        return brief.to_owned();
    };
    let Some(handoff) = task.handoff else {
        return brief.to_owned();
    };
    let from = format!("\"{}\" (agent {})", handoff.title, handoff.session);
    match (handoff.state, handoff.text) {
        (HandoffState::Written, Some(text)) if crate::late_words::handoff_waits(&text) => {
            format!(
                "{brief}\n\nThe previous session of this task, {from}, {GIVEN_WAITING} {text} Start without waiting for it, from the \
                 ticket, the branch and the pull request."
            )
        }
        (HandoffState::Written, Some(text)) => format!(
            "{brief}\n\nThe previous session of this task, {from}, was stopped before its work \
             was done and wrote this handoff: start from it, check it against the branch and the \
             pull request, and do not start over.\n\n<handoff>\n{}\n</handoff>",
            crate::compaction::escaped(&text)
        ),
        (HandoffState::None, _) => format!(
            "{brief}\n\nThe previous session of this task, {from}, was stopped and left no \
             handoff ({}): start from the ticket and the branch.",
            handoff.why.unwrap_or_default()
        ),
        _ => brief.to_owned(),
    }
}
