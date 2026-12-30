//! The parts of a row's drawing: See its work, a request's card, a step's line, a picture.

use crate::a11y::Told as _;
use crate::design::{self, Scale as _, radius};

use gpui_design_system::color::mix;
use gpui_design_system::motion::HOVER;
use gpui_design_system::{
    Button, Card, Icon, Palette, Toast, changing, fade, hoverable, palette, presence, space,
    tipped_when_cut, toast,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, TestSupportExt as _,
    WeakEntity, Window, div, px,
};

use super::Row;
use crate::conversation::{Block, ConnectionReview, VaultAsk};
use crate::session::SessionPage;
use crate::session::markdown::{COPIED, markdown_view};
use crate::session::quoting::SHOW_QUOTED;
use crate::session::words::{clock, said_at};

/// How many bytes of `ahead` are an address the Markdown renderer links without a mark (GFM's
/// autolink literal): `http://`, `https://` or `www.` after a character that does not continue a
/// word, to the next space or `<`, less the punctuation that ends a sentence and a closing
/// bracket nothing opened.
pub(super) fn address(previous: Option<char>, ahead: &str) -> Option<usize> {
    let starts = |prefix: &str| {
        ahead
            .get(..prefix.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
    };
    let linked = match previous {
        Some(c) if c.is_alphabetic() => false,
        _ => starts("http://") || starts("https://"),
    } || (starts("www.")
        && previous.is_none_or(|c| c.is_whitespace() || "(*_[]~".contains(c)));
    if !linked {
        return None;
    }
    let mut end = ahead
        .find(|c: char| c.is_whitespace() || c == '<')
        .unwrap_or(ahead.len());
    while let Some(last) = ahead[..end].chars().next_back() {
        let opened = ahead[..end].matches('(').count();
        let closed = ahead[..end].matches(')').count();
        match last {
            '?' | '!' | '.' | ',' | ':' | ';' | '*' | '_' | '~' | '\'' | '"' => {}
            ')' if closed > opened => {}
            _ => break,
        }
        end -= last.len_utf8();
    }
    Some(end)
}

/// The quotes of a message the user sent that do not stand in its words (an older window's), each
/// a block quote with their answer under it, above the message's own words (#1933). A click on a
/// quote shows where it was written. One that stands in the words is a chip there (#2122).
pub(super) fn quoted_blocks(
    id: &dyn Fn(&str) -> ElementId,
    quotes: &[flottille_protocol::Quote],
    placed: &[bool],
    page: &WeakEntity<SessionPage>,
    quiet: f32,
    p: &Palette,
) -> Vec<AnyElement> {
    quotes
        .iter()
        .enumerate()
        .filter(|(at, _)| !placed.get(*at).copied().unwrap_or(false))
        .map(|(at, quote)| {
            let mut block =
                gpui_design_system::QuoteBlock::new(id(&format!("quote-{at}")), quote.text.clone());
            if let Some(from) = quote.from.clone() {
                let page = page.clone();
                block = block.label(SHOW_QUOTED).on_click(move |_, window, cx| {
                    page.update(cx, |page, cx| page.show_quoted(&from, window, cx))
                        .ok();
                });
            }
            let answer = (!quote.answer.is_empty()).then(|| {
                div()
                    .id(id(&format!("quote-{at}-answer")))
                    .px(space::SM)
                    .pt(space::XS)
                    .text_color(p.text)
                    .reads(quote.answer.clone())
                    .child(quote.answer.clone())
                    .test_support()
            });
            div()
                .id(id(&format!("quote-{at}-said")))
                .w_full()
                .flex()
                .flex_col()
                .when(quiet < 1.0, |d| d.opacity(quiet))
                .child(block)
                .children(answer)
                .test_support()
                .into_any_element()
        })
        .collect()
}

/// What a message a bot told offers of the work that led to it, folded above it.
pub const SEE_ITS_WORK: &str = "See its work";
pub const HIDE_ITS_WORK: &str = "Hide its work";

/// See its work, or Hide its work, on a message a bot told: a tab stop, whose focus shows the
/// message's line as the pointer does.
pub(in crate::session) struct ItsWork {
    page: WeakEntity<SessionPage>,
    at: usize,
    open: bool,
    focus: FocusHandle,
    /// How far its focus shows the line it is in.
    lit: f32,
}

impl ItsWork {
    pub(in crate::session) fn new(
        page: &WeakEntity<SessionPage>,
        at: usize,
        open: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let id = |part: &str| ElementId::Name(format!("row-{at}-work-{part}").into());
        let focus = window
            .use_keyed_state(id("focus"), cx, |_, cx| cx.focus_handle().tab_stop(true))
            .read(cx)
            .clone();
        let lit = fade(id("lit"), focus.is_focused(window), HOVER, window, cx);
        Self {
            page: page.clone(),
            at,
            open,
            focus,
            lit,
        }
    }

    fn button(self) -> impl IntoElement {
        let Self {
            page,
            at,
            open,
            focus,
            ..
        } = self;
        let id = |part: &str| ElementId::Name(format!("row-{at}-work{part}").into());
        let (button, label) = (id(""), if open { HIDE_ITS_WORK } else { SEE_ITS_WORK });
        div()
            // A press does not take the focus: the Tab key does.
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .child(changing(id("-said"), label, move |label| {
                Button::quiet(button, label)
                    .expanded(open)
                    .track_focus(&focus)
                    .on_click(move |_, _, cx| {
                        let Some(page) = page.upgrade() else {
                            return;
                        };
                        let conversation = page.read(cx).conversation.clone();
                        conversation.update(cx, |view, cx| view.toggle_work_told(at, cx));
                    })
                    .into_any_element()
            }))
    }
}

/// A message with what a hover shows under it: when it was said (`when`, none for a message whose
/// time stands over it), and Copy, which puts its text on the clipboard and says it in a toast. Both fade in with the hover, in a line of their own
/// that is always there, so that nothing moves around them. `end`: on the right, under the user's
/// bubble. `work`: See its work beside them, which the Tab key reaches too.
pub(super) fn said(
    id: String,
    content: impl IntoElement,
    end: bool,
    when: Option<u64>,
    text: String,
    work: Option<ItsWork>,
    p: Palette,
) -> impl IntoElement {
    let part = move |part: &str| ElementId::Name(format!("{id}-{part}").into());
    let (meta, time, copy) = (part("meta"), part("time"), part("copy"));
    hoverable(
        div()
            .id(part("said"))
            .flex()
            .flex_col()
            .when(end, |d| d.items_end())
            .child(content),
        move |d, t| {
            let t = work.as_ref().map_or(t, |work| work.lit.max(t));
            let line = div()
                .id(meta)
                .flex_none()
                .h(design::BUTTON)
                .mt(space::XS)
                .flex()
                .items_center()
                .gap(space::SM)
                .opacity(t)
                // Hidden, it holds nothing to click.
                .when(t > 0.0, |d| {
                    d.children(when.map(|ms| {
                        let said = SharedString::from(said_at(ms));
                        div()
                            .id(time)
                            .mono_small()
                            .text_color(p.faint)
                            .reads(said.clone())
                            .child(said)
                            .test_support()
                    }))
                    .child(
                        Button::icon(copy, Icon::Copy, "Copy").on_click(move |_, _, cx| {
                            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                                text.clone(),
                            ));
                            toast(Toast::success(COPIED), cx);
                        }),
                    )
                })
                // Always there, unseen: the Tab key reaches it, which shows the line.
                .children(work.map(ItsWork::button))
                .test_support();
            d.child(line)
        },
    )
}

