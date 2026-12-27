//! A workspace: one git worktree per repository it takes, on one branch, in one folder, and the
//! steps that prepare it (`docs/workspaces.md`). What the store keeps and the protocol shows.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::project::OnFailure;

/// The name of the project folder as a place: `agent_launch` with `root` names it as a
/// workspace, so no workspace is made under it (`docs/workspaces.md`, "Main").
pub const MAIN: &str = "main";

/// Why a workspace cannot be named `name`, if it cannot: the name is `main`'s.
pub fn reserved(name: &str) -> Option<String> {
    (name == MAIN).then(|| {
        format!(
            "{MAIN} is reserved: it names the project folder, where a session works without a \
             workspace; choose another name for the workspace"
        )
    })
}

/// A workspace as the store keeps it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Workspace {
    /// The store's, never shown: a workspace is named by its project and its name.
    #[serde(skip)]
    pub id: i64,
    pub project: String,
    pub name: String,
    pub branch: String,
    /// The workspace folder, absolute.
    pub folder: PathBuf,
    /// The project's folder when the workspace was created: the main checkout steps copy from.
    pub project_folder: PathBuf,
    /// Milliseconds since the Unix epoch.
    pub created_at: u64,
    /// The project's variables as they were at creation, templates not yet filled.
    pub variables: BTreeMap<String, String>,
    /// The repositories it takes, the root one first, then in dependency order.
    pub repositories: Vec<Worktree>,
    pub steps: Vec<Step>,
    /// The project's teardown as it was at creation: run, as chosen, when it is removed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub teardown: Vec<Teardown>,
    /// The ticket it is linked to, as `flottille_core::ticket::Key::text` writes it: `#123` or
    /// `ABC-123` (`docs/tickets.md`).
    #[serde(default)]
    pub ticket: Option<String>,
    /// Its removal waits for its disk, which is not mounted: the daemon's to say, never kept here.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waits_for_disk: bool,
}

/// One step of a workspace's teardown, snapshotted from the project's when it was made.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Teardown {
    pub label: String,
    /// Run when the removal names no steps.
    pub checked: bool,
    /// Where it runs, in order: a repository, or the workspace folder when none (`for_each_repository`
    /// expanded, leaves first).
    pub places: Vec<Option<String>>,
    /// The line, a task's as it was then.
    pub line: String,
    /// The arguments its task's parameters put after the line, whole words never split.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    /// Why it cannot run: the values it gives its task no longer fit their bounds. It fails.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    pub time_limit: u64,
    pub on_failure: OnFailure,
}

/// One repository of a workspace and the base its branch starts from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Worktree {
    /// Relative to the project folder, `.` for the folder itself; the worktree is at the same path
    /// in the workspace folder.
    pub path: String,
    pub base: Base,
    /// Its branch existed when the workspace was made, there or only on its remote: the worktree
    /// checks it out instead of starting it from the base (`docs/workspaces.md`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resumed: bool,
    /// The name of the branch it resumed, as it was then: the workspace's branch follows a `git
    /// switch`, this never does. None for a branch it started, and for a workspace made before it
    /// was recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resumed_branch: Option<String>,
    /// The uncommitted work of another machine's repository, a commit on top of the base, laid
    /// on the worktree as uncommitted changes once it is made (`docs/remote.md`, "What travels").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub laid: Option<String>,
    /// The uncommitted work of the place of the agent that launched the session it is made for, a
    /// commit on top of the base, laid as `laid` is (`docs/tools.md`, "Where a session starts").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brought: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Base {
    /// The branch of the base rule that was taken.
    pub branch: String,
    pub remote: String,
    /// `refs/remotes/<remote>/<branch>`, or `refs/heads/<branch>` when it started from the local
    /// branch.
    #[serde(rename = "ref")]
    pub reference: String,
    pub commit: String,
    /// Whether the tracking ref was fetched for this workspace; false when created `--offline`.
    pub fetched_now: bool,
    /// When the tracking ref was last updated, in milliseconds since the Unix epoch; unknown when
    /// git kept no trace of it.
    pub fetched_at: Option<u64>,
    /// Why it started from the local branch, in one line: `no remote origin: started from the
    /// local main`. None when it started from the remote's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// How long reaching the remote took, when the creation did (not `--offline`, a remote there):
    /// the listing of its branches and the fetch. None for a workspace made before it was timed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetch: Option<Fetch>,
}

