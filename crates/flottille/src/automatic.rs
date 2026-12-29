//! The pull request a session is subscribed to without asking (`docs/design.md` §5.6): the one it
//! opens (`forge create`, `forge::created`), and its own opened another way, seen by the rounds of
//! the items as `item.opened` on its workspace's branch. Always, from people only, to every event
//! of it, until it is merged or closed. Only a session is: a root, led or handed, never a child nor
//! an extension's agents.

use std::sync::Arc;

use flottille_core::agent::Agent;
use flottille_core::approval;
use flottille_core::store::now_ms;
use flottille_core::subscription::Subscription;
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::subscriptions;

/// The kind of the delivery that says a subscription started on its own.
pub const KIND: &str = "autosubscriptions";

/// The events it waits for: all of a pull request's.
pub fn events() -> Vec<String> {
    crate::forge::EVENTS.map(str::to_owned).to_vec()
}

/// Whether the agent is one it subscribes: a session (a root, led or handed), never a child nor an
/// extension's agent, which have a parent, nor a child an agent of another machine launched, which
/// has none here and is below the root.
fn is_session(agent: &Agent) -> bool {
    agent.parent_here().is_none() && agent.depth == 0 && !agent.state.is_final()
}

/// The sessions working in the workspace `workspace` of `project`.
fn sessions_in(daemon: &Daemon, project: &str, workspace: &str) -> Vec<Agent> {
    daemon
        .read(|store| store.agents())
        .unwrap_or_default()
        .into_iter()
        .filter(|agent| {
            agent.project == project
                && agent.workspace.as_deref() == Some(workspace)
                && is_session(agent)
        })
        .collect()
}

/// What it says where it starts: its events in words, the end of the pull request said by `until`.
pub fn pull_sentence(tool: &str) -> String {
    format!(
        "You are subscribed to it until it is merged or closed: checks, approvals, reviews, \
         people's comments. {tool}unsubscribe to stop."
    )
}

/// Hears the events of a round of the items, just stored: each pull request seen opening is
/// looked at.
pub fn heard(daemon: &Arc<Daemon>, events: &[(&'static str, Value)]) {
    for (_, data) in events.iter().filter(|(name, _)| *name == "item.opened") {
        pull_opened(daemon, data);
    }
}

/// A pull request opened on the branch of a session's workspace another way than its `forge create`
/// subscribes the sessions there, and tells them.
fn pull_opened(daemon: &Arc<Daemon>, data: &Value) {
    if data["kind"] != "pull" {
        return;
    }
    let (Some(project), Some(key), Some(repository)) = (
        data["project"].as_str(),
        data["key"].as_str(),
        data["repository"].as_str(),
    ) else {
        return;
    };
    let filter = flottille_core::item::Filter {
        kind: Some("pull".to_owned()),
        ..Default::default()
    };
    let Some(pull) = daemon
        .read(|store| store.items(project, &filter))
        .ok()
        .into_iter()
        .flatten()
        .find(|pull| pull.key == key && pull.repository == repository)
    else {
        return;
    };
    let head = pull.details["head"].as_str().unwrap_or_default().to_owned();
    // One an agent opens, or reads to subscribe to, is its own call's to subscribe.
    if head.is_empty() || crate::forge::owned(daemon, project, repository, &head) {
        return;
    }
    let Ok(number) = key.parse::<u64>() else {
        return;
    };
    if matches!(pull.state.as_str(), "merged" | "closed") {
        return;
    }
    let Ok(workspaces) = daemon.read(|store| store.workspaces(Some(project))) else {
        return;
    };
    for workspace in crate::forge::workspaces_of(&pull, workspaces) {
        let target = json!({"project": project, "repository": repository, "number": number,
            "head": head, "base": pull.details["base"], "workspace": workspace.name});
        for session in sessions_in(daemon, project, &workspace.name) {
            let theirs = subscriptions::of(daemon, &session.id);
            if theirs
                .iter()
                .any(|s| s.source == "forge" && crate::forge::same_pull(&s.target, &target))
            {
                continue;
            }
            let subscription = new(&session.id, target.clone());
            if subscriptions::subscribe(daemon, &subscription).is_err() {
                continue;
            }
            crate::deliveries::deliver(
                daemon,
                &session.id,
                KIND,
                None,
                &format!(
                    "The {} was opened on your branch {head} outside Flottille. {}",
                    crate::forge::target_named(&target),
                    pull_sentence("forge ")
                ),
                approval::BETWEEN_TURNS,
            );
        }
    }
}

/// The subscription of `agent` to the pull request `target`, from people, until it ends.
fn new(agent: &str, target: Value) -> Subscription {
    Subscription {
        id: subscriptions::new_subscription_id(),
        agent: agent.to_owned(),
        source: "forge".into(),
        target,
        events: events(),
        from: "people".into(),
        seen: json!({}),
        created_at: now_ms(),
        expires_at: subscriptions::NO_DEADLINE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_child_of_another_machine_s_agent_is_no_session_to_subscribe() {
        assert!(!is_session(
            &crate::tree::tests::a_child_of_another_machine()
        ));
        assert!(is_session(&crate::daemon::tests::an_agent("a1")));
    }
}
