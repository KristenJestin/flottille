//! The messages the user wrote to the root while it worked: the daemon gives each to the root
//! between its turns, and until then they stay under the conversation, drawn as waiting (quieter
//! than a message sent, with the sentence that says when it goes). Each one folds away once the
//! root read it, when the conversation shows it as a message like the others.
//!
//! A waiting message can still be changed (never one the root has read): Cancel takes it back,
//! Edit takes it back into the composer, Send now stops the root's turn and hands it this one next.
//! The daemon decides each, in one transaction; the window only asks.
//!
//! A message sent from the composer while the root works shows here at once, being sent, and
//! becomes the waiting one in its place once the daemon put it in the queue.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui_design_system::{
    Button, Icon, Item, Listing, Placement, changing, icon, palette, presence, space, tipped,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, Entity, InteractiveElement, IntoElement, ParentElement, Pixels,
    Render, SharedString, Styled, StyledImage as _, TestSupportExt as _, WeakEntity, Window,
    canvas, div, px,
};

use crate::a11y::Told as _;
use crate::actions::Command;
use crate::ask_dock::AskDock;
use crate::design::{Scale as _, radius};
use crate::session::{NOT_SENT_LINE, Pending, RETRY, Reply, SENDING};
use crate::session_link::Queued;
use crate::shell::Shell;
use flottille_protocol::words::READ_ONCE_TIDIED;

/// What a waiting message says of itself, in one short line; the whole sentence is its tooltip.
/// A message waits only while the root's turn runs, so it is always "after this step".
pub const WAITS: &str = "Queued · after this step";
pub const WAITS_FULL: &str = "Sent when the agent finishes its step";
/// What a message says of itself while the machine it is for is off (`why`: `server is offline
/// since 22:14`): it waits on this machine, sent once that one is back.
pub fn waits_for_machine(why: &str) -> String {
    format!("Queued · {why}")
}
/// The same, while the conversation is compacted: the root has no step to finish.
pub const WAITS_COMPACTION: &str = "Queued · after the compaction";
pub const WAITS_COMPACTION_FULL: &str = "Sent when the compaction of the conversation is over";

/// The answers the user gave from the card of an ask, which the root has not taken yet: they wait
/// as a message of the user does.
#[derive(Clone, PartialEq)]
pub struct GivenAnswers {
    pub seq: u64,
    /// The delivery that holds them, once the daemon said it: what is asked of it names it.
    pub delivery: Option<String>,
    pub title: String,
    pub when: SharedString,
    pub questions: Vec<flottille_core::question::Question>,
    pub answers: Vec<flottille_core::question::Answer>,
    /// The agent that asked is a bot, which takes them at once: they read as being sent.
    pub at_once: bool,
}

pub struct QueuedMessages {
    shell: WeakEntity<Shell>,
    /// How it asks its session's machine, given when its session's page is made (#1271).
    asks: Option<crate::actions::Actions>,
    /// The session's root: the only agent a message waits for.
    session: String,
    messages: Vec<Queued>,
    answers: Vec<GivenAnswers>,
    /// Where the card of an ask returns when its answers are taken back.
    dock: WeakEntity<AskDock>,
    /// The root's conversation is compacted: what waits, waits for that.
    compacting: bool,
    /// The messages sent from the composer while the root worked, not in the queue yet.
    pending: Vec<Pending>,
    /// The waiting messages that were one of those, by delivery: the key they are drawn under.
    aliases: HashMap<String, String>,
    list: Listing<Entry>,
    /// The messages a request was sent for and not answered yet: their buttons wait.
    asked: HashSet<String>,
    /// The pictures of the waiting messages, read back from the daemon by name.
    pictures: HashMap<String, Arc<gpui_kit::Image>>,
    /// The root is a bot, which takes a message at once (#2118): one that waits is still being
    /// sent, with nothing to change on it.
    at_once: bool,
    /// The bot tidies its memory, and reads what waits right after.
    tidying: bool,
    /// The waiting messages drawn already as the ones being sent, most of them in the conversation
    /// (#2439).
    drawn_as_sent: HashSet<String>,
    /// The messages and the answers the root read, by delivery, as its events say it: the
    /// conversation draws them, whatever an older read of the tree still lists (#2439).
    read: HashSet<String>,
    /// How high each bubble was last drawn: the room of one read folds away without its words, which
    /// the conversation draws already.
    heights: HashMap<String, Rc<Cell<Pixels>>>,
    /// The keys of what is drawn here, in the order it came: nothing moves above another.
    order: Vec<String>,
}

