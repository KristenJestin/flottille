//! What the user corrects of the documents, until its machine has it (`docs/documents.md`, "In the
//! window"). It is the window's, not a page's: a document closed, a page left or a save that fails
//! loses nothing of it. It is sent once the user pauses, one at a time for a document, each
//! written from the text its machine had; again, later and later, when it is not taken; and as the
//! window closes, which waits for it a moment.

use std::collections::HashMap;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use gpui_design_system::{Toast, toast};
use gpui_kit::{App, BorrowAppContext as _, Global, Task};
use serde_json::{Value, json};

use crate::actions::Actions;
use crate::document_page::Then;

/// How long the user stops writing for before it is sent.
const PAUSE: Duration = Duration::from_millis(600);
/// How long one that was not taken waits before it is sent again, doubled each time, and at most.
const AGAIN: Duration = Duration::from_secs(2);
const LONGEST: Duration = Duration::from_secs(30);

#[derive(Default)]
struct Corrections {
    /// By document.
    left: HashMap<String, Correction>,
    /// The user corrected one: they know how.
    known_how: bool,
}

impl Global for Corrections {}

/// The text of a document as the user wrote it, which its machine does not have yet.
struct Correction {
    /// Where it is asked: the machine of the session `session`.
    asks: Actions,
    session: String,
    /// The text its machine has, which this one is written from.
    known: String,
    text: String,
    sent: Option<Sent>,
    failures: u32,
    due: Option<Task<()>>,
    /// The passages both wrote that were chosen meanwhile: of the text once it is taken.
    choices: Vec<(u64, bool)>,
}

struct Sent {
    text: String,
    taken: Receiver<bool>,
}

/// What became of a correction, for the page of its document.
pub(crate) enum Said {
    Taken {
        text: String,
        /// Its machine is off: why it waits here.
        waits: Option<String>,
        /// The user wrote since: another is on its way.
        more: bool,
    },
    /// It is sent again by itself.
    Not,
}

fn with<R>(cx: &mut App, f: impl FnOnce(&mut Corrections, &mut App) -> R) -> R {
    if !cx.has_global::<Corrections>() {
        cx.set_global(Corrections::default());
    }
    cx.update_global(f)
}

/// The user made `text` of the document, written from `known`: whether something of it is left to
/// save.
pub(crate) fn wrote(
    document: &str,
    known: &str,
    text: String,
    (session, asks): (&str, &Actions),
    cx: &mut App,
) -> bool {
    with(cx, |all, cx| {
        all.known_how = true;
        let correction = all
            .left
            .entry(document.to_owned())
            .or_insert_with(|| Correction {
                asks: asks.clone(),
                session: session.to_owned(),
                known: known.to_owned(),
                text: String::new(),
                sent: None,
                failures: 0,
                due: None,
                choices: Vec::new(),
            });
        correction.text = text;
        if correction.sent.is_some() {
            return true;
        }
        // Written, then taken back: there is nothing to save.
        if correction.text == correction.known && correction.choices.is_empty() {
            all.left.remove(document);
            return false;
        }
        correction.due = Some(after(PAUSE, document, cx));
        true
    })
}

/// Whether the user corrected a document since the window opened: how is no longer said.
pub(crate) fn known_how(cx: &App) -> bool {
    let all = cx.try_global::<Corrections>();
    all.is_some_and(|all| all.known_how)
}

/// The text its machine has of the document and what the user made of it, while that is not saved.
pub(crate) fn pending(document: &str, cx: &App) -> Option<(String, String)> {
    let correction = cx.try_global::<Corrections>()?.left.get(document)?;
    Some((correction.known.clone(), correction.text.clone()))
}

/// Chooses a passage of the document once what is written of it is saved; false when nothing waits.
pub(crate) fn choose(document: &str, choice: u64, take: bool, cx: &mut App) -> bool {
    with(cx, |all, _| {
        let correction = all.left.get_mut(document);
        correction
            .map(|correction| correction.choices.push((choice, take)))
            .is_some()
    })
}