impl Row {
    /// See its work, when it is a message a bot told that offers it.
    pub(super) fn its_work(&self, window: &mut Window, cx: &mut App) -> Option<ItsWork> {
        let open = self.work.filter(|_| self.root)?;
        Some(ItsWork::new(&self.page, self.at, open, window, cx))
    }

    /// The reply with its time and Copy under it, its whole text copied, and what a bot's
    /// message offers of the work that led to it.
    pub(in crate::session) fn said_text(
        &self,
        content: impl IntoElement,
        work: Option<ItsWork>,
        p: Palette,
    ) -> impl IntoElement {
        let text = match &*self.block {
            Block::Text { text } => text.clone(),
            _ => String::new(),
        };
        said(
            format!("row-{}", self.at),
            content,
            false,
            self.when.filter(|_| !self.timed),
            text,
            work,
            p,
        )
    }

    /// A request in the conversation is one neutral line where it happened, "Request #1 · Read
    /// .env", which lights its card in the rail; once answered, the record of the outcome. The
    /// card, with Allow and Deny, is in the rail: the page says that the user is needed there,
    /// once.
    pub(super) fn render_card(
        &mut self,
        number: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = palette(cx);
        let Some(card) = self.card.clone() else {
            return div()
                .id(ElementId::Name(format!("approval-line-{number}").into()))
                .into_any_element();
        };
        let record = card.record();
        let said = match &card.asked {
            Some(asked) => format!("Request #{number} · {asked}"),
            None => format!("Request #{number}"),
        };
        let page = self.page.clone();
        let tones = crate::waiting::held_tones(p);
        let ink = tones.ink;
        let line = div()
            .id(ElementId::Name(format!("approval-line-{number}").into()))
            .h(px(34.))
            .flex()
            .items_center()
            .gap(space::SM)
            .px(space::MD)
            .rounded(radius::CONTROL)
            .border_1()
            .cursor_pointer()
            .text_interface()
            .aria_label(SharedString::from(said.clone()))
            .child(div().flex_none().size(px(8.)).rounded_full().bg(ink))
            .child(tipped_when_cut(
                div()
                    .id(ElementId::Name(
                        format!("approval-line-{number}-said").into(),
                    ))
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(SharedString::from(said.clone())),
                SharedString::from(said),
                window,
                cx,
            ))
            .child(
                div()
                    .flex_none()
                    .mono_small()
                    .text_color(p.faint)
                    .child("in the rail →"),
            )
            .presses(move |_, _, cx| {
                page.update(cx, |page, cx| page.reveal_waiting(number, cx))
                    .ok();
            });
        let edge = tones.line_edge;
        let waiting = hoverable(line, move |d, t| {
            d.bg(p.hover.opacity(t))
                .border_color(mix(p.line, edge, t))
                .text_color(mix(p.mute, p.text, t))
        });
        let outcome = div()
            .id(ElementId::Name(format!("approval-record-{number}").into()))
            .reads(SharedString::from(record.clone().unwrap_or_default()))
            .mono_code()
            .text_color(crate::waiting::record_ink(card.decision.as_deref(), p))
            .child(SharedString::from(record.clone().unwrap_or_default()))
            .test_support();
        // The waiting line folds away and the record unfolds in its place.
        div()
            .id(ElementId::Name(format!("approval-{number}-row").into()))
            .child(presence(
                ElementId::Name(format!("approval-waiting-{number}").into()),
                record.is_none(),
                waiting,
            ))
            .child(presence(
                ElementId::Name(format!("approval-decided-{number}").into()),
                record.is_some(),
                outcome,
            ))
            .into_any_element()
    }
}

