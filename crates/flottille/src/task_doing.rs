//! What a bot's task is doing, in a sentence (`docs/bots.md`, "What it is doing";
//! `docs/protocol.md`, "What the daemon says in a sentence"): composed by the daemon from what it
//! knows for sure, by no model, as a code and its values, so that every client says the same.
//! `bot.tasks` gives it as `doing`, and `bot_task.changed` says each change of it.

use std::collections::HashMap;
use std::sync::Arc;

use flottille_core::agent::{Agent, AgentState};
use flottille_core::bot::{BotTask, TaskState, TaskWait};
use flottille_core::item::Item;
use flottille_core::store::Store;
use flottille_core::subscription::Subscription;
use flottille_protocol::words;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{broadcast, watch};

use crate::bot_tasks::Drawn;
use crate::daemon::Daemon;

/// What was last said, so that each change is said once: what each open task is doing, by its id,
/// and what each watch held here for a bot of another machine waits for, by the watch's id.
#[derive(Default)]
pub struct Told {
    pub tasks: HashMap<u64, Value>,
    pub watches: HashMap<String, Waits>,
}

/// What a watch or a session at rest waits for. A machine that holds a watch for another's bot
/// tells it so.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Waits {
    pub checks: Option<Checks>,
    pub blocked: Option<Blocked>,
}

/// The checks of an open pull request, some of which still run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Checks {
    /// `#12`.
    pub pull: String,
    pub ended: u64,
    pub of: u64,
}

/// The people waited for, as a session's line says them (`blocked`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Blocked {
    pub by: Vec<String>,
    pub why: String,
    #[serde(default)]
    pub on: Value,
    pub since: u64,
}

/// What a session of a task does, wherever it runs.
#[derive(Clone, Default)]
pub struct Session {
    pub id: String,
    pub needs_you: bool,
    pub works: bool,
    pub waits: Waits,
}

impl Waits {
    /// Those of a session at rest, as its line of the tree says them, its own machine's.
    pub fn of_line(line: &Value) -> Waits {
        Waits {
            checks: serde_json::from_value(line["checks"].clone()).ok(),
            blocked: serde_json::from_value(line["blocked"].clone()).ok(),
        }
    }

    /// Those of a watch held here; none of one that can no longer be read.
    pub fn of_watch(daemon: &Daemon, watch: &Subscription) -> Waits {
        if crate::subscriptions::unread(watch) {
            return Waits::default();
        }
        let me = crate::items::me_names(daemon);
        let blocked = crate::blocked::waits_on(daemon, watch, &me);
        Waits {
            checks: checks_watched(daemon, watch),
            blocked: blocked.map(|(by, why, on)| Blocked {
                by,
                why,
                on,
                since: watch.created_at,
            }),
        }
    }
}

/// The checks a session at rest waits for, which its line of the tree says (`checks`): those it
/// watches among what it follows (`blocked::followed`), else those of the pull request of its
/// `subject`. None of one that is not at rest.
pub fn checks_of(
    daemon: &Daemon,
    agent: &Agent,
    followed: &[Subscription],
    subject: &Value,
) -> Option<Checks> {
    if agent.state != AgentState::Idle {
        return None;
    }
    let watched = followed
        .iter()
        .filter(|watch| !crate::subscriptions::unread(watch))
        .find_map(|watch| checks_watched(daemon, watch));
    watched.or_else(|| {
        let pull = &subject["pull_request"];
        let number = pull["key"].as_str()?.strip_prefix('#')?;
        running(daemon, &agent.project, pull["repository"].as_str(), number)
    })
}

fn checks_watched(daemon: &Daemon, watch: &Subscription) -> Option<Checks> {
    if watch.source != "forge" || !watch.events.iter().any(|event| event == "checks") {
        return None;
    }
    let target = &watch.target;
    let number = target["number"].as_u64()?.to_string();
    running(
        daemon,
        target["project"].as_str()?,
        target["repository"].as_str(),
        &number,
    )
}

/// The checks of a pull request as the items last read it, while it is open and one still runs.
fn running(
    daemon: &Daemon,
    project: &str,
    repository: Option<&str>,
    number: &str,
) -> Option<Checks> {
    let pull = daemon
        .read(|store| store.item_by_key(project, "pull", repository, number))
        .ok()??;
    running_of(&pull)
}

/// [`running`], of a pull request already read.
pub fn running_of(pull: &Item) -> Option<Checks> {
    let of = pull.checks.len() as u64;
    let ended = pull.checks.iter().filter(|c| c.state != "pending").count() as u64;
    (matches!(pull.state.as_str(), "open" | "draft") && ended < of).then(|| Checks {
        pull: format!("#{}", pull.key),
        ended,
        of,
    })
}

/// What `task` is doing, the first of these that holds: it waits for the user, for whom its bot
/// says, a session works on it, it waits for checks, for a review, for whom a ticket is assigned
/// to. `null` when nothing is sure, and once it ended.
pub fn of(task: &BotTask, sessions: &[Session], watches: &[Waits]) -> Value {
    if !task.state.is_open() {
        return Value::Null;
    }
    let waits_for_you = task.state == TaskState::WaitingForYou;
    sure(waits_for_you, task.waits_for.as_ref(), sessions, watches)
}

