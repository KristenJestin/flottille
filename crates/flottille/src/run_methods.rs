//! The commands of the agents, and the tasks the user ran, as the user's clients read them
//! (`docs/protocol.md`, "The run methods"): the runs of a session, a project or the whole daemon
//! with the last line of their output, a run's output, and the user's answers, stop, restart and
//! dismiss. What the agents do with the same runs is `runs.rs`.

use std::collections::HashMap;
use std::sync::Arc;

use flottille_core::agent::Agent;
use flottille_core::run::{Run, RunState};
use flottille_core::store::Store;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::agents::DEPTH_LIMIT;
use crate::daemon::Daemon;
use crate::projects::Failure;
use crate::runs;

type Answer = Result<Value, Failure>;

/// The ended runs of a list, the latest ones: a session that ran hundreds of commands lists the
/// last few, not all.
pub(crate) const ENDED_LISTED: usize = 30;
/// A run's last line is cut to this many characters.
const LAST_LINE_CHARS: usize = 300;
/// What a list reads of an ended run's output: its last characters, which hold the lines below.
const TAIL_CHARS: usize = 8 * 1024;
/// The lines of an ended run's output a list gives, for the card of its result.
const CARD_LINES: usize = 20;
/// The lines of output `run.output` gives by default and at most.
const TAIL_LINES: usize = 200;
const TAIL_LINES_MAX: usize = 1000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    project: Option<String>,
    /// A root, or any agent of its tree.
    tree: Option<String>,
    /// Also the runs that ended and were not dismissed.
    #[serde(default)]
    ended: bool,
    /// With `project`: only the tasks the user ran there, none of the agents' runs.
    #[serde(default)]
    user: bool,
    /// Without `ended`: the page after this place.
    #[serde(default)]
    cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Output {
    run: String,
    tail: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Name {
    run: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Restart {
    run: String,
    /// The `read` of the refusal that said what the task runs now: the user read it.
    read: Option<String>,
}

/// A block of the conversation of `agent` the user runs.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Line {
    agent: String,
    line: String,
    /// The shell the block is marked with (`sh`, `fish`): what needs one is given to `bash` only
    /// when it is written for it.
    language: Option<String>,
    /// The client's own name for the block, to find its last run again.
    block: Option<String>,
}

/// The same, with what `run.check` answered and the user confirmed.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Start {
    agent: String,
    line: String,
    language: Option<String>,
    read: runs::Confirmed,
    /// Kept with the run, for `run.check` to give it back.
    block: Option<String>,
}

pub async fn call(daemon: Arc<Daemon>, method: &str, params: Value) -> Answer {
    let params = if params.is_null() { json!({}) } else { params };
    match method {
        "run.list" => list(&daemon, serde_json::from_value(params)?),
        "run.output" => output(&daemon, serde_json::from_value(params)?),
        "run.check" => check(&daemon, &serde_json::from_value(params)?).await,
        "run.start" => {
            let asked: Start = serde_json::from_value(params)?;
            let block = (
                asked.line.as_str(),
                asked.language.as_deref(),
                asked.block.as_deref(),
            );
            let run = runs::run_line_for_user(&daemon, &asked.agent, block, &asked.read)
                .await
                .map_err(|not| match not {
                    runs::NotStarted::Changed => Failure::new(
                        "changed",
                        "the place changed since you read it: nothing ran",
                    ),
                    runs::NotStarted::Refused(why) => Failure::refused(why),
                })?;
            Ok(json!({"run": run_json(&daemon, &run)}))
        }
        "run.stop" => {
            let Name { run } = serde_json::from_value(params)?;
            stop(&daemon, &run).await
        }
        "run.restart" => {
            let Restart { run, read } = serde_json::from_value(params)?;
            restart(&daemon, &run, read.as_deref()).await
        }
        "run.dismiss" => {
            let Name { run } = serde_json::from_value(params)?;
            dismiss(&daemon, &run)
        }
        method => Err(Failure::new(
            "unknown-method",
            format!("unknown method `{method}`"),
        )),
    }
}

/// A run a list gives, with its last line and the lines its card shows.
type Found = (Run, String, Vec<String>);

