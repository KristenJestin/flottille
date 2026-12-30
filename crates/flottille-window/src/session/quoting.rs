//! A passage selected in the conversation, quoted, and found again.

use gpui_design_system::{Toast, space, toast};
use gpui_kit::base::TextSelection;
use gpui_kit::{
    Context, Div, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels,
    Styled, WeakEntity, Window, canvas, px,
};

use super::SessionPage;
use super::row::Row;
use crate::loading::SessionStarting;
use flottille_protocol::QuoteSource;

impl SessionPage {
    /// A press of the mouse in the conversation ended at `at`: Quote stands there when it ended
    /// a selection, and goes when it did not.
    fn selection_ended(&mut self, at: gpui_kit::Point<Pixels>, cx: &mut Context<Self>) {
        let conversation = self.conversation.read(cx);
        self.quote_passage = conversation.selected_passage(cx);
        let quote_at = match self.quote_passage {
            Some(_) => conversation.quote_at(at, cx),
            None => None,
        };
        if self.quote_at != quote_at {
            if let Some(quote) = &quote_at {
                conversation.keep_drawn(quote, cx);
            }
            self.quote_at = quote_at;
            cx.notify();
        }
    }

    /// A press in the conversation: Quote, if it stood by a selection, goes, unless the press goes
    /// on a sequence of clicks (a triple click after the double click that selected a word): the
    /// selection grows, and Quote stays for it until the press is released (#2122).
    fn selection_begun(
        &mut self,
        event: &gpui_kit::MouseDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.click_count > 1 {
            return;
        }
        if self.quote_at.take().is_some() {
            cx.notify();
        }
    }

    fn selection_released(
        &mut self,
        event: &gpui_kit::MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selection_ended(event.position, cx);
    }

    /// Quotes what is selected in the conversation into the session's composer (Quote, or
    /// `Ctrl+Shift+Q`): its chip unfolds in the field where the caret was, the selection is
    /// cleared and the caret goes right after the chip (#1933, #2122). Nothing selected, nothing
    /// happens.
    pub fn quote_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let found = self.conversation.read(cx).selected_passage(cx);
        self.quote_passage = None;
        self.quote_found(found, window, cx);
    }

    /// Quote was clicked: what was selected when it showed is quoted. The press on it may have
    /// cleared the selection already.
    pub fn quote_offer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let found = self.quote_passage.take();
        self.quote_found(found, window, cx);
    }

    fn quote_found(
        &mut self,
        found: Option<(u64, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.quote_at = None;
        cx.notify();
        let Some((seq, text)) = found else {
            return;
        };
        let quote = flottille_protocol::Quote {
            text: text.trim_matches('\n').to_owned(),
            answer: String::new(),
            from: Some(QuoteSource {
                agent: self.shown.clone(),
                seq,
            }),
        };
        TextSelection::clear(window, cx);
        self.reply
            .update(cx, |reply, cx| reply.quote(quote, window, cx));
    }

    /// A quote of a message the user sent was clicked: the message it was written in is shown,
    /// the list going to it and lighting it, its conversation first when it is another agent's,
    /// and the pages before those read until it is in them (#1933).
    pub fn show_quoted(&mut self, from: &QuoteSource, _: &mut Window, cx: &mut Context<Self>) {
        if from.agent != self.shown {
            // Written in another agent's conversation: shown first, unless it is gone.
            if !self.tree.iter().any(|a| a.id == from.agent) {
                self.quoted_wanted = None;
                return toast(Toast::failure(QUOTED_GONE), cx);
            }
            self.quoted_wanted = Some(from.clone());
            self.select(&from.agent, cx);
            return;
        }
        self.quoted_wanted = Some(from.clone());
        self.seek_quoted(cx);
    }

    /// Goes on looking for the message a quote was written in, once the conversation it is in
    /// shows: it is shown when read, an earlier page is asked while there is one before it, and
    /// the search ends when it is gone from the conversation.
    pub(super) fn seek_quoted(&mut self, cx: &mut Context<Self>) {
        let Some(from) = self.quoted_wanted.clone() else {
            return;
        };
        if from.agent != self.shown {
            // Another conversation was chosen meanwhile: the search is over.
            self.quoted_wanted = None;
            return;
        }
        let view = self.conversation.clone();
        if let Some(at) = view.read(cx).row_of(from.seq) {
            self.quoted_wanted = None;
            view.update(cx, |view, cx| view.show_row(at, cx));
            return;
        }
        let (oldest, earlier) = {
            let view = view.read(cx);
            (view.oldest(), view.has_earlier())
        };
        match oldest {
            // Not read yet: the first page comes.
            None => {}
            Some(oldest) if from.seq < oldest && earlier => self.show_earlier(cx),
            Some(_) => {
                self.quoted_wanted = None;
                toast(Toast::failure(QUOTED_GONE), cx);
            }
        }
    }

    /// `conversation` with what the page draws over it, a session that starts, and what follows
    /// the selections in it: Quote stands by where one ends (#1933).
    pub(crate) fn over_conversation(
        page: WeakEntity<Self>,
        conversation: Div,
        starting: Option<Entity<SessionStarting>>,
    ) -> Div {
        let (begun, released) = (page.clone(), page.clone());
        conversation
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                begun
                    .update(cx, |page, cx| page.selection_begun(event, window, cx))
                    .ok();
            })
            .on_mouse_up(MouseButton::Left, move |event, window, cx| {
                released
                    .update(cx, |page, cx| page.selection_released(event, window, cx))
                    .ok();
            })
            .child(quote_hold(page))
            .children(starting)
    }
}