/// What work is doing, a task or a piece of a project's (`project_work`): `waits_for_you` when its
/// bot says so, `waits_for` whom its bot says it waits for.
pub fn sure(
    waits_for_you: bool,
    waits_for: Option<&TaskWait>,
    sessions: &[Session],
    watches: &[Waits],
) -> Value {
    if waits_for_you || sessions.iter().any(|one| one.needs_you) {
        return json!({"code": "you", "says": "Waits for you"});
    }
    if let Some(wait) = waits_for {
        return someone(&wait.by, &wait.why, wait.since);
    }
    if let Some(one) = sessions.iter().find(|one| one.works) {
        return json!({"code": "session", "session": one.id, "says": "A session works on it"});
    }
    let waits = || sessions.iter().map(|one| &one.waits).chain(watches);
    if let Some(checks) = waits().find_map(|wait| wait.checks.as_ref()) {
        let Checks { pull, ended, of } = checks;
        return json!({"code": "checks", "pull": pull, "ended": ended, "of": of,
            "says": format!("Waits for the checks, {ended} of {of}")});
    }
    let blocked = || waits().filter_map(|wait| wait.blocked.as_ref());
    if let Some((wait, number)) =
        blocked().find_map(|wait| Some((wait, wait.on["number"].as_u64()?)))
    {
        return json!({"code": "review", "by": wait.by, "pull": format!("#{number}"),
            "since": wait.since, "says": waits_said(&wait.by, &wait.why, wait.since)});
    }
    match blocked().next() {
        Some(wait) => someone(&wait.by, &wait.why, wait.since),
        None => Value::Null,
    }
}

fn someone(by: &[String], why: &str, since: u64) -> Value {
    json!({"code": "someone", "by": by, "why": why, "since": since,
        "says": waits_said(by, why, since)})
}

/// `Waits for Maya · review of #12, since 29 December`: a day, which stays true as time goes by.
fn waits_said(by: &[String], why: &str, since: u64) -> String {
    let whom = words::task_waits_said(by, why);
    match jiff::Timestamp::from_millisecond(since as i64) {
        Ok(at) => {
            let day = at.to_zoned(jiff::tz::TimeZone::system());
            format!("{whom}, since {}", day.strftime("%-d %B"))
        }
        Err(_) => whom,
    }
}

/// Whether an event may change what a task is doing, beside a change of the task itself.
pub fn moves(name: &str) -> bool {
    crate::blocked::moves(name) || name.starts_with("remote.") || name == "agent.updated"
}

/// How long a burst of events is gathered before the tasks are read again, once for all of it.
pub const BURST: std::time::Duration = std::time::Duration::from_millis(50);

/// Says each change of what a task is doing, until the daemon stops. What it is at the start is
/// no change: `bot.tasks` says it.
pub async fn run(daemon: Arc<Daemon>, mut stopping: watch::Receiver<bool>) {
    let Some(mut live) = daemon.live() else {
        return;
    };
    let mut stored = daemon.items.stored.subscribe();
    loop {
        let read = daemon.clone();
        if crate::timings::spawn_blocking(move || settle(&read))
            .await
            .is_err()
        {
            return;
        }
        loop {
            let moved = tokio::select! {
                received = live.recv() => match received {
                    Ok(event) => moves(&event.name),
                    Err(broadcast::error::RecvError::Lagged(_)) => true,
                    Err(broadcast::error::RecvError::Closed) => return,
                },
                // What a round stores may change no event says: a reviewer asked or withdrawn.
                _ = stored.changed() => true,
                _ = async { let _ = stopping.wait_for(|stopping| *stopping).await; } => return,
            };
            if moved {
                break;
            }
        }
        tokio::time::sleep(BURST).await;
        // What came meanwhile is read with it.
        live = live.resubscribe();
        stored.mark_unchanged();
    }
}

/// Says what changed since it was last told: to the clients for this machine's tasks, to the bot's
/// machine for a watch held here for one of another.
pub fn settle(daemon: &Daemon) {
    let mut told = daemon.doing.lock().unwrap();
    let tasks = daemon.read(Store::open_bot_tasks).unwrap_or_default();
    told.tasks
        .retain(|id, _| tasks.iter().any(|task| task.id == *id));
    let mut drawn = Drawn::default();
    for task in &tasks {
        let now = crate::bot_tasks::doing(daemon, task, &mut drawn);
        match told.tasks.get(&task.id) {
            Some(was) if *was != now => {
                crate::bot_tasks::tell(daemon, task, &mut drawn, &mut told);
            }
            Some(_) => {}
            None => {
                told.tasks.insert(task.id, now);
            }
        }
    }
    let watches: Vec<(Subscription, u64)> = crate::subscriptions::all(daemon)
        .into_iter()
        .filter(|watch| crate::across::is_stand_in(&watch.agent))
        .filter_map(|watch| {
            let task = watch.seen[crate::bot_tasks::WATCH_TASK].as_u64()?;
            Some((watch, task))
        })
        .collect();
    told.watches
        .retain(|id, _| watches.iter().any(|(watch, _)| watch.id == *id));
    // One not told since the start may have changed while the daemon was stopped.
    let mut stale = Vec::new();
    for (watch, task) in watches {
        let now = Waits::of_watch(daemon, &watch);
        if told.watches.get(&watch.id) != Some(&now) {
            told.watches.insert(watch.id.clone(), now.clone());
            stale.push((watch, task, now));
        }
    }
    drop(told);
    for (watch, task, now) in &stale {
        crate::across::tell_watch(daemon, watch, *task, now);
    }
}

