//! What fills each agent's context (`docs/usage.md`, "Where the tokens go"), kept as it happens
//! from what the daemon already knows of it, in estimated tokens of 4 characters: the prompts it
//! sends, the results its tools give back, the output each turn says it used, and a compaction
//! that starts it again. The end of each turn records it on the turn's rows.

use std::collections::HashMap;

use flottille_core::agent::Agent;
use flottille_core::usage::Filled;

use crate::daemon::Daemon;
use crate::locks::Lock;

/// The characters of a token, as the compaction counts them.
const CHARS_PER_TOKEN: usize = 4;

/// What fills one agent's context since the daemon started, or since its last new session.
#[derive(Clone, Copy, Debug, Default)]
struct Held {
    filled: Filled,
    /// What it held before was added: the last row of its turns, or, in a new session, its
    /// instructions and tool list.
    based: bool,
    /// A new session, started again from nothing but what it is sent.
    fresh: bool,
    /// The tokens of the summary a compaction started the new session from, which its first
    /// prompt carries: counted as a compaction, not as what it was told.
    summary: u64,
}

pub struct Live(Lock<HashMap<String, Held>>);

impl Default for Live {
    fn default() -> Self {
        Live(Lock::named("filled", HashMap::new()))
    }
}

fn tokens(chars: usize) -> u64 {
    chars.div_ceil(CHARS_PER_TOKEN) as u64
}

fn change(daemon: &Daemon, agent: &str, change: impl FnOnce(&mut Held)) {
    let mut held = daemon.filled.0.lock().unwrap();
    change(held.entry(agent.to_owned()).or_default());
}

/// The agent was sent a prompt of `text`: what it is told, but for the summary of a compaction
/// and the `digest` of the memory, of that many characters, that it holds.
pub fn prompted(daemon: &Daemon, agent: &str, text: &str, digest: usize) {
    change(daemon, agent, |held| {
        let told = tokens(text.len());
        let digest = tokens(digest).min(told);
        let summary = held.summary.min(told - digest);
        held.summary = 0;
        held.filled.compaction += summary;
        held.filled.memory += digest;
        held.filled.instructions += told - summary - digest;
    });
}

/// One of the agent's tools gave it `text`: a file `fs_read` read, or another tool's output.
pub fn served(daemon: &Daemon, agent: &str, tool: &str, text: &str) {
    change(daemon, agent, |held| match tool {
        "fs_read" => held.filled.files += tokens(text.len()),
        _ => held.filled.tools += tokens(text.len()),
    });
}

/// The agent goes on in a new session: from nothing but its instructions and what it is sent,
/// of which, after a compaction by Flottille, the `summary` of that many characters. A CLI's own
/// compaction says no size: its summary is not known.
pub fn started_again(daemon: &Daemon, agent: &str, summary: usize) {
    daemon.filled.0.lock().unwrap().insert(
        agent.to_owned(),
        Held {
            fresh: true,
            summary: tokens(summary),
            ..Held::default()
        },
    );
}

/// What fills `agent`'s context at the end of a turn that `output` tokens ended, for its rows,
/// then the output added for the turns after. What it held before the daemon started is read once
/// from its last row; a new agent, or a new session, starts with its instructions and its tool
/// list.
pub fn turn_ended(daemon: &Daemon, agent: &Agent, output: u64) -> Filled {
    let based = daemon
        .filled
        .0
        .lock()
        .unwrap()
        .get(&agent.id)
        .is_some_and(|held| held.based);
    // Read outside the lock: the store is not to be waited for under it.
    let last = match based {
        true => None,
        false => daemon
            .read(|store| store.last_turn_filled(&agent.id))
            .ok()
            .flatten(),
    };
    let mut held = daemon.filled.0.lock().unwrap();
    let held = held.entry(agent.id.clone()).or_default();
    if !held.based {
        let base = match (held.fresh, last) {
            (false, Some(last)) => last,
            _ => given(agent),
        };
        let filled = &mut held.filled;
        filled.instructions += base.instructions;
        filled.files += base.files;
        filled.tools += base.tools;
        filled.replies += base.replies;
        filled.compaction += base.compaction;
        filled.memory += base.memory;
        held.based = true;
    }
    let at_end = held.filled;
    held.filled.replies += output;
    at_end
}