impl QueuedMessages {
    /// Asks through `asks`, its session's machine's actions, whichever machine is shown.
    pub fn asking(mut self, asks: crate::actions::Actions) -> Self {
        self.asks = Some(asks);
        self
    }

    pub fn new(shell: WeakEntity<Shell>, session: String) -> Self {
        Self {
            shell,
            asks: None,
            session,
            messages: Vec::new(),
            answers: Vec::new(),
            dock: WeakEntity::new_invalid(),
            compacting: false,
            pending: Vec::new(),
            aliases: HashMap::new(),
            list: Listing::default(),
            asked: HashSet::new(),
            pictures: HashMap::new(),
            at_once: false,
            tidying: false,
            drawn_as_sent: HashSet::new(),
            read: HashSet::new(),
            heights: HashMap::new(),
            order: Vec::new(),
        }
    }

    /// The root the messages wait for.
    pub fn session(&self) -> &str {
        &self.session
    }

    /// A picture of a waiting message, read back: its thumbnail shows.
    pub fn picture_read(
        &mut self,
        name: &str,
        picture: Arc<gpui_kit::Image>,
        cx: &mut Context<Self>,
    ) {
        self.pictures.insert(name.to_owned(), picture);
        cx.notify();
    }

    /// How many pictures of the waiting messages are read.
    pub fn pictures_read(&self) -> usize {
        self.messages
            .iter()
            .flat_map(|m| &m.pictures)
            .filter(|name| self.pictures.contains_key(*name))
            .count()
    }

    /// The root was given the deliveries `ids`: the frame that draws them in the conversation is the
    /// one they leave this list in.
    pub fn read(&mut self, ids: impl IntoIterator<Item = String>, cx: &mut Context<Self>) {
        self.read.extend(ids);
        cx.notify();
    }

    /// The deliveries `ids` were given back by a turn that failed: they wait again.
    pub fn given_back(&mut self, ids: &[String], cx: &mut Context<Self>) {
        self.read.retain(|read| !ids.contains(read));
        cx.notify();
    }

    fn is_read(&self, entry: &Entry) -> bool {
        match entry {
            Entry::Waiting(message) => self.read.contains(&message.delivery),
            Entry::Sending(pending) => {
                self.read.contains(&pending.delivery)
                    || pending
                        .accepted
                        .as_ref()
                        .is_some_and(|accepted| self.read.contains(&accepted.delivery))
            }
            Entry::Answers(given) => given
                .delivery
                .as_ref()
                .is_some_and(|delivery| self.read.contains(delivery)),
        }
    }

    /// Whether something is drawn here: what is sent now goes after it.
    pub fn holds_any(&self) -> bool {
        !self.answers.is_empty()
            || self.pending.iter().any(|p| p.refused.is_none())
            || self.messages.iter().any(|m| {
                !self.drawn_as_sent.contains(&m.delivery) && !self.read.contains(&m.delivery)
            })
    }

    /// The waiting messages drawn already as the ones being sent.
    pub fn drawn_as_sent(&self) -> &HashSet<String> {
        &self.drawn_as_sent
    }

    /// The waiting messages drawn already as the ones being sent: they are not drawn twice.
    pub fn set_drawn_as_sent(&mut self, drawn: HashSet<String>, cx: &mut Context<Self>) {
        if self.drawn_as_sent != drawn {
            self.drawn_as_sent = drawn;
            cx.notify();
        }
    }

