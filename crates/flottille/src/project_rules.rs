//! The rules of a project as an agent that works elsewhere gets them (`docs/projects.md`, "Rules"):
//! a bot, which has no project of its own, with its first call in each (`docs/bots.md`, "The rules
//! of its projects"), and a session that asks for those of another project.
//!
//! What a bot was given is kept for its process (`mcp::Server`), here for every project, one of
//! another machine included: that machine only says the rules, and whether a call writes.

use std::sync::Arc;

use flottille_core::project::Project;
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::gate::Verdict;
use crate::mcp::{Grant, Outcome};
use crate::place::Place;

/// The rules of a project in words, and what tells them from what they were: empty for a project
/// that has none of its own, whose agents follow the global ones alone.
pub struct Said {
    pub text: String,
    pub digest: String,
}

/// The project a bot's call acts in.
pub struct Acts {
    pub project: String,
    /// The machine it is on, its key as hex and its name, when it is another.
    pub machine: Option<(String, String)>,
    /// The call reads the rules themselves.
    pub asks: bool,
}

/// What the machine that has a project says of its rules before a call that may write there.
pub struct There {
    pub said: Said,
    pub writes: bool,
}

/// The rules of `project`, of this machine, as `grant`'s agent reads them: its own text, whether it
/// adds to the global one, and the rule files of its repositories, by name.
pub fn said(daemon: &Daemon, grant: &Grant, project: &Project) -> Said {
    let (rules, _) = crate::rules::resolved(&daemon.paths, project);
    let own = rules.own.trim();
    let name = &project.name;
    let place = Place::main(project, project.folder.clone());
    let files = crate::roles::rule_files(&project.folder, &place.repositories);
    let bot = crate::bots::acts_as_bot(daemon, &grant.agent);
    let away = crate::across::is_stand_in(&grant.agent);
    let global = match bot {
        true => "the global rules (\"How to work\" in your instructions)",
        false => "the global rules (\"How to work\")",
    };
    let holds = match (rules.alone, own.is_empty()) {
        (true, false) => format!("They stand alone: {global} do not hold in {name}."),
        (true, true) => format!("It has none, and {global} do not hold in {name}."),
        (false, false) => format!("They add to {global}."),
        (false, true) => format!("It has none of its own: {global} hold."),
    };
    let mut text = format!("# The rules of {name}\n\n{holds}");
    if !own.is_empty() {
        text.push_str(&format!("\n\n{own}"));
    }
    if !files.is_empty() {
        text.push_str(
            "\n\nThe rule files of its repositories, which its own sessions are given whole; read \
             them before you write there:",
        );
        let machine = away
            .then(|| crate::across::own_name(daemon))
            .flatten()
            .map(|own| format!(", \"machine\": {}", json!(own)))
            .unwrap_or_default();
        for file in &files {
            let how = match (bot, away) {
                (true, _) => format!(
                    ": fs_read {{\"project\": {}{machine}, \"path\": {}}}",
                    json!(name),
                    json!(file)
                ),
                (false, false) => format!(
                    ": fs_read {{\"path\": {}}}",
                    json!(project.folder.join(file))
                ),
                // A session reads no file of another machine: one of that project does.
                (false, true) => String::new(),
            };
            text.push_str(&format!("\n- {file}{how}"));
        }
    }
    let digest = match own.is_empty() && !rules.alone && files.is_empty() {
        true => String::new(),
        false => crate::files::sha256(text.as_bytes()),
    };
    Said { text, digest }
}

/// [`said`] of the project named `project` of this machine.
pub fn said_of(daemon: &Daemon, grant: &Grant, project: &str) -> Option<Said> {
    let project = crate::projects::load_project(daemon, project).ok()?;
    Some(said(daemon, grant, &project))
}

/// Whether `grant` reads the rules of a project its agent does not work in.
pub fn of_another(daemon: &Daemon, grant: &Grant) -> bool {
    crate::across::is_stand_in(&grant.agent)
        || daemon
            .read(|store| store.agent(&grant.agent))
            .ok()
            .flatten()
            .is_some_and(|agent| agent.project != grant.place.project)
}

/// Whether a call writes something others read: the gate holds it for the judge or the user in the
/// mode that asks, and it is no read. A session launched with `machine` is judged there: a write
/// all the same.
pub fn writes(tool: &str, args: &Value, verdict: &Verdict) -> bool {
    !crate::routines::reads(tool, args)
        && match verdict {
            Verdict::Ask(_) => true,
            Verdict::Allow => tool == "agent_launch" && crate::tree::starts_session(args),
            Verdict::Deny(_) => false,
        }
}