impl Row {
    /// A question the led session asked its pilot: a card that says who it was asked of and that
    /// the user may answer too, the pilot's to answer; it folds away once the question went to
    /// the user.
    pub(super) fn render_asked(&self, moved: bool, cx: &App) -> AnyElement {
        let asked = match &*self.block {
            Block::Asked { text, .. } => text.clone(),
            _ => String::new(),
        };
        let p = palette(cx);
        let id = |part: &str| ElementId::Name(format!("row-{}-{part}", self.at).into());
        let title = gpui_design_system::quoted_title(&self.title(cx));
        let said = match self.pilot(cx) {
            Some(pilot) => format!(
                "{title} asks its parent {}",
                gpui_design_system::quoted_title(&pilot)
            ),
            None => format!("{title} asks its parent"),
        };
        let card = Card::new()
            .title(crate::question_card::heading(
                &format!("row-{}", self.at),
                "asked-title",
                said,
            ))
            .meta(self.when.map(clock).unwrap_or_default())
            .child(
                div()
                    .id(id("asked-text"))
                    .reads(asked)
                    .px(space::LG)
                    .py(space::MD)
                    .flex()
                    .flex_col()
                    .gap(space::SM)
                    .child(markdown_view(
                        id("asked-region"),
                        &self.markdown,
                        self.scope,
                    ))
                    .child(
                        div()
                            .id(id("asked-note"))
                            .text_detail()
                            .text_color(p.faint)
                            .reads(crate::question_card::ASKED_NOTE)
                            .child(crate::question_card::ASKED_NOTE)
                            .test_support(),
                    )
                    .test_support(),
            );
        presence(id("asked"), !moved, card).into_any_element()
    }