    pub fn messages(&self) -> &[Queued] {
        &self.messages
    }

    /// Whether the root takes a message at once, as a bot does: what waits reads as being sent.
    pub fn set_at_once(&mut self, at_once: bool, cx: &mut Context<Self>) {
        if self.at_once != at_once {
            self.at_once = at_once;
            cx.notify();
        }
    }

    /// Whether what waits, waits for the bot to have tidied its memory: it says so.
    pub fn set_tidying(&mut self, tidying: bool, cx: &mut Context<Self>) {
        if self.tidying != tidying {
            self.tidying = tidying;
            cx.notify();
        }
    }

    /// What a message a bot has not read says of itself.
    fn said_of_sending(&self) -> &'static str {
        match self.tidying {
            true => READ_ONCE_TIDIED,
            false => SENDING,
        }
    }

    pub fn set_compacting(&mut self, compacting: bool, cx: &mut Context<Self>) {
        if self.compacting != compacting {
            self.compacting = compacting;
            cx.notify();
        }
    }

    pub fn set(&mut self, messages: Vec<Queued>, cx: &mut Context<Self>) {
        if self.messages != messages {
            self.aliases
                .retain(|delivery, _| messages.iter().any(|m| m.delivery == *delivery));
            self.messages = messages;
            cx.notify();
        }
    }

    /// The answers given from the cards of `dock` that wait.
    pub fn set_answers(
        &mut self,
        answers: Vec<GivenAnswers>,
        dock: WeakEntity<AskDock>,
        cx: &mut Context<Self>,
    ) {
        self.dock = dock;
        if self.answers != answers {
            self.answers = answers;
            cx.notify();
        }
    }

    /// The messages being sent that are to wait here.
    pub fn set_pending(&mut self, pending: Vec<Pending>, cx: &mut Context<Self>) {
        let said = |list: &[Pending]| -> Vec<(u64, Option<String>)> {
            list.iter().map(|p| (p.key, p.refused.clone())).collect()
        };
        if said(&self.pending) != said(&pending) {
            self.pending = pending;
            cx.notify();
        }
    }

    /// The message being sent `key` is the waiting `delivery` now: it is drawn in its place.
    pub fn alias(&mut self, delivery: String, key: u64, cx: &mut Context<Self>) {
        self.aliases.insert(delivery, sending_key(key));
        cx.notify();
    }

    fn reply(&self, cx: &gpui_kit::App) -> Option<Entity<Reply>> {
        let shell = self.shell.upgrade()?;
        shell.read(cx).reply_of(&self.session).cloned()
    }

    /// Asks the daemon to take the message back (`edit`: to put it back in the composer).
    pub fn unqueue(&mut self, delivery: &str, edit: bool, cx: &mut Context<Self>) {
        self.ask(
            delivery,
            |session, delivery| Command::Unqueue {
                session,
                delivery,
                edit,
            },
            cx,
        );
    }

    /// Asks the daemon to stop the root's turn and hand it this message next.
    pub fn send_now(&mut self, delivery: &str, cx: &mut Context<Self>) {
        self.ask(
            delivery,
            |session, delivery| Command::SendNow { session, delivery },
            cx,
        );
    }

    fn ask(
        &mut self,
        delivery: &str,
        command: impl FnOnce(String, String) -> Command,
        cx: &mut Context<Self>,
    ) {
        if !self.asked.insert(delivery.to_owned()) {
            return;
        }
        let command = command(self.session.clone(), delivery.to_owned());
        crate::commands::ask(&self.shell, &self.asks, command, cx);
        cx.notify();
    }

    /// The daemon answered for a message: its buttons are live again, and when it `left` the queue
    /// (taken back, or read by the root first) its bubble folds away without waiting for the next
    /// read of the tree.
    pub fn answered(&mut self, delivery: &str, left: bool, cx: &mut Context<Self>) {
        self.asked.remove(delivery);
        if left {
            self.messages.retain(|m| m.delivery != delivery);
            self.answers
                .retain(|given| given.delivery.as_deref() != Some(delivery));
        }
        cx.notify();
    }
}

