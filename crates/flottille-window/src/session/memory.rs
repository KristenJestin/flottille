//! What the memory of the work kept of a session, said under what noted it.

use gpui_kit::Context;

use super::SessionPage;
use crate::actions::Command;
use crate::conversation::{Block, MemoryCall};

/// The link under it, to the bot's Memory.
pub const OPEN_ITS_MEMORY: &str = "Open its memory";

impl SessionPage {
    /// Reads what became of the notes the session's agents took: the entries filed from them and
    /// the notes still waiting (`docs/memory.md`, "In the window").
    pub fn read_memory(&mut self, _: &mut Context<Self>) {
        // A bot is of no project: its notes are its own memory's, which its page does not list.
        if self.opened.project.is_empty() {
            return;
        }
        self.memory_asked += 1;
        let asked = self.memory_asked;
        let (session, project) = (self.opened.id.clone(), self.opened.project.clone());
        let then = |then| {
            crate::extensions::Then::Memory(crate::memory::Then::Session(session.clone(), then))
        };
        self.asks.send(Command::Ask {
            method: "memory.list".to_owned(),
            params: serde_json::json!({"project": project, "session": session, "scope": "project",
                "state": "all", "limit": 200}),
            then: then(crate::memory::session::Then::Entries { asked }),
        });
        self.asks.send(Command::Ask {
            method: "memory.notes".to_owned(),
            params: serde_json::json!({"project": project}),
            then: then(crate::memory::session::Then::Notes { asked }),
        });
    }

    /// An event of the memory of the session's project: what became of its notes is read again.
    pub fn memory_event(&mut self, name: &str, data: &serde_json::Value, cx: &mut Context<Self>) {
        if data["project"].as_str() != Some(self.opened.project.as_str()) {
            return;
        }
        if name == "memory.filed"
            && let (Some(note), Some(why)) = (data["note"].as_str(), data["dropped"].as_str())
        {
            self.memory_ended.insert(
                note.to_owned(),
                crate::memory::session::NoteOutcome::Dropped(why.to_owned()),
            );
        }
        if matches!(
            name,
            "memory.noted" | "memory.filed" | "memory.changed" | "memory.writer_waiting"
        ) {
            self.read_memory(cx);
        }
    }

    /// The daemon's answer to a read of what became of the notes.
    pub fn memory_answered(
        &mut self,
        then: crate::memory::session::Then,
        answer: Result<serde_json::Value, String>,
        cx: &mut Context<Self>,
    ) {
        let Ok(answer) = answer else {
            return;
        };
        let changed = crate::memory::session::apply(
            &mut self.memory_notes,
            &mut self.memory_ended,
            &self.opened.id,
            then,
            self.memory_asked,
            &answer,
        );
        if changed {
            self.memory_drawn(cx);
        }
    }

    /// The rows that say a note, and the rail's line, are drawn again.
    fn memory_drawn(&mut self, cx: &mut Context<Self>) {
        let rows = self.conversation.read(cx).rows.clone();
        for row in rows {
            let notes = matches!(&*row.read(cx).block, Block::Steps { calls }
                if calls.iter().any(|call| matches!(call.memory, Some(MemoryCall::Note { .. }))));
            if notes {
                row.update(cx, |_, cx| cx.notify());
            }
        }
        self.rail.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    /// What became of the note `note`: waiting, filed in an entry, updated one, or dropped.
    pub fn memory_outcome(&self, note: &str) -> Option<&crate::memory::session::NoteOutcome> {
        self.memory_notes.get(note)
    }

    /// How many notes the session's agents took, as the rail says it.
    pub fn memory_noted(&self) -> usize {
        self.memory_notes.len()
    }

    /// Whether a message written to the bot now waits for it to have tidied its memory.
    pub(super) fn holds_for_memory(&self) -> bool {
        self.tree
            .iter()
            .any(|agent| agent.parent.is_none() && agent.tidying == Some(true))
    }
}