/// A bounded number of store accesses, whatever the number of agents ever run (#1743): the tree's
/// agents by their parent, the daemon's and a project's runs by the runs alone, and what the runs
/// listed need of their agents in one read.
fn list(daemon: &Daemon, asked: List) -> Answer {
    crate::fits::made_place(asked.cursor.as_deref())?;
    // The tasks the user ran in a project, as the project page lists them.
    let users = |project: &str, ended: bool| -> Result<Vec<Found>, Failure> {
        let mut commands = Vec::new();
        for stored in daemon.read(|store| store.user_runs_of(project, ENDED_LISTED, TAIL_CHARS))? {
            if stored.state != RunState::Running && !ended {
                continue;
            }
            let (output, run) = match runs::view(daemon, &stored.id) {
                Some(view) if stored.state == RunState::Running => (view.output, view.run),
                _ => (stored.output.clone(), stored),
            };
            let tail = tail_lines(end_of(&output, TAIL_CHARS));
            commands.push((run, last_line(&output), tail));
        }
        Ok(commands)
    };
    // A running run as it goes on: the card of its call follows it, as the rail does.
    let going = |stored: Run| {
        runs::view(daemon, &stored.id).map(|view| {
            let tail = tail_lines(end_of(&view.output, TAIL_CHARS));
            (view.run, last_line(&view.output), tail)
        })
    };
    let ended_found = |stored: Vec<Run>| {
        stored.into_iter().map(|run| {
            let (last, tail) = (last_line(&run.output), tail_lines(&run.output));
            (run, last, tail)
        })
    };
    if asked.user {
        let Some(project) = &asked.project else {
            return Err(Failure::refused("user goes with project"));
        };
        return Ok(answer(&asked, shown(daemon, users(project, asked.ended)?)?));
    }
    let mut commands: Vec<Found> = Vec::new();
    match (&asked.tree, &asked.project) {
        (Some(agent), _) => {
            let Some((root, ids)) = daemon.read(|store| tree_of(store, agent))? else {
                return Err(Failure::new(
                    "not-found",
                    format!("there is no agent {agent}"),
                ));
            };
            // The commands of a session that ended go with it.
            let over = root.state.is_final();
            // The tasks the user ran in the session's place, from its rail or the project page.
            commands.extend(
                users(&root.project, asked.ended && !over)?
                    .into_iter()
                    .filter(|(run, ..)| run.workspace == root.workspace),
            );
            let running = daemon.read(|store| store.running_runs_of(&ids))?;
            commands.extend(running.into_iter().filter_map(going));
            if asked.ended && !over {
                let ended =
                    daemon.read(|store| store.ended_runs_of(&ids, ENDED_LISTED, TAIL_CHARS))?;
                commands.extend(ended_found(ended));
            }
        }
        (None, project) => {
            let running = daemon.read(Store::running_runs)?;
            let (agents, others): (Vec<Run>, Vec<Run>) =
                running.into_iter().partition(|run| run.agent.is_some());
            match project {
                // A project's list holds the tasks the user ran too, as the left tree marks them.
                Some(project) => commands.extend(users(project, asked.ended)?),
                // A service's run is no project's: the service methods show it.
                None => commands.extend(
                    others
                        .into_iter()
                        .filter(|run| !run.project.is_empty())
                        .filter_map(going),
                ),
            }
            // A caller of another machine stood in for here is none of this machine's agents.
            commands.extend(
                agents
                    .into_iter()
                    .filter(|run| run.agent.as_deref().is_some_and(|a| !a.contains('@')))
                    .filter(|run| project.as_ref().is_none_or(|p| &run.project == p))
                    .filter_map(going),
            );
            if asked.ended {
                let ended = daemon.read(|store| {
                    store.ended_agent_runs(project.as_deref(), ENDED_LISTED, TAIL_CHARS)
                })?;
                commands.extend(ended_found(ended));
            }
        }
    }
    Ok(answer(&asked, shown(daemon, commands)?))
}

