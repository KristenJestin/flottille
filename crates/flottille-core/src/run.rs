//! A command run an agent started with `run` (`docs/tools.md`), or a task the user ran from the
//! window: what it runs, where, and how it ended. What the store keeps.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    /// Opaque, given by the daemon.
    pub id: String,
    /// The agent that started it: only that agent reads and stops it. `None` for a task the user
    /// ran.
    pub agent: Option<String>,
    /// The task it runs, `None` for a free line.
    pub name: Option<String>,
    /// The line, as it was split and run.
    pub line: String,
    /// Where it runs, absolute.
    pub folder: PathBuf,
    pub state: RunState,
    pub exit_code: Option<i32>,
    pub signal: Option<i32>,
    /// Milliseconds since the Unix epoch.
    pub started_at: u64,
    pub ended_at: Option<u64>,
    /// The end of its output once it ended, masked: at most what the daemon keeps of it.
    pub output: String,
    /// The user dismissed it from the list of commands once it ended.
    pub dismissed: bool,
    /// The project it runs in.
    pub project: String,
    /// Whether it is ready, for a task that says when it is (`docs/projects.md`, "Tasks"); `None`
    /// for one that does not.
    pub ready: Option<Readiness>,
    /// Where it answers, as its task says.
    pub url: Option<String>,
    /// Why it has no address, when its task's command for it failed.
    pub url_error: Option<String>,
    /// The workspace a task the user ran runs in (from a session's rail); `None` in the project
    /// folder, and for an agent's run, whose agent says where it is.
    pub workspace: Option<String>,
    /// A line of the conversation the user ran (`run.start`): the run of its agent, which reads it
    /// and is told of its end, in the user's own environment (`docs/tools.md`, "Tasks and runs").
    pub by_user: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Readiness {
    Starting,
    Ready,
    /// It ended before it was ready.
    Missed,
    /// It was ready and is down, its process still running: its task's `down` line, or its
    /// probe failed twice in a row. Ready again once it is.
    Down,
}

impl Readiness {
    pub fn as_str(self) -> &'static str {
        match self {
            Readiness::Starting => "starting",
            Readiness::Ready => "ready",
            Readiness::Missed => "missed",
            Readiness::Down => "down",
        }
    }

    pub fn parse(text: &str) -> Option<Readiness> {
        [
            Readiness::Starting,
            Readiness::Ready,
            Readiness::Missed,
            Readiness::Down,
        ]
        .into_iter()
        .find(|ready| ready.as_str() == text)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Running,
    /// Its process ended by itself, with an exit code or by a signal.
    Exited,
    /// Ended by `run_status` with `action: stop`, the user, its session ending or its workspace
    /// removed: who stopped it is kept beside it (`stopped_by`). A call given up never stops its
    /// run.
    Stopped,
    /// The daemon that ran it stopped, or died.
    Interrupted,
}

impl RunState {
    pub fn as_str(self) -> &'static str {
        match self {
            RunState::Running => "running",
            RunState::Exited => "exited",
            RunState::Stopped => "stopped",
            RunState::Interrupted => "interrupted",
        }
    }

    pub fn parse(text: &str) -> Option<RunState> {
        [
            RunState::Running,
            RunState::Exited,
            RunState::Stopped,
            RunState::Interrupted,
        ]
        .into_iter()
        .find(|state| state.as_str() == text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_reads_back_from_its_name() {
        for state in [
            RunState::Running,
            RunState::Exited,
            RunState::Stopped,
            RunState::Interrupted,
        ] {
            assert_eq!(RunState::parse(state.as_str()), Some(state));
        }
        assert_eq!(RunState::parse("gone"), None);
    }
}
