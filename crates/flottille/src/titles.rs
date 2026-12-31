//! A session's title (`docs/tools.md`, "The session's title"): its root's agent names it with
//! `session_title` during its first turn and may correct it while the user has not named it; the
//! user renames it (`agent.rename`), and the user's title always wins. An agent calls it on its
//! own only in its first turn, so a call in a later turn the user started answers them and is
//! their rename (#1788).
//! Until either, the session keeps the first line of its first message that says its work, or of
//! the first later one of the user that does. A child's title is its `agent_launch` title.
//!
//! The title a session is shown with is decided here alone ([`shown`]) and given to every client
//! as `shown_title` (#2502).
//!
//! The user may say how titles are made, in a title rule (#1889): one for every project
//! (`new_session_title_rule` of `providers.toml`), replaced by a project's own (`title_rule` of its
//! file). A root reads it beside its title guidance and an agent that launches reads it in
//! `agent_launch`'s guide, never in a listed description; the limits above stay whatever it says.

use std::collections::HashMap;
use std::sync::Arc;

use flottille_core::agent::Agent;
use flottille_core::secrets;
use flottille_protocol::titles::{given, title_in, title_of};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::mcp::{Grant, Outcome, arguments};
use crate::projects::Failure;

/// What an agent's title holds at most, in characters.
pub const LONGEST: usize = 60;
/// How many words an agent's title holds.
pub const WORDS: std::ops::RangeInclusive<usize> = 3..=8;

/// Who named a session.
pub const BY_AGENT: &str = "agent";
pub const BY_USER: &str = "user";

/// A title the agent gave, trimmed, or why it is refused.
pub fn checked(title: &str) -> Result<String, String> {
    let title = title.trim();
    if title.contains(['\n', '\r']) {
        return Err("a title is one line: give it without a line break".to_owned());
    }
    let chars = title.chars().count();
    if chars > LONGEST {
        return Err(format!(
            "a title is at most {LONGEST} characters, this one has {chars}: say the work in fewer \
             words"
        ));
    }
    let words = title.split_whitespace().count();
    if !WORDS.contains(&words) {
        return Err(format!(
            "a title is {} to {} words, this one has {words}: say the work, as \"Rework the \
             login page\"",
            WORDS.start(),
            WORDS.end()
        ));
    }
    Ok(title.to_owned())
}

/// A title rule the user wrote, trimmed, none when empty, or why it is refused
/// (`flottille_core::provider::check_title_rule`).
pub fn checked_rule(rule: &str) -> Result<Option<String>, Failure> {
    flottille_core::provider::check_title_rule(rule).map_err(Failure::refused)
}

/// The title rule in force for the sessions of `project`: its own, else the user's for every
/// project, masked as the instructions it goes into; none when neither is set.
pub fn rule_in_force(
    daemon: &Daemon,
    project: &flottille_core::project::Project,
) -> Option<String> {
    let rule = project.title_rule.clone().or_else(|| {
        flottille_core::provider::Settings::load(&daemon.paths)
            .ok()?
            .new_session_title_rule
    })?;
    Some(secrets::mask(&rule, &std::env::vars_os().collect()))
}

/// What `agent_launch`'s guide says of the rule in force, after its text.
pub fn launch_guidance(rule: &str) -> String {
    format!(
        "The user's rule for titles, for the title you give (a session's or a helper's), within \
         its few words: {}.",
        rule.trim_end_matches('.')
    )
}

/// For each session whose first message says no work: the last of its prompts looked through, and
/// the title one of them gave (`""` while none did). A title found never changes, so each prompt is
/// read once while the daemon runs, however often the sessions are listed.
pub type Later = crate::locks::Lock<HashMap<String, (u64, String)>>;