/// Whether the bot's process was given the rules of the project of `acts`.
fn known(daemon: &Daemon, grant: &Grant, acts: &Acts) -> bool {
    daemon
        .mcp
        .rules_given(&grant.agent, acts)
        .is_some_and(|digest| !digest.is_empty())
}

/// Whether a call in a project of this machine waits for its rules: the first of the bot's process
/// there, and one that writes.
pub fn waits(
    daemon: &Daemon,
    grant: &Grant,
    acts: &Acts,
    tool: &str,
    args: &Value,
    verdict: &Verdict,
) -> bool {
    acts.machine.is_none()
        && writes(tool, args, verdict)
        && !known(daemon, grant, acts)
        && said_of(daemon, grant, &acts.project).is_some_and(|said| !said.digest.is_empty())
}

/// What the machine of the project of `acts` says of its rules before a call that is no read, while
/// the bot has not been given them; `None` for any other call, and when that machine cannot say (one
/// of before).
pub async fn first_there(
    daemon: &Daemon,
    grant: &Grant,
    acts: &Acts,
    tool: &str,
    args: &Value,
) -> Option<There> {
    let machine = acts.machine.as_ref()?;
    if acts.asks || crate::routines::reads(tool, args) || known(daemon, grant, acts) {
        return None;
    }
    crate::across::rules_there(daemon, grant, tool, args, machine).await
}

/// What a write that waits for the rules of `project` is answered with, the rules after it.
pub fn held_back(project: &str) -> Outcome {
    Outcome::Refused(format!(
        "not done yet: this is your first write in {project}, and its rules come before it, \
         below. Read them, then make the call again as they say: it goes through then."
    ))
}

/// The rules the answer of the bot's call ends with: once for its process, and again when they
/// changed. `there` is what their machine said before the call, `heard` the digest its answer
/// carried.
pub async fn given(
    daemon: &Daemon,
    grant: &Grant,
    acts: &Acts,
    (tool, args): (&str, &Value),
    there: Option<There>,
    heard: Option<String>,
) -> Option<String> {
    let said = match (&acts.machine, there) {
        (None, _) => said_of(daemon, grant, &acts.project)?,
        (Some(_), Some(there)) => there.said,
        (Some(machine), None) => {
            let digest = heard?;
            let had = daemon.mcp.rules_given(&grant.agent, acts);
            if had.as_ref() == Some(&digest) {
                return None;
            }
            // Read by the call itself, or none and none before: nothing more to ask.
            match acts.asks || (digest.is_empty() && had.is_none()) {
                true => Said {
                    text: String::new(),
                    digest,
                },
                false => {
                    crate::across::rules_there(daemon, grant, tool, args, machine)
                        .await?
                        .said
                }
            }
        }
    };
    let had = daemon.mcp.give_rules(&grant.agent, acts, &said.digest);
    if acts.asks || had.as_ref() == Some(&said.digest) {
        return None;
    }
    match (had.is_some_and(|had| !had.is_empty()), said.digest.as_str()) {
        (false, "") => None,
        (false, _) => Some(said.text),
        (true, _) => Some(format!(
            "The rules of {} changed since you were given them: these replace them.\n\n{}",
            acts.project, said.text
        )),
    }
}

/// What this machine says of the rules of a project of its own to the machine of a bot, before the
/// call `tool` with `args` the bot, stood in for by `grant`, makes there.
pub async fn asked_here(
    daemon: &Arc<Daemon>,
    grant: &Arc<Grant>,
    tool: &str,
    args: &Value,
) -> Result<Value, String> {
    if let Some(why) = crate::bots::refusal(daemon, &grant.agent, tool, args) {
        return Err(why);
    }
    let named = crate::bots::project_named(tool, args).map(str::to_owned);
    let (placed, args) = match crate::bots::placed(daemon, grant, tool, args) {
        Some((placed, args)) => (Arc::new(placed), args),
        None => (grant.clone(), args.clone()),
    };
    let said = named
        .and_then(|project| said_of(daemon, grant, &project))
        .ok_or_else(|| "refused: this call names no project".to_owned())?;
    let masks = crate::mcp::Masks::read(&placed.place).await?;
    let (verdict, _) = crate::mcp::judged_off(daemon, &placed, tool, &args).await;
    Ok(json!({
        "rules": {"text": masks.text(&said.text), "digest": said.digest},
        "writes": writes(tool, &args, &verdict),
    }))
}