/// Tells the machine of its bot that `watch`, held here for its task `task`, opened or ended, with
/// what it waits for.
pub fn tell_there(daemon: &Daemon, watch: &Subscription, task: u64) {
    let now = Waits::of_watch(daemon, watch);
    let mut told = daemon.doing.lock().unwrap();
    told.watches.insert(watch.id.clone(), now.clone());
    drop(told);
    crate::across::tell_watch(daemon, watch, task, &now);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 29 December 2026, at noon in UTC.
    const SINCE: u64 = 1_798_545_600_000;

    fn task(state: TaskState) -> BotTask {
        BotTask {
            id: 1,
            bot: "b1".into(),
            title: "Ship the export".into(),
            state,
            sessions: Vec::new(),
            pulls: Vec::new(),
            tickets: Vec::new(),
            proof: None,
            proof_file: None,
            reason: None,
            carded: false,
            woken_at: None,
            seen: Default::default(),
            handoff: None,
            waits_for: None,
            created_at: 1,
            updated_at: 1,
        }
    }

    fn checks() -> Waits {
        Waits {
            checks: Some(Checks {
                pull: "#12".into(),
                ended: 3,
                of: 4,
            }),
            blocked: None,
        }
    }

    fn blocked(why: &str, on: Value) -> Waits {
        Waits {
            checks: None,
            blocked: Some(Blocked {
                by: vec!["Maya".into()],
                why: why.into(),
                on,
                since: SINCE,
            }),
        }
    }

    fn session(needs_you: bool, works: bool) -> Session {
        Session {
            id: "s1".into(),
            needs_you,
            works,
            waits: Waits::default(),
        }
    }

    #[test]
    fn one_sentence_when_several_hold_what_waits_for_the_user_first() {
        let review = blocked("review of #12", json!({"number": 12}));
        let ticket = blocked("ticket #5", json!({"key": "#5"}));
        let watches = [ticket.clone(), review.clone(), checks()];
        let mut both = task(TaskState::WaitingForYou);
        both.waits_for = Some(TaskWait {
            by: vec!["Noor".into()],
            why: "an answer on the colours".into(),
            since: SINCE,
            told: false,
        });
        let works = [session(false, true)];
        let code = |task: &BotTask, sessions: &[Session], watches: &[Waits]| {
            of(task, sessions, watches)["code"].clone()
        };
        assert_eq!(code(&both, &works, &watches), "you");
        both.state = TaskState::InProgress;
        assert_eq!(code(&both, &[session(true, false)], &watches), "you");
        let said = of(&both, &works, &watches);
        assert_eq!(said["code"], "someone");
        assert_eq!(said["by"], json!(["Noor"]));
        both.waits_for = None;
        assert_eq!(code(&both, &works, &watches), "session");
        assert_eq!(code(&both, &[session(false, false)], &watches), "checks");
        assert_eq!(code(&both, &[], &watches[..2]), "review");
        assert_eq!(code(&both, &[], &watches[..1]), "someone");
        assert_eq!(of(&both, &[session(false, false)], &[]), Value::Null);
        assert_eq!(of(&task(TaskState::Done), &works, &watches), Value::Null);
    }

    #[test]
    fn a_wait_says_the_day_it_began() {
        let said = of(
            &task(TaskState::InProgress),
            &[],
            &[blocked("review of #12", json!({"number": 12}))],
        );
        assert_eq!(
            said,
            json!({"code": "review", "by": ["Maya"], "pull": "#12", "since": SINCE,
                "says": said["says"]})
        );
        let says = said["says"].as_str().unwrap();
        assert!(
            says.starts_with("Waits for Maya · review of #12, since ")
                && says.ends_with(" December"),
            "{says}"
        );
    }

    #[test]
    fn the_line_of_a_machine_of_before_says_no_checks() {
        let line = json!({"blocked": null, "subject": {"pull_request": {"key": "#12",
            "state": "open", "checks": "pending"}}});
        assert_eq!(Waits::of_line(&line), Waits::default());
        let line = json!({"blocked": null, "checks": {"pull": "#12", "ended": 3, "of": 4}});
        assert_eq!(Waits::of_line(&line), checks());
    }
}
