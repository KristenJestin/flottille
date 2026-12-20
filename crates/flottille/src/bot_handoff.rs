//! A stopped task's handoff (#2077; `docs/bots.md`, "Its tasks"). A session its bot stops before
//! the work of its task is done does not end at once: it is given one more turn, capped in time,
//! to write a short handoff (what is done, what is left, the branch, the pull request and its
//! state, the traps met, the next step), kept on the task, not in the session. What it waited for
//! goes to the bot meanwhile, about that task (`subscriptions::hand_to_bot`). The bot's next
//! session for the task is a new one, given that handoff in its brief, never the old one resumed.
//! A session that cannot write it (killed, failed, out of time) leaves none, and the task says so.

use std::sync::Arc;
use std::time::Duration;

use flottille_core::agent::{Agent, AgentState};
use flottille_core::approval;
use flottille_core::bot::{BotTask, HandoffState, TaskHandoff};
use flottille_core::store::now_ms;

use crate::daemon::Daemon;

/// The kind of the message that asks the session for its handoff.
pub const KIND: &str = "handoff";

/// The longest handoff kept, in characters: about 500 tokens, a few lines of a brief. A longer one
/// is cut, said.
pub const CHARS: usize = 2_000;

/// How long the session has to write it, as long as a compaction's turn: past it, its turn is
/// cancelled and it leaves none.
const TIMEOUT: Duration = Duration::from_secs(5 * 60);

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

/// What the session is asked, naming the bot that stops it.
fn asked(bot: &str, tasks: &[BotTask]) -> String {
    let named: Vec<String> = tasks
        .iter()
        .map(|task| format!("\"{}\"", task.title))
        .collect();
    format!(
        "The bot {bot} is stopping this session before the work of its task {} is done; a new \
         session will take it up from what you write now. Write your handoff now, as your whole \
         last message, with no tool call, in {} characters at most: what is done, what is left, \
         the branch, the pull request and its state, the traps you met, and the next step. This \
         session ends with this turn.",
        named.join(", "),
        thousands(CHARS),
    )
}

/// `2000` as `2,000`.
fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut said = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            said.push(',');
        }
        said.push(digit);
    }
    said
}

/// The open tasks of the bot `bot` the session `session` is attached to.
fn tasks_of(daemon: &Daemon, bot: &str, session: &str) -> Vec<BotTask> {
    daemon
        .read(|store| store.bot_tasks(bot))
        .unwrap_or_default()
        .into_iter()
        .filter(|task| task.state.is_open() && task.sessions.iter().any(|id| id == session))
        .collect()
}

/// The tasks whose handoff `session` was asked for and has not written yet.
fn waiting_on(daemon: &Daemon, session: &str) -> Vec<BotTask> {
    daemon
        .read(|store| store.open_bot_tasks())
        .unwrap_or_default()
        .into_iter()
        .filter(|task| {
            task.handoff.as_ref().is_some_and(|handoff| {
                handoff.state == HandoffState::Asked && handoff.session == session
            })
        })
        .collect()
}

