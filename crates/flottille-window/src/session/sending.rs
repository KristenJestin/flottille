//! The messages on their way: drawn before the daemon records them, refused, read.

use std::collections::HashSet;

use gpui_kit::{App, Context};

use super::SessionPage;
use super::waiting::Pending;

/// What a message the daemon refused says before its reason.
pub const NOT_SENT_LINE: &str = "Not sent";
/// The button of a refused message that sends it again.
pub const RETRY: &str = "Retry";
/// Why a message the daemon took is not sent after all: the agent failed, or ended, first.
pub const AGENT_FAILED: &str = "the agent failed before it read it";

pub const AGENT_ENDED: &str = "the session ended before the agent read it";
pub const NEVER_READ: &str = "the agent ended before it read it";
pub const NOT_INTERRUPTED: &str = "The turn was not interrupted";

impl SessionPage {
    /// Shows the messages being sent where they are to be, each in the place it was sent to until
    /// the agent reads it (#2439): in the conversation, or under it with the waiting ones
    /// (`Pending::queued`). One under it that the daemon put in the queue is the waiting one now;
    /// one in the conversation stays there, whatever holds it.
    pub(super) fn sync_pending(&mut self, cx: &mut Context<Self>) {
        let queued: Vec<String> = self
            .queued
            .read(cx)
            .messages()
            .iter()
            .map(|m| m.delivery.clone())
            .collect();
        let under: Vec<(u64, String)> = self
            .reply
            .read(cx)
            .pending()
            .iter()
            .filter(|p| p.queued && p.refused.is_none())
            .filter_map(|p| {
                let delivery = &p.accepted.as_ref()?.delivery;
                queued.contains(delivery).then(|| (p.key, delivery.clone()))
            })
            .collect();
        for (key, delivery) in under {
            self.queued
                .update(cx, |queued, cx| queued.alias(delivery, key, cx));
            self.reply.update(cx, |reply, cx| reply.resolve(key, cx));
        }
        let hidden = self.drawn_as_sent(&queued, cx);
        self.queued
            .update(cx, |queued, cx| queued.set_drawn_as_sent(hidden, cx));
        // What was sent is recorded after the last event the root's conversation shows now.
        if self.shown == self.opened.id {
            let last = self.conversation.read(cx).model.last_seq();
            self.reply.update(cx, |reply, _| reply.stamp(last));
        }
        let all = self.reply.read(cx).pending().to_vec();
        let (conversation, this) = (self.conversation.clone(), &*self);
        conversation.update(cx, |view, cx| view.sync_pending(&all, this, cx));
        let waiting: Vec<Pending> = self
            .reply
            .read(cx)
            .pending()
            .iter()
            .filter(|p| p.queued)
            .cloned()
            .collect();
        self.queued
            .update(cx, |queued, cx| queued.set_pending(waiting, cx));
        self.say_what_waits(cx);
        // A bot's face listens while what was sent waits to be read: busy, as in a turn, wherever it
        // is drawn. Only the face moves, its state stays the one the daemon gives.
        if self.bot.is_some() {
            crate::bots::say_listening(self.id(), self.bot_listening(cx), cx);
            cx.notify();
        }
    }

    /// Which of the messages the daemon lists as waiting (`queued`) are drawn already as the ones
    /// sent from here: those of the conversation, and those under it the daemon has not answered yet.
    fn drawn_as_sent(&self, queued: &[String], cx: &App) -> HashSet<String> {
        let root = self.shown == self.opened.id;
        self.reply
            .read(cx)
            .pending()
            .iter()
            // Another agent's conversation is shown: what waits for the root is said under it.
            .filter(|p| p.refused.is_none() && (root || p.queued))
            .flat_map(|p| {
                let accepted = p.accepted.as_ref().map(|a| a.delivery.clone());
                accepted.into_iter().chain([p.delivery.clone()])
            })
            .filter(|delivery| queued.contains(delivery))
            .collect()
    }

    /// What the root's events say of what waits: what it was given leaves the list over the composer
    /// as the conversation draws it, what a turn that failed gave back is there again.
    pub(super) fn note_read(&mut self, event: &flottille_protocol::Event, cx: &mut Context<Self>) {
        let read = match event.name.as_str() {
            "agent.prompted" => true,
            "delivery.given_back" => false,
            _ => return,
        };
        let ids: Vec<String> = event.data["deliveries"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|id| id.as_str().map(str::to_owned))
            .collect();
        self.queued.update(cx, |queued, cx| match read {
            true => queued.read(ids, cx),
            false => queued.given_back(&ids, cx),
        });
        self.say_what_waits(cx);
    }

    /// What the root's events say of the messages being sent: one taken back leaves, one that
    /// will never be read (its agent ended) stays, refused with why.
    pub(super) fn sending_left(
        &mut self,
        event: &flottille_protocol::Event,
        cx: &mut Context<Self>,
    ) {
        let data = &event.data;
        let reason = data["reason"].as_str().unwrap_or_default();
        let ids = || -> Vec<String> {
            data["deliveries"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|id| id.as_str().map(str::to_owned))
                .collect()
        };
        let reply = self.reply.clone();
        match event.name.as_str() {
            "agent.failed" => {
                let why = format!("{AGENT_FAILED}: {reason}");
                reply.update(cx, |reply, cx| reply.root_ended(&why, cx));
            }
            "agent.ended" => {
                let why = format!("{AGENT_ENDED}: {reason}");
                reply.update(cx, |reply, cx| reply.root_ended(&why, cx));
            }
            "delivery.withdrawn" => reply.update(cx, |reply, cx| {
                for id in ids() {
                    reply.delivery_left(&id, None, cx);
                }
            }),
            "delivery.superseded" => reply.update(cx, |reply, cx| {
                for id in ids() {
                    reply.delivery_left(&id, Some(NEVER_READ.to_owned()), cx);
                }
            }),
            _ => {}
        }
    }
}
