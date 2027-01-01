//! Every session of a bot (`docs/bots.md`, "All its sessions"; `bot.sessions`): those it launched or
//! took for a task, on any machine, at work, waiting, at rest or ended, with a task or none. What is
//! listed and in what order is decided here; a client draws it.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};

use flottille_core::agent::Agent;
use flottille_core::store::{Launch, LaunchFilter};
use serde_json::{Value, json};

use crate::bot_tasks::{Drawing, Drawn};
use crate::daemon::Daemon;
use crate::fits::Keep;
use crate::projects::Failure;

/// The parts of the list, in its order: what waits for the user first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    WaitingForYou,
    AtWork,
    AtRest,
    Done,
}

const GROUPS: [Group; 4] = [
    Group::WaitingForYou,
    Group::AtWork,
    Group::AtRest,
    Group::Done,
];

impl Group {
    fn code(self) -> &'static str {
        match self {
            Group::WaitingForYou => "waiting_for_you",
            Group::AtWork => "at_work",
            Group::AtRest => "at_rest",
            Group::Done => "done",
        }
    }

    /// Where a session that has not ended stands.
    fn of(drawing: &Drawing) -> Group {
        match (drawing.does.needs_you, drawing.does.works) {
            (true, _) => Group::WaitingForYou,
            (false, true) => Group::AtWork,
            (false, false) => Group::AtRest,
        }
    }
}

struct Line {
    group: Group,
    /// When it last exchanged, or when it ended.
    at: u64,
    shown: Value,
}

/// `bot.sessions` of the bot `bot` of this machine.
pub(crate) fn listed(daemon: &Daemon, bot: &str) -> Result<Value, Failure> {
    let mut drawn = Drawn::default();
    let mut lines = here(daemon, bot, &mut drawn)?;
    lines.extend(elsewhere(daemon, bot, &mut drawn)?);
    let tasks = tasks_of(daemon, bot)?;
    for line in &mut lines {
        let id = line.shown["id"].as_str().unwrap_or_default();
        let task = tasks.get(id).cloned();
        line.shown["task"] = json!(task);
        line.shown["group"] = line.group.code().into();
        line.shown["at"] = line.at.into();
    }
    lines.sort_by_cached_key(|line| (line.group, Reverse(line.at), line.shown["id"].to_string()));
    let count = |group: Group| {
        let of = lines.iter().filter(|line| line.group == group);
        (group.code().to_owned(), json!(of.count()))
    };
    let counts: serde_json::Map<String, Value> = GROUPS.into_iter().map(count).collect();
    let mut said = json!({"bot": bot, "counts": counts, "more": false});
    let mut sessions: Vec<Value> = lines.into_iter().map(|line| line.shown).collect();
    let around = said.to_string().len();
    said["more"] = crate::fits::fit(&mut sessions, around, Keep::First).into();
    said["sessions"] = sessions.into();
    Ok(said)
}

/// Its sessions on this machine. A run of one of its routines is its routine's to show, until it
/// waits for the user.
fn here(daemon: &Daemon, bot: &str, drawn: &mut Drawn) -> Result<Vec<Line>, Failure> {
    let agents = daemon.read(|store| store.sessions_led_by(bot))?;
    let titles = crate::titles::shown(daemon, &agents)?;
    let (over, live): (Vec<Agent>, Vec<Agent>) =
        agents.into_iter().partition(|agent| agent.state.is_final());
    // All that a live one says; of one that ended, what is stored of it.
    crate::bot_tasks::draw_here(daemon, &live, drawn);
    // The title its page has; while nothing said its work, the one it was launched with.
    let titled = |agent: &Agent| {
        let shown = titles.get(&agent.id).filter(|title| !title.is_empty());
        (shown.or(agent.title.as_ref()))
            .cloned()
            .unwrap_or_default()
    };
    let mut lines = Vec::new();
    for agent in &live {
        let drawing = crate::bot_tasks::drawing(daemon, &agent.id, drawn);
        let group = Group::of(&drawing);
        if agent.routine.is_some() && group != Group::WaitingForYou {
            continue;
        }
        let mut shown = drawing.shown;
        shown["title"] = titled(agent).into();
        lines.push(Line {
            group,
            at: agent.exchanged_at.unwrap_or(agent.created_at),
            shown: narrowed(shown),
        });
    }
    for agent in over.iter().filter(|agent| agent.routine.is_none()) {
        let shown = json!({"id": agent.id, "title": titled(agent), "state": agent.state.as_str(),
            "needs_you": false, "machine": null, "project": agent.project});
        lines.push(Line {
            group: Group::Done,
            at: agent.ended_at.unwrap_or(agent.updated_at),
            shown,
        });
    }
    Ok(lines)
}

