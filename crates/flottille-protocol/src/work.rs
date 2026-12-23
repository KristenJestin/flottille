//! What of a bot's conversation is its work (`docs/bots.md`, "What the user sees"): its page
//! hides it unless **Show its work** is on. One rule for every client of a machine, so that the
//! window and the phone never hide different rows of the same conversation.

/// The line of a task dropped.
pub const TASK: &str = "task";
/// The line that says who created the bot.
pub const CREATED: &str = "created";
/// The line that says the session runs on another model or effort than the one it was stored on.
pub const REPLACED: &str = "replaced";
/// The mark of a compaction.
pub const COMPACTED: &str = "compacted";
/// The line of a compaction that failed.
pub const COMPACTION_FAILED: &str = "compaction failed";
/// The digest of the memory the bot was given: its context, which is its work.
pub const MEMORY: &str = "memory";
/// The line of an exchange between two bots.
pub const TALK: &str = "bots";

/// The lines that stay in sight: Flottille's own, never what woke the bot.
const KEPT: [&str; 9] = [
    "failed",
    "ended",
    "resumed",
    REPLACED,
    COMPACTED,
    COMPACTION_FAILED,
    TASK,
    CREATED,
    TALK,
];

/// What one row of a bot's conversation is, as far as its work goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row<'a> {
    /// Text it wrote: `told` when it said it to the user with `tell` (`agent.told`).
    Text {
        told: bool,
    },
    /// A message it was sent: `user` when the user wrote it, else another's (who started it).
    Message {
        user: bool,
    },
    /// A delivery said in one line, or a line of Flottille's, by its kind.
    Notice(&'a str),
    /// A message between it and a session.
    Relayed,
    Thought,
    /// Its tool calls.
    Steps,
    /// The sessions it launched.
    Children,
    /// A session's report.
    Report,
    /// The edits of a file.
    Diff,
    /// What waits for the user (a request, a question), its tasks' cards, the links it handed and
    /// the rest of Flottille's cards.
    Card,
}

/// Whether a row of a bot's conversation is its work: everything but what it told, the user's
/// messages, what waits for the user, its tasks' cards and Flottille's own lines.
pub fn is_work(row: Row) -> bool {
    match row {
        Row::Text { told } => !told,
        Row::Message { user } => !user,
        Row::Notice(kind) => !KEPT.contains(&kind),
        Row::Relayed | Row::Thought | Row::Steps | Row::Children | Row::Report | Row::Diff => true,
        Row::Card => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_bot_told_and_the_user_s_messages_are_not_its_work() {
        assert!(!is_work(Row::Text { told: true }));
        assert!(!is_work(Row::Message { user: true }));
        assert!(!is_work(Row::Card));
    }

    #[test]
    fn its_steps_thoughts_text_and_what_woke_it_are_its_work() {
        for row in [
            Row::Text { told: false },
            Row::Message { user: false },
            Row::Relayed,
            Row::Thought,
            Row::Steps,
            Row::Children,
            Row::Report,
            Row::Diff,
            Row::Notice("woken by"),
            Row::Notice("routine"),
            Row::Notice("tell-reminder"),
            Row::Notice(MEMORY),
        ] {
            assert!(is_work(row), "{row:?}");
        }
    }

    #[test]
    fn flottille_s_own_lines_stay_in_sight() {
        for kind in KEPT {
            assert!(!is_work(Row::Notice(kind)), "{kind}");
        }
    }
}
