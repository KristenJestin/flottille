//! What a bot listens to, on its page on the phone (`docs/bots.md`, "What it listens to"): its words
//! are the window's (`flottille_protocol::listens`), said at an instant of the phone's clock.

use flottille_protocol::listens::{Listen, code_spans};
use serde_json::Value;

use crate::Moment;

/// What a bot listens to, as its machine last said it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ListenView {
    pub id: u64,
    pub title: String,
    pub paused: bool,
    /// What its machine says of it, whole: what [`listen_said`] reads at each instant.
    pub kept: String,
}

impl ListenView {
    pub(crate) fn of(listen: &Listen, kept: &Value) -> ListenView {
        ListenView {
            id: listen.id,
            title: listen.title.clone(),
            paused: listen.paused,
            kept: kept.to_string(),
        }
    }
}

/// What the row of one says at an instant, folded and unfolded.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct ListenSaid {
    /// The tag of its last sign, `Paused` or `Too many`, empty for none, and what the sign says
    /// after it, empty when the tag says it all.
    pub tag: String,
    pub sign: String,
    /// `app.timer · Finished`.
    pub what: String,
    /// `only when score < 60`; empty with no condition.
    pub only_when: String,
    /// The bot's note, cut at its code.
    pub note: Vec<NoteWords>,
    /// Its last events, the newest first, and when the newest came (0 for none).
    pub heard: Vec<ListenHeard>,
    pub newest: u64,
    /// What the limit held back, and what was lost, a sentence each.
    pub flood: Option<String>,
    pub lost: Option<String>,
}

/// Words of a note, `code` when the bot wrote them between backquotes.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct NoteWords {
    pub words: String,
    pub code: bool,
}

/// An event it heard: `score 78, held back`, and when.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ListenHeard {
    /// What tells its row from the others, as the list goes on.
    pub key: String,
    pub said: String,
    pub when: String,
    /// It woke nobody.
    pub held: bool,
}

/// What the row of the subscription `kept` ([`ListenView::kept`]) of the bot named `bot` says at
/// `now`, on a clock of twelve hours or of twenty-four.
#[uniffi::export]
pub fn listen_said(kept: String, bot: String, now: Moment, twelve: bool) -> ListenSaid {
    let kept: Value = serde_json::from_str(&kept).unwrap_or_default();
    let Some(listen) = Listen::of(&kept) else {
        return ListenSaid::default();
    };
    let (tag, sign) = listen.sign(&bot, now.ms);
    ListenSaid {
        tag: tag.map_or("", |tag| tag.said()).to_owned(),
        sign,
        what: listen.what(),
        only_when: listen
            .only_when
            .as_ref()
            .map(|condition| format!("only when {condition}"))
            .unwrap_or_default(),
        note: note_words(&listen.note),
        heard: listen
            .keyed()
            .into_iter()
            .map(|(key, heard)| ListenHeard {
                key,
                said: listen.heard(heard),
                when: heard.when(now.ms),
                held: heard.held.is_some(),
            })
            .collect(),
        newest: listen.last.first().map_or(0, |heard| heard.at),
        flood: listen.flooded(&bot, now.into(), twelve),
        lost: listen.lost_said(now.into(), twelve),
    }
}

fn note_words(note: &str) -> Vec<NoteWords> {
    let (plain, spans) = code_spans(note);
    let mut words = Vec::new();
    let mut push = |text: &str, code: bool| {
        if !text.is_empty() {
            words.push(NoteWords {
                words: text.to_owned(),
                code,
            });
        }
    };
    let mut from = 0;
    for span in spans {
        push(&plain[from..span.start], false);
        push(&plain[span.clone()], true);
        from = span.end;
    }
    push(&plain[from..], false);
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_is_cut_at_its_code() {
        let cut = |note: &str| -> Vec<(String, bool)> {
            let words = note_words(note).into_iter();
            words.map(|part| (part.words, part.code)).collect()
        };
        assert_eq!(cut(""), []);
        assert_eq!(
            cut("Read with `timer show`."),
            [
                ("Read with ".to_owned(), false),
                ("timer show".to_owned(), true),
                (".".to_owned(), false)
            ]
        );
    }
}
