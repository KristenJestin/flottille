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
    /// The memory writer, filing the notes of a session's agents (`docs/memory.md`).
    Memory,
    /// A bot, talked to (`docs/bots.md`).
    Bot,
}

impl Purpose {
    pub const ALL: [Purpose; 8] = [
        Purpose::Session,
        Purpose::Review,
        Purpose::Judge,
        Purpose::Compaction,
        Purpose::Routine,
        Purpose::Spec,
        Purpose::Memory,
        Purpose::Bot,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Purpose::Session => "session",
            Purpose::Review => "review",
            Purpose::Judge => "judge",
            Purpose::Compaction => "compaction",
            Purpose::Routine => "routine",
            Purpose::Spec => "spec",
            Purpose::Memory => "memory",
            Purpose::Bot => "bot",
        }
    }
}

/// What filled an agent's context at the end of a turn, in estimated tokens (`docs/usage.md`,
/// "Where the tokens go"): what it was told (its instructions, its tool list, the prompts it was
/// sent), the files `fs_read` gave it, the outputs of its other tools, its own output of the
/// turns before, the summary a compaction started it again from, and the digest of the memory its
/// first message held (`docs/memory.md`, "What it costs").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Filled {
    pub instructions: u64,
    pub files: u64,
    pub tools: u64,
    pub replies: u64,
    pub compaction: u64,
    pub memory: u64,
}

/// The parts of a turn's weighted tokens by what filled its context, in the order of
/// [`split`]'s answer, as the store, the protocol and the window name them; the turns recorded
/// before are `unknown`.
pub const FILLED: [&str; 7] = [
    "instructions",
    "files",
    "tools",
    "replies",
    "compaction",
    "memory",
    UNKNOWN,
];

/// A turn's weighted tokens by what filled its agent's context, in the order of [`FILLED`]: a
/// compaction's turn is all a compaction's cost, the judge's all the tool calls' it judged; any
/// other turn's output is its replies', and the rest is shared by what its context held. A turn
/// recorded before is all `unknown`.
pub fn split(used: &Used, purpose: Option<&str>, filled: Option<&Filled>) -> [f64; 7] {
    let weighted = weighted(used);
    let mut parts = [0.0; 7];
    match (purpose, filled) {
        (Some("compaction"), _) => parts[4] = weighted,
        (Some("judge"), _) => parts[2] = weighted,
        (_, None) => parts[6] = weighted,
        (_, Some(filled)) => {
            let replies = OUTPUT * used.output.unwrap_or(0) as f64;
            let context = weighted - replies;
            let held = [
                filled.instructions,
                filled.files,
                filled.tools,
                filled.replies,
                filled.compaction,
                filled.memory,
            ];
            let total: u64 = held.iter().sum();
            match total {
                // Nothing known of the context: what it was told.
                0 => parts[0] = context,
                total => {
                    for (part, held) in parts.iter_mut().zip(held) {
                        *part = context * held as f64 / total as f64;
                    }
                }
            }
            parts[3] += replies;
        }
    }
    parts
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
    fn a_turn_s_weight_is_split_by_what_filled_its_context() {
        let used = Used {
            input: Some(1000),
            output: Some(100),
            ..Used::default()
        };
        let filled = Filled {
            instructions: 1,
            files: 2,
            tools: 1,
            replies: 1,
            compaction: 0,
            memory: 0,
        };
        assert_eq!(
            split(&used, Some("session"), Some(&filled)),
            [200.0, 400.0, 200.0, 700.0, 0.0, 0.0, 0.0]
        );
        assert_eq!(
            split(&used, Some("session"), Some(&Filled::default())),
            [1000.0, 0.0, 0.0, 500.0, 0.0, 0.0, 0.0]
        );
        assert_eq!(
            split(&used, Some("compaction"), None),
            [0.0, 0.0, 0.0, 0.0, 1500.0, 0.0, 0.0]
        );
        assert_eq!(
            split(&used, Some("judge"), None),
            [0.0, 0.0, 1500.0, 0.0, 0.0, 0.0, 0.0]
        );
        assert_eq!(
            split(&used, None, None),
            [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1500.0]
        );
    }

    #[test]
    fn the_digest_is_a_part_of_its_own() {
        let used = Used {
            input: Some(1000),
            output: Some(0),
            ..Used::default()
        };
        let filled = Filled {
            instructions: 3,
            memory: 1,
            ..Filled::default()
        };
        assert_eq!(FILLED[5], "memory");
        assert_eq!(
            split(&used, Some("session"), Some(&filled)),
            [750.0, 0.0, 0.0, 0.0, 0.0, 250.0, 0.0]
        );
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