/// What a new session is given before its first prompt: its instructions and its tool list.
fn given(agent: &Agent) -> Filled {
    Filled {
        instructions: tokens(agent.instructions.len() + crate::mcp::listed_chars(&agent.tools)),
        ..Filled::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_compaction_starts_the_context_again_from_its_summary() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = crate::daemon::tests::a_daemon(dir.path(), false);
        let agent = Agent {
            instructions: "i".repeat(400),
            ..crate::daemon::tests::an_agent("a1")
        };
        prompted(&daemon, "a1", &"p".repeat(40), 0);
        served(&daemon, "a1", "fs_read", &"f".repeat(800));
        served(&daemon, "a1", "run", &"r".repeat(80));
        let first = turn_ended(&daemon, &agent, 7);
        let listed = tokens(crate::mcp::listed_chars(&agent.tools));
        assert_eq!(
            first,
            Filled {
                instructions: 100 + listed + 10,
                files: 200,
                tools: 20,
                replies: 0,
                compaction: 0,
                memory: 0,
            }
        );

        // Flottille's compactor: the new session's first prompt carries the summary.
        started_again(&daemon, "a1", 2000);
        prompted(&daemon, "a1", &"s".repeat(2040), 0);
        let after = turn_ended(&daemon, &agent, 3);
        assert_eq!(
            after,
            Filled {
                instructions: 100 + listed + 10,
                files: 0,
                tools: 0,
                replies: 0,
                compaction: 500,
                memory: 0,
            }
        );
        let next = turn_ended(&daemon, &agent, 0);
        assert_eq!(next.replies, 3);

        // The CLI's own compaction says no size: the context starts again from what the agent
        // was given and what comes after.
        served(&daemon, "a1", "fs_read", &"f".repeat(400));
        started_again(&daemon, "a1", 0);
        prompted(&daemon, "a1", &"p".repeat(8), 0);
        let own = turn_ended(&daemon, &agent, 0);
        assert_eq!(
            own,
            Filled {
                instructions: 100 + listed + 2,
                ..Filled::default()
            }
        );
    }

    /// The digest of the memory a first message holds is a part of its own, not what the agent
    /// was told, and stays in the context for the turns after.
    #[test]
    fn the_digest_in_a_first_message_is_counted_as_memory() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = crate::daemon::tests::a_daemon(dir.path(), false);
        let agent = crate::daemon::tests::an_agent("a1");
        let listed = tokens(agent.instructions.len() + crate::mcp::listed_chars(&agent.tools));
        prompted(&daemon, "a1", &"p".repeat(2400), 2000);
        let first = turn_ended(&daemon, &agent, 0);
        assert_eq!(
            first,
            Filled {
                instructions: listed + 100,
                memory: 500,
                ..Filled::default()
            }
        );
        prompted(&daemon, "a1", &"p".repeat(40), 0);
        assert_eq!(turn_ended(&daemon, &agent, 0).memory, 500);
    }

    /// After a restart, the context is read from the agent's last row, with that turn's own
    /// output, of every model, among the replies.
    #[test]
    fn a_restarted_daemon_reads_the_context_of_the_last_turn_with_its_output() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = crate::daemon::tests::a_daemon(dir.path(), false);
        let agent = crate::daemon::tests::an_agent("a1");
        let held = Filled {
            instructions: 10,
            files: 20,
            tools: 30,
            replies: 40,
            compaction: 0,
            memory: 5,
        };
        let row = |model: &str, output: u64| flottille_core::agent::TurnUsage {
            agent: "a1".into(),
            session: "a1".into(),
            project: "app".into(),
            started_at: 5,
            ended_at: 6,
            used: flottille_core::agent::Used {
                model: Some(model.into()),
                output: Some(output),
                ..Default::default()
            },
            filled: Some(held),
            ..Default::default()
        };
        daemon
            .write(|store| {
                store.record_turn_usage(&[row("big", 7), row("small", 2)])?;
                Ok(((), None))
            })
            .unwrap();

        prompted(&daemon, "a1", &"p".repeat(4), 0);
        let filled = turn_ended(&daemon, &agent, 0);

        assert_eq!(
            filled,
            Filled {
                instructions: 11,
                replies: 49,
                ..held
            }
        );
    }
}
