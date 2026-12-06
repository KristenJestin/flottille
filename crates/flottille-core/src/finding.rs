//! The findings (`docs/developer.md`, "The findings"): what the agents Flottille runs report
//! about Flottille itself, one finding per bug, friction or idea with its occurrences, kept in the
//! store while the developer mode is on and exported for the lead agent.
//!
//! The shape is the export's contract (`flottille developer reports --json`): a reader ignores a
//! field it does not know, and a field is never renamed.

use serde::{Deserialize, Serialize};

/// The longest a finding's title is kept, and any other text of it, in characters.
pub const TITLE: usize = 200;
pub const TEXT: usize = 2000;

/// How many findings are kept at most, and how many occurrences one holds: an agent that loops
/// never fills the store.
pub const FINDINGS: usize = 500;
pub const OCCURRENCES: usize = 200;

/// What a finding is about, in the order the findings are listed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Flottille did something wrong.
    #[default]
    Bug,
    /// It worked, but at a cost the agent can say.
    Friction,
    /// Something missing that would have helped.
    Idea,
}

impl Kind {
    /// Its name, as a report, the store and the export say it.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Bug => "bug",
            Kind::Friction => "friction",
            Kind::Idea => "idea",
        }
    }

    /// The kind of that name: `None` for a name that is none.
    pub fn of(name: &str) -> Option<Kind> {
        [Kind::Bug, Kind::Friction, Kind::Idea]
            .into_iter()
            .find(|kind| kind.name() == name)
    }
}

/// One time an agent met it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Occurrence {
    pub id: u64,
    /// When, in milliseconds since the Unix epoch.
    pub at: u64,
    /// The agent that reported it.
    pub session: String,
    /// What it called.
    pub called: String,
    /// What happened this time; for a friction or an idea, what it had to do instead.
    pub happened: String,
    /// What differs from the other occurrences, when it said.
    pub differs: Option<String>,
    /// The task it was doing: always said for a friction or an idea.
    pub task: Option<String>,
}

/// An occurrence about to be kept.
#[derive(Clone, Debug, PartialEq)]
pub struct NewOccurrence {
    pub at: u64,
    pub session: String,
    pub called: String,
    pub happened: String,
    pub differs: Option<String>,
    pub task: Option<String>,
}

/// A bug, a friction or an idea, with every time it was met.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Finding {
    pub id: u64,
    pub kind: Kind,
    pub title: String,
    /// What the agent expected; for a friction or an idea, what it wished for.
    pub expected: String,
    /// How many times it was met.
    pub count: usize,
    pub first_at: u64,
    pub last_at: u64,
    /// The address of the issue it became, once the lead agent filed it.
    pub filed: Option<String>,
    pub occurrences: Vec<Occurrence>,
}

impl Finding {
    /// Whether every word of `query` (case apart) is in its title or in any text of it.
    pub fn matches(&self, query: &str) -> bool {
        let mut text = format!("{} {}", self.title, self.expected);
        for occurrence in &self.occurrences {
            text.push(' ');
            text.push_str(&occurrence.called);
            text.push(' ');
            text.push_str(&occurrence.happened);
            for said in [&occurrence.differs, &occurrence.task]
                .into_iter()
                .flatten()
            {
                text.push(' ');
                text.push_str(said);
            }
        }
        let text = text.to_lowercase();
        query
            .split_whitespace()
            .all(|word| text.contains(&word.to_lowercase()))
    }
}