/// The root of `agent`'s tree and the ids of its agents, ended ones too, in one query; `None`
/// when there is no such agent of this machine.
fn tree_of(store: &Store, agent: &str) -> flottille_core::Result<Option<(Agent, Vec<String>)>> {
    // A caller of another machine stood in for here is no agent of this machine's.
    if agent.contains('@') {
        return Ok(None);
    }
    let Some(mut root) = store.agent(agent)? else {
        return Ok(None);
    };
    for _ in 0..=DEPTH_LIMIT + 8 {
        let Some(parent) = root.parent_here() else {
            break;
        };
        match store.agent(parent)? {
            Some(parent) => root = parent,
            None => break,
        }
    }
    // The tree `agent.tree` shows: the sessions an agent of it leads are of it (#1887), so a
    // pilot's page lists what they run.
    let ids = store
        .tree_agents(&root.id)?
        .into_iter()
        .map(|agent| agent.id)
        .collect();
    Ok(Some((root, ids)))
}

/// The runs found as a list gives them: what they need of their agents and of the store, read at
/// once.
/// The runs listed, as many as fit in one answer (`fits`): the running ones by pages, by their
/// start.
fn answer(asked: &List, mut commands: Vec<Value>) -> Value {
    if !asked.ended {
        let page = crate::fits::page(
            commands,
            asked.cursor.as_deref(),
            |run| {
                crate::fits::made_at(
                    run["started_at"].as_u64().unwrap_or(0),
                    run["run"].as_str().unwrap_or_default(),
                )
            },
            Value::clone,
        );
        return crate::fits::answer("commands", page);
    }
    let more = crate::fits::fit(&mut commands, 0, crate::fits::Keep::First);
    json!({"commands": commands, "more": more})
}

fn shown(daemon: &Daemon, found: Vec<Found>) -> Result<Vec<Value>, Failure> {
    let (agents, stopped_by, blocks) = daemon.read(|store| {
        let mut agents: HashMap<String, Option<Agent>> = HashMap::new();
        let mut blocks = HashMap::new();
        let mut stopped_by = HashMap::new();
        for (run, ..) in &found {
            let mut id = run.agent.clone();
            // The run's agent, and its ancestors up to its root, each read once.
            for _ in 0..=DEPTH_LIMIT + 8 {
                let Some(at) = id.take() else { break };
                if !agents.contains_key(&at) {
                    let agent = store.agent(&at)?;
                    agents.insert(at.clone(), agent);
                }
                id = agents[&at]
                    .as_ref()
                    .and_then(|agent| agent.parent_here())
                    .map(str::to_owned);
            }
            if run.by_user {
                blocks.insert(run.id.clone(), store.run_block(&run.id)?);
            }
            if run.state != RunState::Running {
                stopped_by.insert(run.id.clone(), store.run_stopped_by(&run.id)?);
            }
        }
        Ok((agents, stopped_by, blocks))
    })?;
    let root_of = |agent: &str| {
        let mut id = agent;
        for _ in 0..=DEPTH_LIMIT + 8 {
            match agents
                .get(id)
                .and_then(Option::as_ref)
                .and_then(Agent::parent_here)
            {
                Some(parent) => id = parent,
                None => break,
            }
        }
        id.to_owned()
    };
    Ok(found
        .into_iter()
        .map(|(run, last_line, tail)| {
            // A caller of another machine stood in for here has no place of this machine's.
            let agent = run
                .agent
                .as_deref()
                .filter(|id| !id.contains('@'))
                .and_then(|id| agents.get(id)?.as_ref());
            let stopped = stopped_by.get(&run.id).cloned().flatten();
            let block = blocks.get(&run.id).cloned().unwrap_or((None, 1));
            let by = runs::stopped_by_stored(&run, stopped.as_deref());
            let mut shown = run_json_by(&run, by, block);
            shown["root"] = run.agent.as_deref().map(root_of).into();
            shown["project"] = run.project.clone().into();
            shown["workspace"] = workspace_of(agent, &run).into();
            shown["last_line"] = last_line.into();
            shown["tail"] = tail.into();
            // What it needs that stopped while it runs.
            shown["needs_stopped"] = runs::needs_stopped(daemon, &run.id).into();
            shown
        })
        .collect())
}

