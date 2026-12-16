//! A session's title (`docs/tools.md`, "The session's title"): its root's agent names it with
//! `session_title` during its first turn and may correct it while the user has not named it; the
//! user renames it (`agent.rename`), and the user's title always wins. An agent calls it on its
//! own only in its first turn, so a call in a later turn the user started answers them and is
//! their rename (#1788).
//! Until either, the session keeps the first line of its first message. A child's title is its
//! `agent_launch` title.
//!
//! The user may say how titles are made, in a title rule (#1889): one for every project
//! (`new_session_title_rule` of `providers.toml`), replaced by a project's own (`title_rule` of its
//! file). A root reads it beside its title guidance and an agent that launches reads it in
//! `agent_launch`'s guide, never in a listed description; the limits above stay whatever it says.

use std::sync::Arc;

use flottille_core::agent::Agent;
use flottille_core::secrets;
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

/// What a title rule holds at most, in characters: it rides in every root's instructions.
pub const RULE_LONGEST: usize = 500;

/// A title rule the user wrote, trimmed, none when empty, or why it is refused.
pub fn checked_rule(rule: &str) -> Result<Option<String>, Failure> {
    let rule = rule.trim();
    if rule.contains(['\n', '\r']) {
        return Err(Failure::refused(
            "a title rule is one line: write it without a line break".to_owned(),
        ));
    }
    if rule.chars().count() > RULE_LONGEST {
        return Err(Failure::refused(format!(
            "a title rule is at most {RULE_LONGEST} characters"
        )));
    }
    Ok(Some(rule.to_owned()).filter(|rule| !rule.is_empty()))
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
        "The user's rule for titles, for the title you give (led, handed or a child), within its \
         few words: {}.",
        rule.trim_end_matches('.')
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
            "refused: a child's title is the one its parent gave it with agent_launch".to_owned(),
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
/// message of the user (the last prompt holds a delivery of kind `user`, as `agents::cut_message`
/// reads it), and a turn before it ended normally. A turn a wake, a report, a pilot's message, a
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
            matches!(&outcome, Outcome::Refused(why) if why.contains("a child's title")),
            "refused as a child's"
        );
        let kept = daemon
            .read(|store| store.agent(&child.id))
            .unwrap()
            .unwrap();
        assert_eq!(kept.title, child.title);
    }
}