/// Follows each press of the window, caught on the way down before the text selection clears on
/// it: one begun while Quote stands holds it until it is released (`quote_held`).
fn quote_hold(page: WeakEntity<SessionPage>) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            let down = page.clone();
            window.on_mouse_event(move |event: &gpui_kit::MouseDownEvent, phase, _, cx| {
                if phase == gpui_kit::DispatchPhase::Capture && event.button == MouseButton::Left {
                    down.update(cx, |page, _| page.quote_held = page.quote_at.is_some())
                        .ok();
                }
            });
            let up = page.clone();
            window.on_mouse_event(move |event: &gpui_kit::MouseUpEvent, phase, _, cx| {
                if phase == gpui_kit::DispatchPhase::Capture && event.button == MouseButton::Left {
                    up.update(cx, |page, cx| {
                        if std::mem::take(&mut page.quote_held) {
                            cx.notify();
                        }
                    })
                    .ok();
                }
            });
        },
    )
    .absolute()
    .size_0()
}

/// Where Quote stands: a place in the text of the conversation, not in the window, so that it goes
/// wherever the conversation takes that text (#2440).
#[derive(Clone, PartialEq)]
pub(super) struct QuoteAt {
    pub(super) row: WeakEntity<Row>,
    /// Which piece of the row's Markdown.
    pub(super) piece: usize,
    /// How far under the top of its item in the list the piece's text starts.
    pub(super) head: Pixels,
    /// From the corner of the piece's text, and how large that text was.
    pub(super) at: gpui_kit::Point<Pixels>,
    pub(super) text: gpui_kit::Size<Pixels>,
    /// It stands under the passage: there was no room over it when it was selected.
    pub(super) under: bool,
}

/// How far under the end of a selection Quote stands when it has no room over it: its line, which
/// the next click of a sequence is still for.
pub(super) const QUOTE_UNDER: Pixels = px(14.);

/// How tall Quote is: the kit's floating button, its frame and the gap under it.
pub(super) fn quote_height() -> Pixels {
    let look = gpui_design_system::look();
    look.sizes.button + (space::XS + look.border) * 2. + space::XS
}

/// The button that stands by a selection in the conversation: `quote-selection`, its button
/// `quote-selection-button`.
pub const QUOTE_ID: &str = "quote-selection";

/// Its words.
pub const QUOTE: &str = "Quote";

/// What the toast says when the message a quote was written in is no longer in its conversation.
pub const QUOTED_GONE: &str = "That message is no longer in the conversation";

/// What a click on a quote of a sent message does, as its label says it.
pub const SHOW_QUOTED: &str = "Show where it was written";
