//! What became of the notes a session's agents took (`docs/memory.md`, "In the window"): a step
//! `Noted: …` says, once the memory writer filed it, `filed as M-230` or `updated M-230` (a link
//! to the entry) or `dropped: <why>`, and the rail says how many the session noted. Read from the
//! entries filed from its notes and from the notes still waiting.

use std::collections::HashMap;

use serde_json::Value;

use super::entries_of;

/// What the daemon's answers to a session page's reads lead to.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    /// `memory.list` of the entries whose sources name the session.
    Entries { asked: u64 },
    /// `memory.notes` of its project.
    Notes { asked: u64 },
}

/// What became of a note.
#[derive(Clone, Debug, PartialEq)]
pub enum NoteOutcome {
    /// Not filed yet.
    Waiting,
    /// Filed in a new entry.
    Filed(String),
    /// Filed by updating an entry.
    Updated(String),
    /// Dropped by the memory writer, and why.
    Dropped(String),
}

impl NoteOutcome {
    /// What the step says of it.
    pub fn said(&self) -> String {
        match self {
            NoteOutcome::Waiting => "waits for the memory writer".to_owned(),
            NoteOutcome::Filed(entry) => format!("filed as {entry}"),
            NoteOutcome::Updated(entry) => format!("updated {entry}"),
            NoteOutcome::Dropped(why) => format!("dropped: {why}"),
        }
    }

    /// The entry it leads to.
    pub fn entry(&self) -> Option<&str> {
        match self {
            NoteOutcome::Filed(entry) | NoteOutcome::Updated(entry) => Some(entry),
            _ => None,
        }
    }
}

/// Applies an answer to the outcomes of the session `session`'s notes: whether they changed.
pub fn apply(
    outcomes: &mut HashMap<String, NoteOutcome>,
    session: &str,
    then: Then,
    asked: u64,
    answer: &Value,
) -> bool {
    let before = outcomes.clone();
    match then {
        Then::Entries { asked: read } if read == asked => {
            outcomes.retain(|_, outcome| {
                !matches!(outcome, NoteOutcome::Filed(_) | NoteOutcome::Updated(_))
            });
            for entry in entries_of(answer) {
                for (at, noted) in entry.noted.iter().enumerate() {
                    let (Some(note), Some(of)) = (&noted.note, &noted.session) else {
                        continue;
                    };
                    if of != session {
                        continue;
                    }
                    // The first note an entry was filed from made it; the others updated it.
                    let outcome = match at {
                        0 => NoteOutcome::Filed(entry.id.clone()),
                        _ => NoteOutcome::Updated(entry.id.clone()),
                    };
                    outcomes.insert(note.clone(), outcome);
                }
            }
        }
        Then::Notes { asked: read } if read == asked => {
            outcomes.retain(|_, outcome| *outcome != NoteOutcome::Waiting);
            for note in answer["notes"].as_array().into_iter().flatten() {
                if note["noted_by"]["session"].as_str() != Some(session) {
                    continue;
                }
                if let Some(id) = note["id"].as_str() {
                    outcomes
                        .entry(id.to_owned())
                        .or_insert(NoteOutcome::Waiting);
                }
            }
        }
        _ => {}
    }
    *outcomes != before
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_note_is_filed_updated_or_waits() {
        let mut outcomes = HashMap::new();
        let entries = json!({"entries": [
            {"id": "M-3", "type": "lesson", "noted_by": [
                {"session": "s1", "note": {"id": "N-1"}},
                {"session": "s1", "note": {"id": "N-4"}}]},
            {"id": "M-5", "type": "lesson", "noted_by": [
                {"session": "s2", "note": {"id": "N-2"}}]}
        ]});
        assert!(apply(
            &mut outcomes,
            "s1",
            Then::Entries { asked: 1 },
            1,
            &entries
        ));
        assert_eq!(outcomes["N-1"], NoteOutcome::Filed("M-3".into()));
        assert_eq!(outcomes["N-4"], NoteOutcome::Updated("M-3".into()));
        assert!(!outcomes.contains_key("N-2"), "another session's");
        let notes = json!({"notes": [{"id": "N-6", "noted_by": {"session": "s1"}}]});
        assert!(apply(
            &mut outcomes,
            "s1",
            Then::Notes { asked: 1 },
            1,
            &notes
        ));
        assert_eq!(outcomes["N-6"], NoteOutcome::Waiting);
        assert_eq!(outcomes["N-1"].said(), "filed as M-3");
        // An older read changes nothing.
        assert!(!apply(
            &mut outcomes,
            "s1",
            Then::Notes { asked: 1 },
            2,
            &json!({"notes": []})
        ));
    }
}