/// The title each of `agents` that is a session is shown with, by its id, `""` while nothing says
/// its work: the one it was given (`flottille_protocol::titles::given`), else the one its first
/// message gives, masked, else the one a later message of the user does. A child and a bot are
/// none.
pub(crate) fn shown<'a>(
    daemon: &Daemon,
    agents: impl IntoIterator<Item = &'a Agent>,
) -> flottille_core::Result<HashMap<String, String>> {
    let mut titles = HashMap::new();
    let mut silent = Vec::new();
    let mut known = None;
    for agent in agents {
        if !is_session(agent) {
            continue;
        }
        let title = match given_to(agent) {
            Some(title) => title.to_owned(),
            None => match title_of(agent.brief.as_deref().unwrap_or_default()) {
                title if title.is_empty() => {
                    silent.push(agent.id.clone());
                    continue;
                }
                title => known
                    .get_or_insert_with(|| {
                        secrets::Secrets::new(&std::env::vars_os().collect(), &[])
                    })
                    .mask(&title),
            },
        };
        titles.insert(agent.id.clone(), title);
    }
    if silent.is_empty() {
        return Ok(titles);
    }
    let mut later: Vec<(String, (u64, String))> = {
        let kept = daemon.agents.later_titles.lock().unwrap();
        silent
            .into_iter()
            .map(|id| {
                let read = kept.get(&id).cloned().unwrap_or_default();
                (id, read)
            })
            .collect()
    };
    daemon.read(|store| {
        for (id, (upto, title)) in later.iter_mut().filter(|(_, (_, title))| title.is_empty()) {
            let (found, last) =
                store.first_in_agent_events(id, "agent.prompted", *upto, |data| {
                    title_in(data["text"].as_str().unwrap_or_default())
                })?;
            *upto = last;
            *title = found.unwrap_or_default();
        }
        Ok(())
    })?;
    daemon
        .agents
        .later_titles
        .lock()
        .unwrap()
        .extend(later.iter().cloned());
    titles.extend(later.into_iter().map(|(id, (_, title))| (id, title)));
    Ok(titles)
}

/// The title the session `agent` is shown with as the turn `prompt` starts, for the clients that
/// follow the events alone; `None` for one that was given a title, and while nothing says its work.
pub(crate) fn as_prompted(daemon: &Daemon, agent: &str, prompt: &str) -> Option<String> {
    let agent = daemon.read(|store| store.agent(agent)).ok().flatten()?;
    if !is_session(&agent) || given_to(&agent).is_some() {
        return None;
    }
    shown(daemon, [&agent])
        .ok()?
        .remove(&agent.id)
        .filter(|title| !title.is_empty())
        .or_else(|| title_in(prompt))
}

fn is_session(agent: &Agent) -> bool {
    agent.parent_here().is_none() && agent.role != crate::roles::BOT.name
}

