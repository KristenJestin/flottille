//! What became of the notes a session's agents took (`docs/memory.md`, "In the window"): a step
//! `Noted: …` says, once the memory writer filed it, `filed as M-230` or `updated M-230` (a link
//! to the entry) or `dropped: <why>`, and the rail says how many the session noted. Read from the
//! entries filed from its notes, from the notes still waiting and from what the daemon keeps of those
//! that ended.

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
    /// Not filed yet, and why when a try failed or none can be made.
    Waiting(Option<String>),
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
            NoteOutcome::Waiting(None) => "waits for the memory writer".to_owned(),
            NoteOutcome::Waiting(Some(why)) => format!("waits for the memory writer: {why}"),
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

    /// The end the daemon keeps of a note; none for one of a state this window does not know.
    fn ended(end: &Value) -> Option<NoteOutcome> {
        let text = |name: &str| end[name].as_str().map(str::to_owned);
        match end["state"].as_str()? {
            "filed" => text("entry").map(NoteOutcome::Filed),
            "updated" => text("entry").map(NoteOutcome::Updated),
            "dropped" => text("why").map(NoteOutcome::Dropped),
            _ => None,
        }
    }
}

/// Applies an answer to the outcomes of the session `session`'s notes, those known to have
/// `ended` for good whatever a read says: whether they changed.
pub fn apply(
    outcomes: &mut HashMap<String, NoteOutcome>,
    ended: &mut HashMap<String, NoteOutcome>,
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
            for end in answer["ended"].as_array().into_iter().flatten() {
                if end["session"].as_str() == Some(session)
                    && let (Some(id), Some(outcome)) = (end["id"].as_str(), NoteOutcome::ended(end))
                {
                    ended.insert(id.to_owned(), outcome);
                }
            }
            outcomes.retain(|_, outcome| !matches!(outcome, NoteOutcome::Waiting(_)));
            for note in answer["notes"].as_array().into_iter().flatten() {
                if note["noted_by"]["session"].as_str() != Some(session) {
                    continue;
                }
                if let Some(id) = note["id"].as_str() {
                    // While its turn runs, nothing is late.
                    let why = note["waits"].as_str().filter(|_| note["batch"].is_u64());
                    outcomes
                        .entry(id.to_owned())
                        .or_insert_with(|| NoteOutcome::Waiting(why.map(str::to_owned)));
                }
            }
        }
        _ => {}
    }
    for (note, outcome) in ended.iter() {
        outcomes.insert(note.clone(), outcome.clone());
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
        let mut ended = HashMap::new();
        let entries = json!({"entries": [
            {"id": "M-3", "type": "lesson", "noted_by": [
                {"session": "s1", "note": {"id": "N-1"}},
                {"session": "s1", "note": {"id": "N-4"}}]},
            {"id": "M-5", "type": "lesson", "noted_by": [
                {"session": "s2", "note": {"id": "N-2"}}]}
        ]});
        assert!(apply(
            &mut outcomes,
            &mut ended,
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
            &mut ended,
            "s1",
            Then::Notes { asked: 1 },
            1,
            &notes
        ));
        assert_eq!(outcomes["N-6"], NoteOutcome::Waiting(None));
        assert_eq!(outcomes["N-1"].said(), "filed as M-3");
        // An older read changes nothing.
        assert!(!apply(
            &mut outcomes,
            &mut ended,
            "s1",
            Then::Notes { asked: 1 },
            2,
            &json!({"notes": []})
        ));
    }

    #[test]
    fn a_note_that_ended_says_how_and_one_that_waits_says_why() {
        let (mut outcomes, mut ended) = (HashMap::new(), HashMap::new());
        let notes = json!({
            "notes": [
                {"id": "N-1", "noted_by": {"session": "s1"}, "batch": 7, "waits": "it failed"},
                {"id": "N-2", "noted_by": {"session": "s1"}, "batch": null,
                    "waits": "its turn is not over"}],
            "ended": [
                {"id": "N-3", "session": "s1", "state": "dropped", "why": "a plan"},
                {"id": "N-4", "session": "s1", "state": "filed", "entry": "G-ABCDEFGH"},
                {"id": "N-5", "session": "s2", "state": "dropped", "why": "a state"},
                {"id": "N-6", "session": "s1", "state": "later", "why": "?"}]
        });
        let then = Then::Notes { asked: 1 };
        assert!(apply(&mut outcomes, &mut ended, "s1", then, 1, &notes));
        assert_eq!(
            outcomes["N-1"].said(),
            "waits for the memory writer: it failed"
        );
        assert_eq!(outcomes["N-2"].said(), "waits for the memory writer");
        assert_eq!(outcomes["N-3"].said(), "dropped: a plan");
        assert_eq!(outcomes["N-4"].entry(), Some("G-ABCDEFGH"));
        assert_eq!(outcomes.len(), 4, "{outcomes:?}");
        // The project's entries, read after, do not name a global one: it stays.
        let then = Then::Entries { asked: 1 };
        let entries = json!({"entries": []});
        assert!(!apply(&mut outcomes, &mut ended, "s1", then, 1, &entries));
        assert_eq!(outcomes["N-4"].entry(), Some("G-ABCDEFGH"));
    }
}