/// The key a message being sent is drawn under, and the waiting one it becomes.
fn sending_key(key: u64) -> String {
    format!("pending-{key}")
}

/// A bubble under the conversation: a message waiting for the root, or one being sent.
#[derive(Clone)]
enum Entry {
    Waiting(Queued),
    Sending(Pending),
    Answers(GivenAnswers),
}

/// What a waiting message's buttons are called.
pub const SEND_NOW: &str = "Send now";
pub const EDIT: &str = "Edit";
pub const CANCEL: &str = "Cancel";

/// The id of one of a waiting message's buttons: `send-now`, `edit` or `cancel`.
pub fn queued_button(delivery: &str, which: &str) -> ElementId {
    ElementId::Name(format!("queued-{delivery}-{which}").into())
}

/// The id of a waiting message's bubble.
pub fn queued_id(delivery: &str) -> ElementId {
    ElementId::Name(format!("queued-{delivery}").into())
}

impl Render for QueuedMessages {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = cx.background_executor().now();
        let answers = self
            .answers
            .iter()
            .map(|given| (format!("ask-{}", given.seq), Entry::Answers(given.clone())));
        let messages = self
            .messages
            .iter()
            .filter(|m| !self.drawn_as_sent.contains(&m.delivery));
        let mut entries: Vec<(String, Entry)> = answers
            .chain(messages.map(|m| {
                let key = self.aliases.get(&m.delivery).cloned();
                (
                    key.unwrap_or_else(|| m.delivery.clone()),
                    Entry::Waiting(m.clone()),
                )
            }))
            .chain(
                self.pending
                    .iter()
                    .map(|p| (sending_key(p.key), Entry::Sending(p.clone()))),
            )
            .filter(|(_, entry)| !self.is_read(entry))
            .collect();
        self.order
            .retain(|key| entries.iter().any(|(shown, _)| shown == key));
        for (key, _) in &entries {
            if !self.order.contains(key) {
                self.order.push(key.clone());
            }
        }
        entries.sort_by_key(|(key, _)| self.order.iter().position(|shown| shown == key));
        self.list.sync(entries, now, cx.reduce_motion());
        let p = palette(cx);
        let listed: Vec<(String, Entry, Placement)> = self
            .list
            .rows()
            .map(|row| (row.key.to_owned(), row.value.clone(), row.placement))
            .collect();
        self.heights
            .retain(|key, _| listed.iter().any(|(shown, ..)| shown == key));
        let items: Vec<AnyElement> = listed
            .into_iter()
            .map(|(key, entry, placement)| {
                let height = self.heights.entry(key.clone()).or_default().clone();
                // Read, it is on its way out: the conversation has its words, its room alone folds
                // away.
                if self.is_read(&entry) {
                    return Item::new(
                        ElementId::Name(format!("queued-item-{key}").into()),
                        placement,
                        div().h(height.get()),
                    )
                    .into_any_element();
                }
                let (text, commands, quotes) = match &entry {
                    Entry::Waiting(m) => (m.text.clone(), m.commands.clone(), m.quotes.clone()),
                    Entry::Sending(p) => (p.text.clone(), Vec::new(), p.quotes.clone()),
                    Entry::Answers(_) => Default::default(),
                };
                // The passages it quotes that do not stand in its words (an older window's), each
                // with its answer, above its own words (#1933); the others are chips where they
                // were put (#2122).
                let placed = crate::quotes::Quotes::placed_in(&text, &quotes);
                let quoted: Vec<AnyElement> = quotes
                    .iter()
                    .enumerate()
                    .filter(|(n, _)| !placed[*n])
                    .map(|(n, quote)| {
                        div()
                            .id(ElementId::Name(
                                format!("queued-{key}-quote-{n}-said").into(),
                            ))
                            .flex()
                            .flex_col()
                            .child(gpui_design_system::QuoteBlock::new(
                                ElementId::Name(format!("queued-{key}-quote-{n}").into()),
                                quote.text.clone(),
                            ))
                            .when(!quote.answer.is_empty(), |d| {
                                d.child(
                                    div()
                                        .id(ElementId::Name(
                                            format!("queued-{key}-quote-{n}-answer").into(),
                                        ))
                                        .pt(space::XS)
                                        .text_interface()
                                        .text_color(p.mute)
                                        .child(quote.answer.clone())
                                        .test_support(),
                                )
                            })
                            .test_support()
                            .into_any_element()
                    })
                    .collect();
                let said_whole = match quotes.first() {
                    Some(first) if text.trim().is_empty() => first.text.clone(),
                    _ => text.clone(),
                };
                let text = SharedString::from(text);
                let pictures: Vec<Option<Arc<gpui_kit::Image>>> = match &entry {
                    Entry::Waiting(m) => m
                        .pictures
                        .iter()
                        .map(|name| self.pictures.get(name).cloned())
                        .collect(),
                    Entry::Sending(p) => p.images.iter().cloned().map(Some).collect(),
                    Entry::Answers(_) => Vec::new(),
                };
                let count = pictures.len();
                let thumbs = (!pictures.is_empty()).then(|| {
                    div()
                        .id(ElementId::Name(format!("queued-{key}-images").into()))
                        .flex()
                        .flex_wrap()
                        .justify_end()
                        .gap(space::SM)
                        .children(pictures.into_iter().enumerate().map(|(n, picture)| {
                            let thumb = div()
                                .id(ElementId::Name(format!("queued-{key}-image-{n}").into()))
                                .flex_none()
                                .size(px(40.))
                                .rounded(radius::SMALL)
                                .border_1()
                                .border_color(p.line2)
                                .bg(p.card)
                                .overflow_hidden();
                            match picture {
                                Some(picture) => thumb.child(
                                    gpui_kit::img(picture)
                                        .size_full()
                                        .rounded(radius::SMALL)
                                        .object_fit(gpui_kit::ObjectFit::Cover),
                                ),
                                None => thumb,
                            }
                            .test_support()
                        }))
                });
                // What the user typed, each command and each picture a chip where it was put: a
                // marker typed by hand, with no picture of its place, stays text.
                let pieces = crate::tokens::pieces_of(
                    &text,
                    |name| commands.iter().any(|known| known == name),
                    |at, found| {
                        (at < count).then(|| {
                            gpui_design_system::Token::new(
                                format!("picture-{at}"),
                                crate::tokens::sent_picture_look(found.number, &found.name),
                            )
                        })
                    },
                );
                let sending = matches!(entry, Entry::Sending(_));
                let pieces = crate::tokens::shown_chips(pieces, sending);
                let pieces = crate::quotes::Quotes::shown(pieces, &quotes);
                let shown = match crate::tokens::has_tokens(&pieces) {
                    false => text.clone().into_any_element(),
                    true => gpui_design_system::TokenText::new(
                        SharedString::from(format!("queued-{key}-tokens")),
                        pieces,
                    )
                    .into_any_element(),
                };
                // One line says where it is: waiting, being sent, or refused and why.
                let waits_id = ElementId::Name(format!("queued-{key}-waits").into());
                let being_sent = self.said_of_sending();
                let line = |glyph: Icon, said: SharedString, ink| {
                    div()
                        .id(waits_id.clone())
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(space::XS)
                        .text_small()
                        .text_color(ink)
                        .reads(said.clone())
                        .child(icon(glyph).size(px(11.)).flex_none().text_color(ink))
                        .child(div().min_w_0().child(said))
                };
                let (said, line) = match &entry {
                    // A bot's: it is being sent, as any message to a person is (#2118).
                    Entry::Waiting(_) if self.at_once => (
                        SharedString::from(being_sent),
                        line(Icon::Clock, being_sent.into(), p.faint)
                            .test_support()
                            .into_any_element(),
                    ),
                    // So are the answers of its card (#2439).
                    Entry::Answers(given) if given.at_once => (
                        SharedString::from(being_sent),
                        line(Icon::Clock, being_sent.into(), p.faint)
                            .test_support()
                            .into_any_element(),
                    ),
                    Entry::Waiting(_) | Entry::Answers(_) => {
                        let (waits, full) = match self.compacting {
                            true => (WAITS_COMPACTION, WAITS_COMPACTION_FULL),
                            false => (WAITS, WAITS_FULL),
                        };
                        let tip = tipped(
                            line(Icon::Clock, waits.into(), p.faint),
                            full,
                            16.,
                            window,
                            cx,
                        )
                        .into_any_element();
                        // What it waits for changes under it: the sentence fades to the next.
                        (
                            SharedString::from(waits),
                            changing(
                                ElementId::Name(format!("queued-{key}-waits-for").into()),
                                waits,
                                move |_| tip,
                            )
                            .into_any_element(),
                        )
                    }
                    Entry::Sending(Pending {
                        refused: Some(why), ..
                    }) => {
                        let said = SharedString::from(format!("{NOT_SENT_LINE} · {why}"));
                        (
                            said.clone(),
                            line(Icon::Warning, said, p.fail)
                                .test_support()
                                .into_any_element(),
                        )
                    }
                    Entry::Sending(_) => (
                        SharedString::from(being_sent),
                        line(Icon::Clock, being_sent.into(), p.faint)
                            .test_support()
                            .into_any_element(),
                    ),
                };
                let line = changing(
                    ElementId::Name(format!("queued-{key}-line").into()),
                    said,
                    move |_| line,
                );
                let bubble = div().id(queued_id(&key));
                let bubble = match &entry {
                    Entry::Answers(given) => bubble
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(space::XS)
                        .child(crate::question_card::answered_card(
                            &format!("queued-{key}"),
                            &given.title,
                            given.when.clone(),
                            (&given.questions, &given.answers),
                            false,
                            window,
                            cx,
                        ))
                        .child(line)
                        .test_support(),
                    _ => bubble
                        .max_w(px(540.))
                        .flex()
                        .flex_col()
                        .gap(space::XS)
                        .border_1()
                        .border_color(p.line2)
                        .rounded_tl(radius::BUBBLE)
                        .rounded_tr(radius::BUBBLE)
                        .rounded_bl(radius::BUBBLE)
                        .rounded_br(radius::TAIL)
                        .px(space::MD)
                        .py(space::SM)
                        .reads(SharedString::from(said_whole))
                        .children(thumbs)
                        .children(quoted)
                        .when(!text.is_empty(), |d| {
                            d.child(
                                div()
                                    .id(ElementId::Name(format!("queued-{key}-text").into()))
                                    .max_h(px(60.))
                                    .overflow_hidden()
                                    .text_interface()
                                    .text_color(p.mute)
                                    .child(shown)
                                    .test_support(),
                            )
                        })
                        .child(line)
                        .test_support(),
                };
                let waiting = match &entry {
                    Entry::Waiting(message) if !self.at_once => {
                        Some((message.delivery.clone(), None))
                    }
                    Entry::Answers(given) if !given.at_once => given
                        .delivery
                        .clone()
                        .map(|delivery| (delivery, Some(given.seq))),
                    _ => None,
                };
                let buttons: Vec<AnyElement> = match &entry {
                    Entry::Waiting(_) | Entry::Answers(_) if waiting.is_none() => Vec::new(),
                    Entry::Waiting(_) | Entry::Answers(_) => {
                        let (delivery, asked) = waiting.unwrap_or_default();
                        let waiting = self.asked.contains(&delivery);
                        let button = |which: &str, label: &str, glyph: Icon| {
                            Button::quiet(queued_button(&key, which), label.to_owned())
                                .leading(glyph)
                                .disabled(waiting)
                        };
                        let on =
                            |act: fn(&mut QueuedMessages, &str, &mut Context<QueuedMessages>)| {
                                let delivery = delivery.clone();
                                cx.listener(move |this, _, _, cx| act(this, &delivery, cx))
                            };
                        vec![
                            button("send-now", SEND_NOW, Icon::Send)
                                .on_click(on(|this, delivery, cx| this.send_now(delivery, cx)))
                                .into_any_element(),
                            button("edit", EDIT, crate::glyphs::MESSAGE)
                                .on_click({
                                    let delivery = delivery.clone();
                                    cx.listener(move |this, _, _, cx| {
                                        // Answers go back to their card, words to the composer.
                                        if let Some(seq) = asked {
                                            this.dock
                                                .update(cx, |dock, _| dock.take_back(seq))
                                                .ok();
                                        }
                                        this.unqueue(&delivery, asked.is_none(), cx)
                                    })
                                })
                                .into_any_element(),
                            button("cancel", CANCEL, Icon::Close)
                                .on_click(on(|this, delivery, cx| {
                                    this.unqueue(delivery, false, cx)
                                }))
                                .into_any_element(),
                        ]
                    }
                    Entry::Sending(pending) if pending.refused.is_some() => {
                        let sent = pending.key;
                        vec![
                            Button::quiet(queued_button(&key, "retry"), RETRY)
                                .leading(Icon::Restart)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(reply) = this.reply(cx) {
                                        reply.update(cx, |reply, cx| reply.retry(sent, cx));
                                    }
                                }))
                                .into_any_element(),
                            Button::quiet(queued_button(&key, "edit"), EDIT)
                                .leading(crate::glyphs::MESSAGE)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if let Some(reply) = this.reply(cx) {
                                        reply.update(cx, |reply, cx| {
                                            reply.edit_pending(sent, window, cx)
                                        });
                                    }
                                }))
                                .into_any_element(),
                        ]
                    }
                    Entry::Sending(_) => Vec::new(),
                };
                let has_buttons = !buttons.is_empty();
                let buttons = div()
                    .id(ElementId::Name(format!("queued-{key}-buttons").into()))
                    .flex()
                    .justify_end()
                    .gap(space::XS)
                    .children(buttons)
                    .test_support();
                // The gap under it is its own: it folds away with it.
                let measure = canvas(
                    move |bounds, _, _| height.set(bounds.size.height),
                    |_, _, _, _| {},
                );
                let content = div()
                    .relative()
                    .child(measure.absolute().size_full())
                    .pb(space::SM)
                    .flex()
                    .flex_col()
                    .items_end()
                    // A flex item, which shrinks to the room there is: the words under it wrap.
                    .child(div().w_full().flex().justify_end().child(bubble.min_w_0()))
                    .child(
                        presence(
                            ElementId::Name(format!("queued-{key}-buttons-shown").into()),
                            has_buttons,
                            buttons,
                        )
                        .space(space::XS),
                    );
                Item::new(
                    ElementId::Name(format!("queued-item-{key}").into()),
                    placement,
                    content,
                )
                .into_any_element()
            })
            .collect();
        div()
            .id("queued")
            .w_full()
            .flex()
            .flex_col()
            .children(items)
            .test_support()
    }
}

/// The sentence the daemon gives for a message the root read before it could be changed.
pub const ALREADY_READ: &str = "already read by the agent";

/// The toast a refused request says. A message the root read first is a title of its own, and
/// the message shows as sent, like the others; any other refusal says what was not done.
pub fn refused_toast(why: &str, not_done: &str) -> gpui_design_system::Toast {
    if why == ALREADY_READ {
        return gpui_design_system::Toast::failure("Already read by the agent")
            .detail("It is sent: it shows in the conversation.");
    }
    gpui_design_system::Toast::failure(not_done.to_owned()).detail(why.to_owned())
}