/// The document is removed: what was written of it goes with it.
pub(crate) fn forget(document: &str, cx: &mut App) {
    with(cx, |all, _| all.left.remove(document));
}

fn after(wait: Duration, document: &str, cx: &mut App) -> Task<()> {
    let document = document.to_owned();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(wait).await;
        cx.update(|cx| {
            with(cx, |all, _| {
                if let Some(correction) = all.left.get_mut(&document) {
                    correction.send(&document);
                }
            })
        });
    })
}

impl Correction {
    /// Sends it, unless one before is on its way: it goes after that one.
    fn send(&mut self, document: &str) {
        if self.sent.is_some() {
            return;
        }
        let taken = self.asks.ask_told(
            "document.edit",
            json!({"document": document, "text": self.text, "from": self.known}),
            crate::extensions::Then::Documents(Then::saved(&self.session, document, &self.text)),
        );
        self.sent = Some(Sent {
            text: self.text.clone(),
            taken,
        });
    }
}

/// Its machine answered the correction that made `text` of the document.
pub(crate) fn answered(
    document: &str,
    text: &str,
    answer: Result<Value, String>,
    cx: &mut App,
) -> Option<Said> {
    // Not known to be done: sent again, what is there already changes nothing.
    let answer = answer.and_then(|answer| match answer["unknown"].as_str() {
        Some(why) => Err(why.to_owned()),
        None => Ok(answer),
    });
    if let Ok(answer) = &answer {
        if answer["masked"] == true {
            let what = "What looked like a secret was masked";
            toast(Toast::notice(what).detail("The text keeps the mask."), cx);
        }
        if let Some(over) = answer["over"].as_str() {
            let said = format!("With what you both wrote, it {over}.");
            toast(Toast::notice("This document is long").detail(said), cx);
        }
    }
    let (said, why) = with(cx, |all, cx| {
        let correction = all.left.get_mut(document)?;
        correction.sent.take_if(|sent| sent.text == text)?;
        let answer = match answer {
            Ok(answer) => answer,
            Err(why) => {
                let wait = AGAIN * 2u32.pow(correction.failures.min(4));
                correction.failures += 1;
                correction.due = Some(after(wait.min(LONGEST), document, cx));
                // Said once, however many times it is tried.
                return Some((Said::Not, (correction.failures == 1).then_some(why)));
            }
        };
        correction.failures = 0;
        correction.known = text.to_owned();
        let more = correction.text != correction.known;
        if more {
            correction.send(document);
        } else if let Some(done) = all.left.remove(document) {
            for (choice, take) in done.choices {
                done.asks.send(crate::actions::Command::Ask {
                    method: "document.choose".to_owned(),
                    params: json!({"document": document, "choice": choice, "take": take}),
                    then: crate::extensions::Then::Documents(Then::chosen(&done.session, document)),
                });
            }
        }
        let said = Said::Taken {
            text: text.to_owned(),
            waits: answer["waits"].as_str().map(str::to_owned),
            more,
        };
        Some((said, None))
    })?;
    if let Some(why) = why {
        toast(
            Toast::failure("Your correction is not saved yet")
                .detail(format!("{why}. It is kept here and tried again.")),
            cx,
        );
    }
    Some(said)
}

/// The window closes: what is not saved yet is sent, and waited for `wait` at most.
pub(crate) fn finish(wait: Duration, cx: &mut App) {
    let until = Instant::now() + wait;
    let left = || until.saturating_duration_since(Instant::now());
    with(cx, |all, _| {
        for (document, correction) in &mut all.left {
            if let Some(sent) = correction.sent.take_if(|sent| sent.text != correction.text)
                && sent.taken.recv_timeout(left()) == Ok(true)
            {
                correction.known = sent.text;
            }
            correction.send(document);
        }
        for sent in all.left.values().filter_map(|one| one.sent.as_ref()) {
            let _ = sent.taken.recv_timeout(left());
        }
    });
}