    /// The agent's request for a vault entry, as the conversation records it: one quiet line, the
    /// card with its buttons being in the rail's "Waiting for you".
    pub(super) fn render_vault_ask(&mut self, ask: VaultAsk, cx: &mut Context<Self>) -> AnyElement {
        crate::vault_ask::line(self.at, &ask, palette(cx))
    }

    /// The connection the agent's accepted request left waiting for the user's review: the card
    /// says so, with the way into the review; it folds away once the review is done.
    pub(super) fn render_connection_review(
        &mut self,
        review: ConnectionReview,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(shell) = self.page.upgrade().map(|page| page.read(cx).shell.clone()) else {
            return div().into_any_element();
        };
        let when = SharedString::from(self.when.map(clock).unwrap_or_default());
        let title = gpui_design_system::quoted_title(&self.title(cx));
        crate::connection_review::card(self.at, &title, when, &review, shell, cx)
    }

    /// An ask of the agent to the user: while it waits, one line where it was asked, its card
    /// being docked above the composer (`ask_dock.rs`), a link that brings the focus there. Once
    /// answered it folds away: the answers show as a message of the user.
    pub(super) fn render_question(
        &mut self,
        seq: u64,
        questions: usize,
        open: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let id = |part: &str| ElementId::Name(format!("row-{}-{part}", self.at).into());
        let asked = match questions {
            1 => "Asked you a question".to_owned(),
            n => format!("Asked you {n} questions"),
        };
        let said = SharedString::from(format!("{asked} · answer below"));
        let page = self.page.clone();
        let line = div()
            .id(id("question-line"))
            .h(px(34.))
            .flex()
            .items_center()
            .gap(space::SM)
            .px(space::MD)
            .rounded(radius::CONTROL)
            .border_1()
            .cursor_pointer()
            .text_interface()
            .aria_label(said)
            .child(div().flex_none().size(px(8.)).rounded_full().bg(p.wait))
            .child(div().flex_none().child(SharedString::from(asked)))
            .child(
                div()
                    .flex_none()
                    .text_color(p.faint)
                    .child("· answer below"),
            )
            .presses(move |_, window, cx| {
                page.update(cx, |page, cx| page.summon_ask(seq, window, cx))
                    .ok();
            });
        let line = hoverable(line, move |d, t| {
            d.bg(p.hover.opacity(t))
                .border_color(mix(p.line, p.wait_line, t))
                .text_color(mix(p.mute, p.text, t))
        });
        div()
            .id(id("question"))
            .child(presence(id("question-open"), self.asking && open, line))
            .test_support()
            .into_any_element()
    }

    /// Who leads the session, by the name it goes by, while somebody does.
    fn pilot(&self, cx: &App) -> Option<String> {
        self.page
            .upgrade()
            .and_then(|page| page.read(cx).opened.led_by.clone())
    }

    /// The session's title, which names who asks on a question's card.
    pub(super) fn title(&self, cx: &App) -> String {
        self.page
            .upgrade()
            .map(|page| page.read(cx).opened.title.clone())
            .unwrap_or_else(|| self.me.clone())
    }
}