/// Its sessions on other machines, by the launches this one keeps of them: one that lives as its
/// ghost here says it, one that ended as it was launched.
fn elsewhere(daemon: &Daemon, bot: &str, drawn: &mut Drawn) -> Result<Vec<Line>, Failure> {
    let launches = daemon.read(|store| store.launches("out", None, LaunchFilter::CalledBy(bot)))?;
    // The last launch of each says how it stands.
    let sessions: BTreeMap<String, Launch> = launches
        .into_iter()
        .filter(|launch| launch.kind == "led" && launch.state != "refused")
        .filter_map(|launch| Some((launch.agent.clone()?, launch)))
        .collect();
    if sessions.is_empty() {
        return Ok(Vec::new());
    }
    let listed: HashMap<String, u64> = crate::across::sessions_elsewhere(daemon, None)
        .into_iter()
        .map(|away| (away.session.id, away.session.exchanged_at))
        .collect();
    let heard = heard(daemon, bot, sessions.values())?;
    let mut lines = Vec::new();
    for (id, launch) in &sessions {
        let of_a_routine = launch.asked["routine"].is_object();
        if let Some(at) = listed.get(id) {
            let drawing = crate::bot_tasks::drawing(daemon, id, drawn);
            let group = Group::of(&drawing);
            if !of_a_routine || group == Group::WaitingForYou {
                let shown = narrowed(drawing.shown);
                lines.push(Line {
                    group,
                    at: *at,
                    shown,
                });
            }
            continue;
        }
        if of_a_routine {
            continue;
        }
        let title = launch.asked["asked"]["title"]
            .as_str()
            .or(launch.asked["title"].as_str());
        // Not said to have ended, nor listed by its machine: nobody here knows how it stands.
        let (group, state) = match launch.state == "ended" {
            true => (Group::Done, "ended"),
            false => (Group::AtRest, "unknown"),
        };
        lines.push(Line {
            group,
            at: heard
                .get(launch.launch.as_str())
                .copied()
                .unwrap_or(launch.at),
            shown: json!({"id": id, "title": title.unwrap_or_default(), "state": state,
                "needs_you": false, "machine": crate::across::machine_name(daemon, launch),
                "project": launch.project}),
        });
    }
    Ok(lines)
}

/// When each of `launches` last sent its bot something: what it sends is stored under its name
/// (`<launch>-…`).
fn heard<'a>(
    daemon: &Daemon,
    bot: &str,
    launches: impl Iterator<Item = &'a Launch>,
) -> Result<HashMap<&'a str, u64>, Failure> {
    let named: HashSet<&str> = launches.map(|launch| launch.launch.as_str()).collect();
    let mut heard = HashMap::new();
    for (id, at) in daemon.read(|store| store.deliveries_at(bot))? {
        let launch = id
            .match_indices('-')
            .find_map(|(end, _)| named.get(&id[..end]));
        if let Some(launch) = launch {
            heard.insert(*launch, at);
        }
    }
    Ok(heard)
}

/// The task each session of the bot is for, by the session's id: an open one before one that is
/// over, the latest first.
fn tasks_of(daemon: &Daemon, bot: &str) -> Result<HashMap<String, Value>, Failure> {
    let mut tasks = daemon.read(|store| store.bot_tasks(bot))?;
    tasks.sort_by_key(|task| (task.state.is_open(), task.id));
    let mut of = HashMap::new();
    for task in tasks {
        for session in task.sessions {
            of.insert(session, json!({"id": task.id, "title": task.title}));
        }
    }
    Ok(of)
}

/// What a line of the list says of a session, of all a task says of it.
fn narrowed(shown: Value) -> Value {
    json!({"id": shown["id"], "title": shown["title"], "state": shown["state"],
        "needs_you": shown["needs_you"], "machine": shown["machine"], "project": shown["project"]})
}