/// The bot `caller` ends the session `session` of this machine with `agent_stop`: when the session
/// serves an open task of the bot's, it is asked for its handoff and ends after that turn, and the
/// answer to the bot says so. `None` when it ends at once, as any other.
pub fn ask(daemon: &Arc<Daemon>, caller: &Agent, session: &Agent) -> Option<String> {
    let bot = crate::bots::of_record(daemon, &caller.id)?;
    if session.state.is_final() {
        return None;
    }
    let title = session.title.clone().unwrap_or_else(|| session.id.clone());
    if !waiting_on(daemon, &session.id).is_empty() {
        return Some(format!(
            "\"{title}\" is writing its handoff already: it ends after this turn."
        ));
    }
    let tasks = tasks_of(daemon, &caller.id, &session.id);
    let first = tasks.first()?;
    let now = now_ms();
    let handoff = TaskHandoff {
        session: session.id.clone(),
        title: title.clone(),
        state: HandoffState::Asked,
        text: None,
        why: None,
        at: now,
    };
    keep(daemon, &tasks, &handoff);
    crate::subscriptions::hand_to_bot(daemon, &session.id, &caller.id, first.id, &first.title);
    // The turn under way is cut: the stop leaves the session the one turn of its handoff.
    if matches!(session.state, AgentState::Working | AgentState::Starting) {
        let (answer, _) = tokio::sync::oneshot::channel();
        crate::agents::order(daemon, &session.id, crate::agents::Order::Cancel(answer));
    }
    let id = delivery(&session.id);
    let sent = crate::deliveries::deliver(
        daemon,
        &session.id,
        KIND,
        Some(id),
        &asked(&bot.name, &tasks),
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
        if waiting_on(&daemon, &id).is_empty() {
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

/// The name of the bot whose task waits on the handoff.
fn bot_named(daemon: &Daemon, tasks: &[BotTask]) -> String {
    tasks
        .first()
        .and_then(|task| crate::bots::of_record(daemon, &task.bot))
        .map_or_else(
            || "its bot".to_owned(),
            |bot| format!("the bot {}", bot.name),
        )
}

/// The session leaves no handoff, for `why`, and ends.
fn give_up(daemon: &Arc<Daemon>, session: &str, why: &str) {
    let tasks = waiting_on(daemon, session);
    let Some(first) = tasks.first() else {
        return;
    };
    let handoff = TaskHandoff {
        state: HandoffState::None,
        why: Some(why.to_owned()),
        at: now_ms(),
        ..first
            .handoff
            .clone()
            .expect("a task waiting on a handoff has one")
    };
    keep(daemon, &tasks, &handoff);
    let reason = format!(
        "ended by {}, with no handoff: {why}",
        bot_named(daemon, &tasks)
    );
    crate::tree::stop_tree(daemon, session, &reason);
}

/// A turn of `session` ended: the one its handoff was asked in keeps its last message as the
/// handoff, and the session ends. Whether the session waits on its handoff, so that nothing else
/// follows the end of its turn (no wake of its pilot, no reminder).
pub fn turn_ended(daemon: &Arc<Daemon>, session: &Agent, stop_reason: &str) -> bool {
    let tasks = waiting_on(daemon, &session.id);
    let Some(first) = tasks.first() else {
        return false;
    };
    let Ok(events) = daemon.read(|store| store.last_agent_events(&session.id, "agent.prompted", 1))
    else {
        return true;
    };
    let Some(prompted) = events.into_iter().next() else {
        return true;
    };
    let id = delivery(&session.id);
    let asked = prompted.data["deliveries"]
        .as_array()
        .is_some_and(|ids| ids.iter().any(|each| each == id.as_str()));
    // The turn cut to make room for it ends first.
    if !asked {
        return true;
    }
    let mut said = String::new();
    let mut after = prompted.seq;
    while let Ok(page) = daemon.read(|store| store.agent_events(&session.id, after, 1_000)) {
        let Some(last) = page.last() else {
            break;
        };
        after = last.seq;
        for event in &page {
            match event.name.as_str() {
                // Its last message is its handoff: what it said before a tool call is not.
                "agent.tool_call" => said.clear(),
                "agent.message" => said.push_str(event.data["text"].as_str().unwrap_or_default()),
                _ => {}
            }
        }
    }
    let said = said.trim();
    if stop_reason != "end_turn" {
        give_up(
            daemon,
            &session.id,
            &format!("its last turn ended {stop_reason}"),
        );
        return true;
    }
    if said.is_empty() {
        give_up(daemon, &session.id, "it wrote nothing");
        return true;
    }
    // Model output, kept and given to another session: no secret of the daemon's environment.
    let text = flottille_core::secrets::mask(said, &std::env::vars_os().collect());
    let handoff = TaskHandoff {
        state: HandoffState::Written,
        text: Some(crate::mcp::cut(&text, CHARS)),
        why: None,
        at: now_ms(),
        ..first
            .handoff
            .clone()
            .expect("a task waiting on a handoff has one")
    };
    keep(daemon, &tasks, &handoff);
    let reason = format!(
        "ended by {}, its handoff kept on its task",
        bot_named(daemon, &tasks)
    );
    crate::tree::stop_tree(daemon, &session.id, &reason);
    true
}

/// The process of `session` died for `reason`: one asked for its handoff leaves none and ends, not
/// brought back. Whether it was.
pub fn died(daemon: &Arc<Daemon>, session: &str, reason: &str) -> bool {
    if waiting_on(daemon, session).is_empty() {
        return false;
    }
    give_up(daemon, session, reason);
    true
}

/// The session `session` ended or failed for `reason`: one still asked for its handoff leaves
/// none, its task saying why.
pub fn ended(daemon: &Arc<Daemon>, session: &str, state: AgentState, reason: &str) {
    let tasks = waiting_on(daemon, session);
    let Some(first) = tasks.first() else {
        return;
    };
    let why = match state {
        AgentState::Failed => format!("it failed before writing it: {reason}"),
        _ => format!("it ended before writing it: {reason}"),
    };
    let handoff = TaskHandoff {
        state: HandoffState::None,
        why: Some(why),
        at: now_ms(),
        ..first
            .handoff
            .clone()
            .expect("a task waiting on a handoff has one")
    };
    keep(daemon, &tasks, &handoff);
}

/// From the sweep: a handoff asked longer ago than its time, whose timer a restart of the daemon
/// lost, is given up.
pub fn sweep(daemon: &Arc<Daemon>) {
    let now = now_ms();
    let cap = timeout().as_millis() as u64;
    let late: Vec<String> = daemon
        .read(|store| store.open_bot_tasks())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|task| task.handoff)
        .filter(|handoff| {
            handoff.state == HandoffState::Asked && now.saturating_sub(handoff.at) > cap
        })
        .map(|handoff| handoff.session)
        .collect();
    for session in late {
        give_up(daemon, &session, "it did not write it in its time");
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