/// The workspace a run is in: its agent's, or the one the user ran it from; `None` for the
/// project folder.
pub(crate) fn workspace_of(agent: Option<&Agent>, run: &Run) -> Option<String> {
    match agent {
        Some(agent) => agent.workspace.clone(),
        None => run.workspace.clone(),
    }
}

fn output(daemon: &Daemon, asked: Output) -> Answer {
    let tail = asked.tail.unwrap_or(TAIL_LINES);
    if !(1..=TAIL_LINES_MAX).contains(&tail) {
        return Err(Failure::refused(format!(
            "tail must be 1 to {TAIL_LINES_MAX} lines"
        )));
    }
    let view = runs::view(daemon, &asked.run).ok_or_else(|| not_found(&asked.run))?;
    let lines: Vec<&str> = view.output.lines().collect();
    let from = lines.len().saturating_sub(tail);
    let mut shown = run_json(daemon, &view.run);
    shown["output"] = lines[from..].join("\n").into();
    shown["earlier"] = (from > 0 || view.cut).into();
    Ok(shown)
}

/// What a block of a message would run, where, and why it would not: read by the very code that
/// starts it.
async fn check(daemon: &Daemon, asked: &Line) -> Answer {
    let agent = asked.agent.as_str();
    let read = runs::read_user_line(daemon, agent, &asked.line, asked.language.as_deref()).await;
    let read = read.map_err(Failure::refused)?;
    // A shell is no command of the block's: its text is said instead.
    let read_commands: &[runs::UserCommand] = match read.shell {
        Some(_) => &[],
        None => &read.commands[..],
    };
    let commands: Vec<Value> = read_commands
        .iter()
        .map(|command| json!({"words": command.words, "folder": read.shown(&command.folder)}))
        .collect();
    // A window that knows one command only reads `words`: never the first of several, nor a shell.
    let words = match read_commands {
        [one] => &one.words[..],
        _ => &[],
    };
    let in_place = read.in_place();
    let last = match asked.block.as_deref() {
        Some(block) => daemon.read(|store| store.last_run_of_block(agent, block))?,
        None => None,
    };
    let last = last.map(|run| {
        // One that runs says what it wrote so far, as `run.list` does.
        let output = runs::view(daemon, &run.id).map_or(run.output.clone(), |view| view.output);
        let mut shown = run_json(daemon, &run);
        shown["last_line"] = last_line(&output).into();
        shown["tail"] = tail_lines(end_of(&output, TAIL_CHARS)).into();
        shown
    });
    Ok(json!({
        "words": words,
        "commands": commands,
        "shell": read.shell,
        "folder": read.shown(&read.folder),
        "project": Some(&read.place.project).filter(|name| in_place && !name.is_empty()),
        "workspace": read.place.workspace.as_ref().filter(|_| in_place),
        "machine": read.machine,
        "refused": read.refused,
        "last": last,
    }))
}

/// Stops the run, all its process group, and answers once it ended. The agent that started it, if
/// one did, is told it was the user.
async fn stop(daemon: &Arc<Daemon>, id: &str) -> Answer {
    runs::view(daemon, id).ok_or_else(|| not_found(id))?;
    // One that ended may be starting again, which this stops too.
    runs::stop_by_user(daemon, id).await;
    let view = runs::view(daemon, id).ok_or_else(|| not_found(id))?;
    Ok(json!({"run": run_json(daemon, &view.run)}))
}

/// Stops the run if it runs and starts its line again in its place; answers with the new run. A
/// task that changed since the run was allowed is said first, and runs once `read` quotes it.
async fn restart(daemon: &Arc<Daemon>, id: &str, read: Option<&str>) -> Answer {
    let view = runs::view(daemon, id).ok_or_else(|| not_found(id))?;
    let (run, notice) = runs::restart_by_user(daemon, &view.run, read)
        .await
        .map_err(|not| match not {
            runs::NotRestarted::Changed { what, says, read } => Failure::new(
                "changed",
                format!(
                    "{what} changed since run {id} was allowed, so it was not restarted. {}",
                    says.join(". ")
                ),
            )
            .with_data(json!({"says": says, "read": read})),
            runs::NotRestarted::Refused(why) => Failure::refused(why),
        })?;
    Ok(json!({"run": run_json(daemon, &run), "notice": notice}))
}

