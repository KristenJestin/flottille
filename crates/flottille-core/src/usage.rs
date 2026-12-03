//! What agents use, read back (`docs/usage.md`): a turn's cost in weighted tokens, and the
//! optimisations that were on during it.

use crate::agent::Used;

/// The weights of a turn's counts, against an input token: the ratios of Anthropic's prices
/// (`docs/usage.md`, "One unit: weighted tokens"). Fixed, so that two periods compare.
pub const INPUT: f64 = 1.0;
pub const CACHE_WRITE: f64 = 1.25;
pub const CACHE_READ: f64 = 0.1;
pub const OUTPUT: f64 = 5.0;

/// A turn's cost in weighted tokens: a count the agent did not give is 0 here; `reasoning` is in
/// `output` already.
pub fn weighted(used: &Used) -> f64 {
    let count = |count: Option<u64>| count.unwrap_or(0) as f64;
    INPUT * count(used.input)
        + CACHE_WRITE * count(used.cache_write)
        + CACHE_READ * count(used.cache_read)
        + OUTPUT * count(used.output)
}

/// Whether the agent left out one of the counts the weights read.
pub fn missing(used: &Used) -> bool {
    [used.input, used.output, used.cache_read, used.cache_write]
        .iter()
        .any(Option::is_none)
}

/// What a turn was for (`docs/usage.md`, "What a turn was for"), from what launched its agent:
/// one closed list, its words the same in the store, the protocol, the command line and the
/// window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// The user's session and the agents it launched.
    Session,
    /// An agent of a review: its pilot and its passes.
    Review,
    /// The Auto judge.
    Judge,
    /// Flottille's compactor.
    Compaction,
    /// A routine's run.
    Routine,
    /// A session Specs started, writing or developing a spec, and its agents.
    Spec,
}

impl Purpose {
    pub const ALL: [Purpose; 6] = [
        Purpose::Session,
        Purpose::Review,
        Purpose::Judge,
        Purpose::Compaction,
        Purpose::Routine,
        Purpose::Spec,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Purpose::Session => "session",
            Purpose::Review => "review",
            Purpose::Judge => "judge",
            Purpose::Compaction => "compaction",
            Purpose::Routine => "routine",
            Purpose::Spec => "spec",
        }
    }
}

/// The part of a split by effort or by purpose that a row recorded before they were is in.
pub const UNKNOWN: &str = "unknown";

/// The optimisations on during a turn, as `turn_usage.tuning` keeps them: their names sorted,
/// each once, joined by commas; empty when none was.
pub fn tuning<'a>(names: impl IntoIterator<Item = &'a str>) -> String {
    let mut names: Vec<&str> = names.into_iter().filter(|name| !name.is_empty()).collect();
    names.sort_unstable();
    names.dedup();
    names.join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_s_weight_reads_each_count_once() {
        let used = Used {
            input: Some(100),
            output: Some(20),
            cache_read: Some(1000),
            cache_write: Some(40),
            reasoning: Some(7),
            ..Used::default()
        };
        assert_eq!(weighted(&used), 350.0);
        assert!(!missing(&used));
        let partial = Used {
            input: Some(10),
            ..Used::default()
        };
        assert_eq!(weighted(&partial), 10.0);
        assert!(missing(&partial));
    }

    #[test]
    fn the_tuning_is_sorted_and_said_once() {
        assert_eq!(
            tuning(["outline", "filtered", "outline"]),
            "filtered,outline"
        );
        assert_eq!(tuning([]), "");
    }
}
