//! What the composer sends: a message on its way, refused, taken back, answered.

use gpui_design_system::{Piece, Toast, toast};
use gpui_kit::{Context, Focusable as _, Window};

use super::{NOT_SENT, Reply};
use crate::actions::{AttachedFile, Command, Pasted, Picture};
use crate::attachments::STILL_SCALING;
use crate::session::waiting::{Accepted, Pending};

impl Reply {
    /// Deletes a file kept from a message taken back, which the message sent now leaves out.
    fn forget_file(&self, name: String) {
        self.asks.send(Command::ForgetFile {
            session: self.session.clone(),
            name,
        });
    }

    /// Sends what the field holds to the root agent: it leaves the composer at once and shows as
    /// a message being sent until the daemon records it.
    pub fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Each picture's chip goes as its marker, where the agent finds it (#773), and each pasted
        // text's as its marker with the text as a file (#848), and each quote's as its marker
        // (#2122): the agent reads what was written in its order.
        let (message, quotes) = self.message_now(cx);
        let message = message.trim().to_owned();
        if self.sending {
            return;
        }
        // A picture that is not there yet would be left behind: the sender waits for it.
        if self.is_scaling() {
            return toast(Toast::failure(NOT_SENT).detail(STILL_SCALING), cx);
        }
        if message.is_empty() && self.attached.is_empty() && self.quotes.is_empty() {
            return;
        }
        for name in self.attached.forget() {
            self.forget_file(name);
        }
        let key = self.next_pending;
        self.next_pending += 1;
        // A bot's questions wait for their card, whatever is written to it. Another machine is told
        // only once it was seen on a build that takes it: one of before would refuse the message.
        let seen = (!self.to_bot && crate::machines::front_takes_seen(cx)).then(|| {
            let shown = self.dock.upgrade().and_then(|dock| {
                // The card shown, unfolded and not answered yet.
                let card = dock.read(cx).shown()?.read(cx);
                (!card.is_folded() && !card.is_sent(cx)).then(|| card.seq())
            });
            shown.into_iter().collect()
        });
        self.pending.push(Pending {
            key,
            seen,
            text: message,
            quotes,
            images: self.attached.take(cx),
            texts: self.attached.take_texts(cx),
            files: self.attached.take_files(cx),
            refused: None,
            accepted: None,
            queued: self.running || self.tidying || self.waits || self.sends_under(),
            since: None,
            delivery: format!(
                "user-{}{}",
                flottille_core::agent::new_id().unwrap_or_default(),
                flottille_core::agent::new_id().unwrap_or_default()
            ),
        });
        self.quotes.take();
        self.has_text = false;
        self.tokens
            .update(cx, |field, cx| field.set_value(Vec::new(), window, cx).ok());
        self.typed("", cx);
        // Sent: its draft goes now, not 500 ms later, so that a window closed right after does
        // not bring the sent words back.
        self.keep_draft_now(cx);
        self.ask(key, cx);
    }

    /// Sends `text` as the user's message, as the composer sends one and without touching what is
    /// written in it (#2642): it shows from the moment it is sent and a refusal is its own, with
    /// Retry and Edit. Whether it was taken: one is not while another is being asked.
    pub fn say(&mut self, text: String, cx: &mut Context<Self>) -> bool {
        if self.sending {
            return false;
        }
        let key = self.next_pending;
        self.next_pending += 1;
        self.pending.push(Pending {
            key,
            seen: None,
            text,
            quotes: Vec::new(),
            images: Vec::new(),
            texts: Vec::new(),
            files: Vec::new(),
            refused: None,
            accepted: None,
            queued: self.running || self.tidying || self.waits || self.sends_under(),
            since: None,
            delivery: format!(
                "user-{}{}",
                flottille_core::agent::new_id().unwrap_or_default(),
                flottille_core::agent::new_id().unwrap_or_default()
            ),
        });
        self.ask(key, cx);
        true
    }

    /// Whether a message being sent goes over the composer: the next goes after it.
    fn sends_under(&self) -> bool {
        self.pending.iter().any(|p| p.queued && p.refused.is_none())
    }

    /// Asks the daemon to take the message `key`.
    fn ask(&mut self, key: u64, cx: &mut Context<Self>) {
        let Some(pending) = self.pending.iter().find(|p| p.key == key) else {
            return;
        };
        self.sending = true;
        let command = Command::Reply {
            session: self.session.clone(),
            key,
            message: pending.text.clone(),
            images: pending
                .images
                .iter()
                .map(|image| Picture {
                    mime: image.format.mime_type().to_owned(),
                    bytes: image.bytes.clone(),
                })
                .collect(),
            texts: pending.texts.clone(),
            files: pending.files.clone(),
            // A bot's compaction is Flottille's own, never offered on its page.
            compact: self.compact_offer().filter(|_| !self.to_bot),
            to_bot: self.to_bot,
            quotes: pending.quotes.clone(),
            delivery: pending.delivery.clone(),
            seen: pending.seen.clone(),
        };
        self.asks.send(command);
        cx.notify();
    }

    /// Sends again a message the daemon refused: it shows as being sent again, in its place.
    pub fn retry(&mut self, key: u64, cx: &mut Context<Self>) {
        if self.sending {
            return;
        }
        let Some(pending) = self.pending.iter_mut().find(|p| p.key == key) else {
            return;
        };
        if pending.refused.take().is_none() {
            return;
        }
        pending.accepted = None;
        pending.since = None;
        self.ask(key, cx);
    }

    /// Puts a message the daemon refused back in the composer: it leaves the conversation.
    pub fn edit_pending(&mut self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self
            .pending
            .iter()
            .position(|p| p.key == key && p.refused.is_some())
        else {
            return;
        };
        let pending = self.pending.remove(at);
        let pictures = pending
            .images
            .iter()
            .map(|image| Picture {
                mime: image.format.mime_type().to_owned(),
                bytes: image.bytes.clone(),
            })
            .collect();
        self.restore_all(
            &pending.text,
            pictures,
            (pending.texts, pending.files),
            pending.quotes,
            true,
            window,
            cx,
        );
    }

    /// The message `key` is recorded: it is shown as the daemon has it now.
    pub fn resolve(&mut self, key: u64, cx: &mut Context<Self>) -> Option<Pending> {
        let at = self.pending.iter().position(|p| p.key == key)?;
        cx.notify();
        Some(self.pending.remove(at))
    }

    /// A waiting message taken back to be changed: its text goes at the end of what the field
    /// holds, so that nothing typed is lost, and its pictures join the ones already attached.
    pub fn restore(
        &mut self,
        text: &str,
        pictures: Vec<Picture>,
        quotes: Vec<flottille_protocol::Quote>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.restore_all(text, pictures, Default::default(), quotes, true, window, cx);
    }

    /// [`Reply::restore`], with the pasted texts and the files the message carried: their markers
    /// become their chips again, each quote's too where it stood (one of an older window's goes
    /// after the text, its answer after it).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn restore_all(
        &mut self,
        text: &str,
        pictures: Vec<Picture>,
        carried: (Vec<Pasted>, Vec<AttachedFile>),
        quotes: Vec<flottille_protocol::Quote>,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Its pictures' markers become their chips again, its commands once they are known.
        let (text, keys) = crate::quotes::Quotes::restore(text, quotes, cx);
        let restored = self.attached.restore_with(&text, pictures, carried, cx);
        let restored = crate::quotes::Quotes::chips(restored, &keys, cx);
        let mut pieces = self.tokens.read(cx).value(cx);
        if crate::tokens::sent_text(&pieces, |_| None)
            .trim()
            .is_empty()
        {
            pieces = restored;
        } else {
            if let Some(Piece::Text(last)) = pieces.last_mut() {
                *last = last.trim_end().to_owned().into();
            }
            pieces.push(Piece::Text("\n".into()));
            pieces.extend(restored);
        }
        self.tokens
            .update(cx, |field, cx| field.set_value(pieces, window, cx).ok());
        self.quotes.follow(&self.tokens, cx);
        let joined = self.field.read(cx).value().to_string();
        let end = joined.len();
        self.field
            .update(cx, |field, cx| field.set_selected_range(end..end, cx));
        self.has_text = !joined.trim().is_empty();
        self.typed(&joined, cx);
        // Put back by code, not typed: a message that ends with a command is not asking for the
        // list, and Enter sends it.
        self.dismissed = self.slash.is_some();
        self.rechip = true;
        self.list_commands(cx);
        // A draft read at opening does not take the focus from where the user put it.
        if focus {
            let focus = self.field.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    /// What the daemon answered for the message `key`: it waits to be recorded, or it stays
    /// where it is, refused, with why.
    pub fn replied(&mut self, key: u64, answer: Result<Accepted, String>, cx: &mut Context<Self>) {
        self.sending = false;
        // An answer to a message answered already (said refused by the agent's end) is late.
        let Some(at) = self
            .pending
            .iter()
            .position(|p| p.key == key && p.in_flight())
        else {
            return cx.notify();
        };
        match answer {
            Ok(accepted) => {
                let left = self.left.remove(&accepted.delivery);
                self.pending[at].accepted = Some(accepted);
                match left {
                    Some(Some(why)) => self.pending[at].refused = Some(why),
                    Some(None) => {
                        self.pending.remove(at);
                    }
                    None => {}
                }
            }
            Err(why) => self.pending[at].refused = Some(why),
        }
        cx.notify();
    }

    /// A delivery left the queue: taken back (`why` is `None`), or never to be read, and why.
    /// The message it is leaves, or stays refused; one not answered yet finds it on its answer.
    pub fn delivery_left(&mut self, delivery: &str, why: Option<String>, cx: &mut Context<Self>) {
        let Some(at) = self.pending.iter().position(|p| p.is(delivery)) else {
            if self.pending.iter().any(Pending::in_flight) {
                self.left.insert(delivery.to_owned(), why);
            }
            return;
        };
        match why {
            Some(why) => self.pending[at].refused = Some(why),
            None => {
                self.pending.remove(at);
            }
        }
        cx.notify();
    }

    /// The root ended or failed: what it took and has not read yet will never be, and says why.
    pub fn root_ended(&mut self, why: &str, cx: &mut Context<Self>) {
        let mut changed = false;
        for pending in &mut self.pending {
            if pending.accepted.is_some() && pending.refused.is_none() {
                pending.refused = Some(why.to_owned());
                changed = true;
            }
        }
        if changed {
            cx.notify();
        }
    }

    /// Stamps the messages just sent with the last event of the conversation shown.
    pub(in crate::session) fn stamp(&mut self, last: u64) {
        for pending in &mut self.pending {
            pending.since.get_or_insert(last);
        }
    }
}