fn given_to(agent: &Agent) -> Option<&str> {
    given(
        agent.title.as_deref(),
        agent.titled_by.is_some(),
        agent.launched_by.as_deref(),
        agent.detached_from.is_some(),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    title: String,
}

/// `session_title`: the root's agent names its session, unless the user named it. Called in a
/// later turn the user started it answers them: the title is theirs, as `agent.rename` sets it.
pub fn session_title(daemon: &Arc<Daemon>, grant: &Grant, args: Value) -> Outcome {
    let asked: Asked = match arguments("session_title", args) {
        Ok(asked) => asked,
        Err(outcome) => return outcome,
    };
    let agent = match daemon.read(|store| store.agent(&grant.agent)) {
        Ok(Some(agent)) => agent,
        Ok(None) => return Outcome::Failed(format!("there is no agent {}", grant.agent)),
        Err(error) => return Outcome::Failed(error.to_string()),
    };
    if agent.is_child() {
        return Outcome::Refused(
            "refused: a helper's title is the one its parent gave it with agent_launch".to_owned(),
        );
    }
    let by = match answers_the_user(daemon, &agent.id) {
        Ok(true) => BY_USER,
        Ok(false) => BY_AGENT,
        Err(error) => return Outcome::Failed(error.to_string()),
    };
    if by == BY_AGENT
        && let Some(refused) = user_named(&agent)
    {
        return refused;
    }
    if by == BY_AGENT && crate::routines::speaks_by_result(daemon, &agent) {
        return Outcome::Refused(
            "refused: this session is a run of a routine and goes by its name: do not title it"
                .to_owned(),
        );
    }
    let title = match checked(&asked.title) {
        Ok(title) => crate::mcp::masked(&title, &grant.place),
        Err(why) => return Outcome::Invalid(format!("refused: {why}")),
    };
    let titled = daemon.write(|store| {
        let event = store.retitle_agent(&agent.id, &title, by)?;
        Ok((event.is_some(), event))
    });
    match titled {
        Ok(true) => Outcome::Done(format!("The session is titled \"{title}\".")),
        // The user named it between the read and the write: their title holds.
        Ok(false) => match daemon.read(|store| store.agent(&agent.id)) {
            Ok(Some(now)) => {
                user_named(&now).unwrap_or_else(|| Outcome::Failed("not titled".into()))
            }
            _ => Outcome::Failed(format!("there is no agent {}", agent.id)),
        },
        Err(error) => Outcome::Failed(error.to_string()),
    }
}

/// Whether a call of the agent now answers the user: the turn it is made in was started by a
/// message of the user (the last prompt holds a delivery of kind `user`), and a turn before it ended normally. A turn a wake, a report, a pilot's message, a
/// routine or a resume started is the agent's own, and so is one that follows a first turn that
/// never finished (`interrupted`, `failed`, `cancelled`): it has not had its first turn yet.
fn answers_the_user(daemon: &Arc<Daemon>, agent: &str) -> flottille_core::Result<bool> {
    let prompted = daemon.read(|store| store.last_agent_events(agent, "agent.prompted", 1))?;
    let Some(deliveries) = prompted
        .first()
        .and_then(|prompted| prompted.data["deliveries"].as_array())
    else {
        return Ok(false);
    };
    let mut from_the_user = false;
    for id in deliveries.iter().filter_map(Value::as_str) {
        let delivery = daemon.read(|store| store.delivery(id))?;
        from_the_user |= delivery.is_some_and(|delivery| delivery.kind == "user");
    }
    match from_the_user {
        true => daemon.read(|store| store.has_finished_a_turn(agent)),
        false => Ok(false),
    }
}

/// The refusal of an agent's title once the user named the session.
fn user_named(agent: &Agent) -> Option<Outcome> {
    (agent.titled_by.as_deref() == Some(BY_USER)).then(|| {
        Outcome::Refused(format!(
            "refused: the user named this session \"{}\", and the user's title stays: do not \
             title it again",
            agent.title.as_deref().unwrap_or_default()
        ))
    })
}

/// `agent.rename`: the user names a session; their title always wins over its agent's.
pub fn rename(daemon: &Arc<Daemon>, agent: &Agent, title: &str) -> Result<Value, Failure> {
    let title = title.trim();
    if title.is_empty() {
        return Err(Failure::new("invalid-params", "a title cannot be empty"));
    }
    if title.contains(['\n', '\r']) {
        return Err(Failure::new(
            "invalid-params",
            "a title is one line: give it without a line break",
        ));
    }
    let title = secrets::mask(title, &std::env::vars_os().collect());
    daemon.write(|store| Ok(((), store.retitle_agent(&agent.id, &title, BY_USER)?)))?;
    Ok(json!({"agent": agent.id, "title": title, "by": BY_USER}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_child_of_another_machine_s_agent_titles_no_session_even_given_the_tool() {
        let dir = tempfile::tempdir().unwrap();
        let child = crate::tree::tests::a_child_of_another_machine();
        let daemon = crate::tree::tests::a_daemon_with(dir.path(), &child);
        let grant = Grant {
            agent: child.id.clone(),
            epoch: 0,
            tools: Vec::new(),
            place: crate::place::Place {
                project: "app".into(),
                workspace: None,
                root: dir.path().into(),
                repositories: Vec::new(),
                branch: String::new(),
                variables: Default::default(),
                home: None,
            },
            launched: false,
        };

        let outcome = session_title(&daemon, &grant, json!({"title": "Rework the login page"}));

        assert!(
            matches!(&outcome, Outcome::Refused(why) if why.contains("a helper's title")),
            "refused as a helper's"
        );
        let kept = daemon
            .read(|store| store.agent(&child.id))
            .unwrap()
            .unwrap();
        assert_eq!(kept.title, child.title);
    }
}