/// The time spent reaching a repository's remote when its workspace was made.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fetch {
    /// Milliseconds since the Unix epoch.
    pub started_at: u64,
    /// From a monotonic clock, in milliseconds.
    pub duration_ms: u64,
    pub outcome: FetchOutcome,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FetchOutcome {
    /// The tracking refs are fresh.
    Fetched,
    /// The remote could not be listed or fetched, or holds none of the base branches: the base
    /// is the one the `note` says.
    Failed,
}

/// One step of a workspace's preparation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// Its place in the preparation, from 0.
    pub position: u32,
    /// Where it is done; the workspace folder when none.
    pub repository: Option<String>,
    #[serde(flatten)]
    pub action: Action,
    pub state: StepState,
    /// What it was doing when it failed, and the last lines it wrote, masked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
    /// When it last started and ended, in milliseconds since the Unix epoch: the window says how
    /// long it took, or how long it has been running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<u64>,
    /// How long its last run took, in milliseconds from a monotonic clock (the two timestamps
    /// above are the wall clock's, which can jump): none until it ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
}

/// What a step does, snapshotted from the setup when the workspace was created.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    /// `git worktree add` of the step's repository.
    Worktree,
    Copy {
        globs: Vec<String>,
    },
    Link {
        path: String,
    },
    /// `except`: the top-level names of the project's repositories, never linked.
    RootEntries {
        except: Vec<String>,
    },
    /// A line, or the line of a task of the project, which is then named; stopped after
    /// `time_limit` seconds.
    Run {
        line: String,
        /// The arguments its task's parameters put after the line, whole words never split.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        args: Vec<String>,
        /// Why it cannot run: the values it gives its task no longer fit their bounds. It fails.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refused: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        task: Option<String>,
        /// The services its task starts first, as they were read when the step was allowed: a
        /// name and a digest each (`services::held`). Any other is not started.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        services: Vec<String>,
        time_limit: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    Pending,
    Running,
    Done,
    Failed,
    Skipped,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Failure {
    /// A command-like description of what failed.
    pub doing: String,
    /// The last lines of its output, masked.
    pub output: String,
}

/// Where a workspace's preparation stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Steps are left and none failed.
    Preparing,
    /// A step failed: `workspace prepare` resumes from it.
    Failed,
    /// Every step is done or skipped.
    Ready,
}

impl StepState {
    pub fn as_str(self) -> &'static str {
        match self {
            StepState::Pending => "pending",
            StepState::Running => "running",
            StepState::Done => "done",
            StepState::Failed => "failed",
            StepState::Skipped => "skipped",
        }
    }

    pub fn parse(text: &str) -> Option<StepState> {
        [
            StepState::Pending,
            StepState::Running,
            StepState::Done,
            StepState::Failed,
            StepState::Skipped,
        ]
        .into_iter()
        .find(|state| state.as_str() == text)
    }
}

impl Workspace {
    pub fn state(&self) -> State {
        let any = |state| self.steps.iter().any(|step| step.state == state);
        if any(StepState::Failed) {
            State::Failed
        } else if any(StepState::Pending) || any(StepState::Running) {
            State::Preparing
        } else {
            State::Ready
        }
    }

    /// The folder of one of its repositories: the workspace folder itself for `.`.
    pub fn folder_of(&self, repository: &str) -> PathBuf {
        match repository {
            "." => self.folder.clone(),
            path => self.folder.join(path),
        }
    }

    /// What the protocol shows: the record, with its state.
    pub fn to_json(&self) -> serde_json::Value {
        let mut value = serde_json::to_value(self).expect("a workspace is always JSON");
        value["state"] = serde_json::to_value(self.state()).expect("a state is always JSON");
        value
    }
}

impl Step {
    /// A command-like description of the step, for the events and a failure.
    pub fn doing(&self) -> String {
        let place = self.repository.as_deref().unwrap_or(".");
        match &self.action {
            Action::Worktree => format!("git worktree add {place}"),
            Action::Copy { globs } => format!("copy {} in {place}", globs.join(" ")),
            Action::Link { path } => format!("link {path} in {place}"),
            Action::RootEntries { .. } => "link the project folder's entries".into(),
            Action::Run { line, args, .. } => {
                format!("{} (in {place})", crate::params::shown(line, args))
            }
        }
    }
}
