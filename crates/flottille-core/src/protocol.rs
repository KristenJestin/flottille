//! The socket protocol (`docs/protocol.md`): `flottille-protocol`'s, and the parameters that need
//! the domain's types.

pub use flottille_protocol::*;
use serde::{Deserialize, Serialize};

/// The parameters of `project.set_settings`: the forge declared for each repository named (none
/// to declare none; a repository left out keeps its own), its base branches and dependencies
/// when given, the project's tracker (none for none), its branch prefix, its windows setting and
/// its rarer settings when given.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectSettings {
    pub name: String,
    #[serde(default)]
    pub repositories: Vec<RepositorySetting>,
    #[serde(default)]
    pub tracker: Option<crate::declared::ProjectTracker>,
    /// The branch prefix of its workspaces, empty for none; the file's when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch_prefix: Option<String>,
    /// Whether its agents' runs may open windows on the user's screen; the file's when left out.
    /// The user's alone: an agent's `project` tool never gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows: Option<bool>,
    /// The provider and the model of its agents that name none, each empty to follow what every
    /// project starts on. These, and what follows, are the user's alone, as `windows` is: each is
    /// the file's when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The repositories a workspace takes when it names none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_repositories: Option<crate::project::RepositorySet>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_children: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_time_limit: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub never: Option<Vec<Vec<String>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variables: Option<std::collections::BTreeMap<String, String>>,
    /// The format of its pull requests' titles, empty for none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_request_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewers: Option<Vec<String>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepositorySetting {
    pub path: String,
    #[serde(default)]
    pub forge: Option<crate::declared::RepositoryForge>,
    /// The base branches in order of preference; those the file has when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<Vec<String>>,
    /// The paths of the repositories it depends on, none for none; those the file has when left
    /// out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depends_on: Option<Vec<String>>,
    /// "Delete the branch on merge"; what the file has when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delete_branch_on_merge: Option<bool>,
    /// The git remote it is pushed to; what the file has when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
}

/// The parameters of `agent.answer`: the user's answers to an ask of the root, one per question
/// in order (`question` is the number of its `agent.asked` event).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentAnswer {
    pub agent: String,
    pub question: u64,
    pub answers: Vec<crate::question::Answer>,
}