fn dismiss(daemon: &Daemon, id: &str) -> Answer {
    let run = daemon
        .read(|store| store.run(id))?
        .ok_or_else(|| not_found(id))?;
    if run.state == RunState::Running {
        return Err(Failure::refused(format!(
            "run {id} is still running: stop it first"
        )));
    }
    daemon.write(|store| {
        let event = store.dismiss_run(
            id,
            (
                "run.dismissed",
                json!({"agent": run.agent, "project": run.project, "run": id}),
            ),
        )?;
        Ok(((), event))
    })?;
    Ok(json!({"run": id}))
}

fn not_found(id: &str) -> Failure {
    Failure::new("not-found", format!("there is no run {id}"))
}

/// A run as the clients read it, without its output.
fn run_json(daemon: &Daemon, run: &Run) -> Value {
    let block = daemon.read(|store| store.run_block(&run.id));
    run_json_by(
        run,
        runs::stopped_by(daemon, run),
        block.unwrap_or((None, 1)),
    )
}

/// A run as the run methods give it, `stopped_by`, its block and how many of its commands were
/// started read already.
fn run_json_by(
    run: &Run,
    stopped_by: Option<&'static str>,
    (block, begun): (Option<String>, usize),
) -> Value {
    json!({
        "run": run.id,
        "agent": run.agent,
        "project": run.project,
        "name": run.name,
        "line": run.line,
        "by_user": run.by_user,
        "block": block,
        "begun": begun,
        "folder": run.folder,
        "state": run.state.as_str(),
        "exit_code": run.exit_code,
        "signal": run.signal,
        "stopped_by": stopped_by,
        "started_at": run.started_at,
        "ended_at": run.ended_at,
        "ready": run.ready.map(|ready| ready.as_str()),
        "url": run.url,
        "url_error": run.url_error,
    })
}

/// The last `chars` characters of an output, or all of it.
fn end_of(output: &str, chars: usize) -> &str {
    let count = output.chars().count();
    match count.checked_sub(chars) {
        Some(skip) if skip > 0 => {
            let from = output.char_indices().nth(skip).map_or(0, |(at, _)| at);
            &output[from..]
        }
        _ => output,
    }
}

/// The last lines of the end of an output, to the card's size. An output cut by the store's
/// tail starts mid-line: that piece is left out.
fn tail_lines(tail: &str) -> Vec<String> {
    let mut lines: Vec<&str> = tail.trim_end().lines().collect();
    if tail.chars().count() >= TAIL_CHARS && !lines.is_empty() {
        lines.remove(0);
    }
    let from = lines.len().saturating_sub(CARD_LINES);
    lines[from..]
        .iter()
        .map(|line| line.chars().take(LAST_LINE_CHARS).collect())
        .collect()
}

/// The last line of the output with something on it, as the program wrote it.
pub(crate) fn last_line(output: &str) -> String {
    // A line redrawn in place ends with its last state: the window keeps what follows `\r`.
    let line = output
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default()
        .trim_end();
    line.chars().take(LAST_LINE_CHARS).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tail_is_the_last_lines_without_the_piece_the_cut_left_at_its_start() {
        assert_eq!(tail_lines("one\ntwo\n"), ["one", "two"]);
        assert!(tail_lines("").is_empty());
        let cut = format!("rest of a line\nwhole\n{}", "x".repeat(TAIL_CHARS));
        let lines = tail_lines(&cut);
        assert_eq!(lines[0], "whole", "{lines:?}");
        let many: String = (0..30).map(|n| format!("l{n}\n")).collect();
        let lines = tail_lines(&many);
        assert_eq!((lines.len(), lines[0].as_str()), (CARD_LINES, "l10"));
    }

    #[test]
    fn the_last_line_is_the_last_with_something_on_it_cut_to_a_length() {
        assert_eq!(last_line("one\ntwo \n\n  \n"), "two");
        assert_eq!(last_line(""), "");
        assert_eq!(
            last_line(&"x".repeat(LAST_LINE_CHARS + 50)).chars().count(),
            LAST_LINE_CHARS
        );
    }
}
