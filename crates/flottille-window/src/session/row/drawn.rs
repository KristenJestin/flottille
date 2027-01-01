//! A row drawn, by its block: a message, a thought, steps, code, a change, a report.

use crate::a11y::Told as _;
use crate::design::{Scale as _, radius, step};
use crate::glyphs;
use crate::state::{AgentState, Pill, StateIcon};
use std::f32::consts::FRAC_PI_2;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_design_system::card::Block as CardBlock;
use gpui_design_system::color::mix;
use gpui_design_system::motion::PANEL;
use gpui_design_system::{
    Button, Card, Icon, Item, ListRow, TokenText, Type, changing, fade, growing, hoverable, icon,
    palette, path_line, presence, presence_of, space, tipped_when_cut, turning,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, InteractiveElement, IntoElement,
    ParentElement, Render, Role, SharedString, StatefulInteractiveElement, Styled,
    TestSupportExt as _, Transformation, WeakEntity, Window, div, px, radians,
};

use super::parts::{quoted_blocks, said};
use super::{
    QUIET, Row, SubAgent, allowed_said, copy_path, cut_said, diff_text, launched_title,
    sub_agents_said, thumbnails,
};
use crate::commands::spaced;
use crate::conversation::{
    Block, COMPACTED_KIND, COMPACTION_FAILED_KIND, Call, CallState, DiffLine, MEMORY_KIND,
    ROUTINE_KIND, STARTED_SESSION_KIND, TIME_LOGGING_KIND, WAKE_KIND, WOKEN_BY_KIND, is_hidden,
};
use crate::links_card::Open;
use crate::project_settings::Reveal as ProjectReveal;
use crate::runs;
use crate::session::conversation::is_delivery;
use crate::session::markdown::markdown_view;
use crate::session::memory::OPEN_ITS_MEMORY;
use crate::session::rail::workspace::memory_step;
use crate::session::status_line::ruled;
use crate::session::timer::timed;
use crate::session::waiting::pending_part;
use crate::session::words::{clock, seconds};
use crate::session::{BOTS_DIGEST, SessionPage};
use crate::shell::Selection;
use flottille_protocol::QuoteSource;
use flottille_protocol::usage_limits::MESSAGE_WAITS;

impl Render for Row {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        crate::timings::built::<Self>(cx);
        let drawn = self.drawn(window, cx);
        // Only a row that was shown from a quote keeps a light, which fades in and away.
        if !self.ever_lit {
            return drawn;
        }
        let id = ElementId::Name(format!("row-{}-lit", self.at).into());
        let lit = fade(id.clone(), self.lit, PANEL, window, cx);
        let p = palette(cx);
        div()
            .w_full()
            .relative()
            .child(drawn)
            .when(lit > 0.0, |d| {
                d.child(
                    div()
                        .id(id)
                        .absolute()
                        .inset_0()
                        .rounded(radius::CARD)
                        .bg(p.acc_ink().opacity(0.14 * lit))
                        .test_support(),
                )
            })
            .into_any_element()
    }
}

impl Row {
    /// How long a row shown from a quote stays lit before its light fades.
    pub const LIT: Duration = Duration::from_millis(1600);

    /// Draws attention to the row: it lights up, and the light fades away after [`Row::LIT`].
    pub fn light(&mut self, cx: &mut Context<Self>) {
        self.lit = true;
        self.ever_lit = true;
        self.unlight = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Row::LIT).await;
            this.update(cx, |row, cx| {
                row.lit = false;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Whether it is lit now.
    pub fn is_lit(&self) -> bool {
        self.lit
    }

    fn drawn(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        // A message being sent is named by its key until the daemon records it.
        let pending = self
            .sent
            .as_ref()
            .filter(|sent| sent.ink.target() == 0.0)
            .map(|sent| sent.key);
        let id = |part: &str| match pending {
            Some(key) => pending_part(key, part),
            None => ElementId::Name(format!("row-{}-{part}", self.at).into()),
        };
        // The row's own block, not a copy of it.
        let block = self.block.clone();
        match &*block {
            Block::Message {
                text,
                images,
                quotes,
                ..
            } => {
                let page = self.page.upgrade();
                let pictures: Vec<Option<Arc<gpui_kit::Image>>> = match &self.sent {
                    Some(sent) if !sent.images.is_empty() => {
                        sent.images.iter().cloned().map(Some).collect()
                    }
                    _ => images
                        .iter()
                        .map(|name| page.as_ref()?.read(cx).pictures.get(name).cloned())
                        .collect(),
                };
                let worded = !text.trim().is_empty();
                let now = cx.background_executor().now();
                let ink = self.sent.as_ref().map_or(1.0, |sent| {
                    if sent.ink.is_running(now) {
                        window.request_animation_frame();
                    }
                    sent.ink.value(now)
                });
                let quiet = QUIET + (1.0 - QUIET) * ink;
                // The pictures sit inside the bubble, above its text.
                let thumbs = (!pictures.is_empty()).then(|| {
                    thumbnails(
                        &id,
                        "images",
                        &pictures,
                        page.as_ref(),
                        (px(220.), px(132.), quiet),
                        &p,
                        cx,
                    )
                });
                let lines = self.sent_lines(window, cx);
                // A picture's chip opens it large, among the pictures read, as its thumbnail does.
                let chipped = self.pieces.clone().map(|pieces| {
                    let page_of_text = page.clone();
                    let pictures = pictures.clone();
                    let sources: Vec<Option<QuoteSource>> =
                        quotes.iter().map(|quote| quote.from.clone()).collect();
                    TokenText::new(
                        SharedString::from(match pending {
                            Some(key) => format!("pending-{key}-message-tokens"),
                            None => format!("row-{}-message-tokens", self.at),
                        }),
                        pieces,
                    )
                    .on_token_click(move |id, window, cx| {
                        // A quote's chip shows where it was written, as its block did.
                        if let Some(from) = crate::quotes::shown_of(id)
                            .and_then(|at| sources.get(at).cloned().flatten())
                        {
                            if let Some(page) = &page_of_text {
                                page.update(cx, |page, cx| page.show_quoted(&from, window, cx));
                            }
                            return;
                        }
                        // A pasted text opens read-only, from its file.
                        if let Some(file) = crate::tokens::sent_text_of(id) {
                            if let Some(page) = &page_of_text {
                                let file = file.to_owned();
                                page.update(cx, |page, cx| page.open_text(&file, cx));
                            }
                            return;
                        }
                        // An attached file opens with the system's default handler (#2132).
                        if let Some((file, name)) = crate::tokens::sent_file_of(id) {
                            if let Some(page) = &page_of_text {
                                let agent = page.read(cx).shown_there().1;
                                crate::shown_files::open_attached(&agent, file, name, cx);
                            }
                            return;
                        }
                        let Some(at) = id
                            .strip_prefix("picture-")
                            .and_then(|at| at.parse::<usize>().ok())
                            .filter(|at| pictures.get(*at).is_some_and(Option::is_some))
                        else {
                            return;
                        };
                        let loaded: Vec<Arc<gpui_kit::Image>> =
                            pictures.iter().flatten().cloned().collect();
                        let place = pictures[..at].iter().flatten().count();
                        if let Some(page) = &page_of_text {
                            let viewer = page.read(cx).viewer.clone();
                            viewer.update(cx, |viewer, cx| viewer.show(loaded, place, cx));
                        }
                    })
                    .into_any_element()
                });
                let message = div()
                    .id(id("message"))
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_end()
                    .child(
                        div()
                            .id(id("bubble"))
                            .text_reading()
                            .max_w(px(540.))
                            .flex()
                            .flex_col()
                            .gap(space::SM)
                            .bg(p.card2)
                            .rounded_tl(radius::BUBBLE)
                            .rounded_tr(radius::BUBBLE)
                            .rounded_bl(radius::BUBBLE)
                            .rounded_br(radius::TAIL)
                            .p(space::SM)
                            .noted(SharedString::from(text.clone()))
                            .when_some(self.label(), |d, from| {
                                d.child(
                                    div()
                                        .id(id("message-from"))
                                        .flex()
                                        .justify_end()
                                        .px(space::SM)
                                        .mono_small()
                                        .text_color(p.faint)
                                        // "started by <title>" is one line, cut: never wrapped.
                                        .child(
                                            div()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .child(SharedString::from(from)),
                                        )
                                        .test_support(),
                                )
                            })
                            .children(thumbs)
                            .children(quoted_blocks(
                                &id,
                                quotes,
                                &crate::quotes::Quotes::placed_in(text, quotes),
                                &self.page,
                                quiet,
                                &p,
                            ))
                            .when(worded, |d| {
                                d.child(
                                    div()
                                        .id(id("message-text"))
                                        .px(space::SM)
                                        .py(space::XS)
                                        .when(quiet < 1.0, |d| d.opacity(quiet))
                                        .child(match chipped {
                                            Some(chipped) => chipped,
                                            None => markdown_view(
                                                id("message-region"),
                                                &self.markdown,
                                                self.scope,
                                            )
                                            .into_any_element(),
                                        })
                                        .test_support(),
                                )
                            })
                            .test_support(),
                    )
                    .children(lines)
                    .test_support();
                let said_id = match pending {
                    Some(key) => format!("pending-{key}"),
                    None => format!("row-{}", self.at),
                };
                said(said_id, message, true, self.when, text.clone(), None, p).into_any_element()
            }
            // Another session's words, or what this one sent it: the agent's side, marked with
            // who it is from or to, never drawn as the user's.
            Block::Relayed {
                peer,
                agent,
                sent,
                text,
            } => {
                let page = self.page.upgrade();
                let named = SharedString::from(
                    page.as_ref()
                        .map(|page| page.read(cx).peer_named(peer, cx))
                        .unwrap_or_else(|| peer.clone()),
                );
                let session = page
                    .as_ref()
                    .and_then(|page| page.read(cx).peer_session(agent.as_deref(), cx));
                let said_by = SharedString::from(match sent {
                    true => format!("to {named}"),
                    false => format!("from {named}"),
                });
                // A title can be long: it is cut inside the bubble, whole in a tooltip.
                let title = tipped_when_cut(
                    div()
                        .id(id("relayed-name"))
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(named.clone()),
                    named.clone(),
                    window,
                    cx,
                );
                // The name opens the session when it is still there; said plainly when it is
                // gone. A click on it is not a click on the card it sits in.
                let name = match session {
                    Some(session) => {
                        let shell = page.as_ref().map(|page| page.read(cx).shell.clone());
                        hoverable(
                            div()
                                .id(id("relayed-peer"))
                                .min_w_0()
                                .cursor_pointer()
                                .aria_label(named.clone())
                                .child(title)
                                .presses(move |_, window, cx| {
                                    cx.stop_propagation();
                                    if let Some(shell) = &shell {
                                        let session = session.clone();
                                        shell
                                            .update(cx, |shell, cx| {
                                                shell.open(Selection::Session(session), window, cx)
                                            })
                                            .ok();
                                    }
                                }),
                            move |d, t| d.text_color(mix(p.faint, p.text, t)),
                        )
                        .into_any_element()
                    }
                    None => div().min_w_0().child(title).into_any_element(),
                };
                let from = div()
                    .id(id("relayed-from"))
                    .flex()
                    .items_center()
                    .min_w_0()
                    .gap(space::SM)
                    .mono_small()
                    .text_color(p.faint)
                    .noted(said_by)
                    .child(
                        icon(if *sent { Icon::Send } else { glyphs::AGENTS })
                            .size(px(12.))
                            .flex_none()
                            .text_color(p.faint),
                    )
                    .child(
                        div()
                            .flex()
                            .min_w_0()
                            .gap(space::SM)
                            .child(div().flex_none().child(if *sent { "to" } else { "from" }))
                            .child(name),
                    )
                    .test_support();
                let bubble = div()
                    .id(id("relayed-card"))
                    .text_reading()
                    // One width for the whole fold: the card is as wide as the conversation lets
                    // it be, folded, unfolding and open.
                    .when(!*sent, |d| d.w_full())
                    .max_w(px(540.))
                    .flex()
                    .flex_col()
                    .border_1()
                    .border_color(p.line2)
                    .rounded_tl(radius::BUBBLE)
                    .rounded_tr(radius::BUBBLE)
                    .rounded_br(radius::BUBBLE)
                    .rounded_bl(radius::TAIL)
                    .px(space::LG)
                    .py(space::MD)
                    .test_support();
                // Another session's message is folded to its first line and who sent it, until a
                // click opens it: a report can be long. What this one sent is its own words.
                let bubble = match sent {
                    true => bubble.child(from).child(spaced(
                        space::XS,
                        markdown_view(id("relayed-region"), &self.markdown, self.scope),
                    )),
                    false => {
                        let turn = turning(id("relayed-toggle"), self.open, window, cx);
                        // The first line as drawn, its marks gone, once the Markdown is
                        // parsed; as written until then.
                        let drawn = self.markdown.first().map(|piece| {
                            piece
                                .read(cx)
                                .state
                                .read(cx)
                                .rendered_text()
                                .as_str()
                                .to_owned()
                        });
                        let first_of = |text: &str| {
                            text.lines()
                                .map(str::trim)
                                .find(|line| !line.is_empty())
                                .map(str::to_owned)
                        };
                        let first = SharedString::from(
                            drawn
                                .as_deref()
                                .and_then(first_of)
                                .or_else(|| first_of(text))
                                .unwrap_or_default(),
                        );
                        bubble
                            .child(hoverable(
                                div()
                                    .id(id("relayed-toggle"))
                                    .aria_label(match self.open {
                                        true => "Fold the message",
                                        false => "Unfold the message",
                                    })
                                    .aria_expanded(self.open)
                                    .flex()
                                    .items_center()
                                    .gap(space::SM)
                                    .cursor_pointer()
                                    .child(from)
                                    .child(
                                        icon(Icon::Chevron)
                                            .size(px(12.))
                                            .flex_none()
                                            .text_color(p.faint)
                                            .with_transformation(Transformation::rotate(radians(
                                                -FRAC_PI_2 * turn,
                                            ))),
                                    )
                                    .presses(cx.listener(|this, _, _, cx| {
                                        this.open = !this.open;
                                        cx.notify();
                                    })),
                                move |d, t| d.text_color(mix(p.faint, p.mute, t)),
                            ))
                            .child(
                                presence(
                                    id("relayed-line"),
                                    !self.open,
                                    div()
                                        .id(id("relayed-first"))
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .text_interface()
                                        .text_color(p.mute)
                                        .noted(first.clone())
                                        .child(first)
                                        .test_support(),
                                )
                                .space(space::XS),
                            )
                            .child(
                                presence(
                                    id("relayed-body"),
                                    self.open,
                                    div()
                                        .id(id("relayed-text"))
                                        .child(markdown_view(
                                            id("relayed-region"),
                                            &self.markdown,
                                            self.scope,
                                        ))
                                        .test_support(),
                                )
                                .space(space::XS),
                            )
                    }
                };
                let relayed = div()
                    .id(id("relayed"))
                    .flex()
                    .flex_col()
                    .items_start()
                    .child(bubble)
                    .test_support();
                said(
                    format!("row-{}", self.at),
                    relayed,
                    false,
                    self.when,
                    text.clone(),
                    None,
                    p,
                )
                .into_any_element()
            }
            Block::Thought { text, since, until } => {
                let (label, timer) = self.thinking.clone().expect("a thought has its timer");
                let timed = until.is_none() || timed(*since, *until);
                // A thought the provider sent no text of says how long it took, and opens on
                // nothing.
                let said = !text.trim().is_empty();
                // The time of one that runs ticks in its own view: it is told once it ended.
                let said_head = match until {
                    Some(_) => self.thought_head(cx).unwrap_or_default(),
                    None => label.read(cx).text().to_owned(),
                };
                let head = div()
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .text_interface()
                    .text_color(p.faint)
                    .child(label)
                    .children(timed.then_some(timer));
                let turn = turning(id("thought-toggle"), self.open, window, cx);
                let head = match said {
                    true => hoverable(
                        head.id(id("thought-toggle"))
                            .aria_label(SharedString::from(said_head))
                            .aria_expanded(self.open)
                            .cursor_pointer()
                            .child(
                                icon(Icon::Chevron)
                                    .size(px(12.))
                                    .text_color(p.faint)
                                    .with_transformation(Transformation::rotate(radians(
                                        -FRAC_PI_2 * turn,
                                    ))),
                            )
                            .presses(cx.listener(|this, _, _, cx| {
                                this.open = !this.open;
                                cx.notify();
                            })),
                        move |d, t| d.text_color(mix(p.faint, p.mute, t)),
                    )
                    .into_any_element(),
                    false => head
                        .id(id("thought-head"))
                        .reads(said_head)
                        .into_any_element(),
                };
                div()
                    .id(id("thought"))
                    .flex()
                    .flex_col()
                    .child(head)
                    .child(presence(
                        id("thought-body"),
                        said && self.open,
                        div()
                            .id(id("thought-text"))
                            // Folded, it is copied for nobody.
                            .when(self.open, |d| d.reads(text.clone()))
                            .mt(space::SM)
                            .ml(step::TIGHT)
                            .pl(space::LG)
                            .border_l_1()
                            .border_color(p.line)
                            .text_interface()
                            .text_color(p.mute)
                            .child(markdown_view(
                                id("thought-region"),
                                &self.markdown,
                                self.scope,
                            ))
                            .test_support(),
                    ))
                    .test_support()
                    .into_any_element()
            }
            // A step like a thought's, with no text to open: a pulsing label and its timer, which
            // the mark of the compaction replaces in this row.
            Block::Compacting { .. } => {
                let (label, timer) = self.thinking.clone().expect("a compaction has its timer");
                let said = SharedString::from(label.read(cx).text().to_owned());
                let step = id("compaction");
                changing(id("compaction-swap"), "step", move |_| {
                    div()
                        .id(step)
                        .flex()
                        .items_center()
                        .gap(space::SM)
                        .text_interface()
                        .text_color(p.faint)
                        .reads(said)
                        .child(label)
                        .child(timer)
                        .test_support()
                        .into_any_element()
                })
                .into_any_element()
            }
            Block::Text { .. } => {
                let author = self.author().map(|me| {
                    let letter = me.chars().next().unwrap_or('?').to_uppercase().to_string();
                    (
                        SharedString::from(me.to_owned()),
                        SharedString::from(letter),
                    )
                });
                let reply = div()
                    .id(id("text"))
                    .max_w(px(680.))
                    .text_reading()
                    .when_some(author, |d, (me, letter)| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(space::SM)
                                .mb(step::TIGHT)
                                .mono_small()
                                .text_color(p.faint)
                                .child(
                                    div()
                                        .size(px(20.))
                                        .rounded(radius::SMALL)
                                        .bg(p.text)
                                        .text_color(p.bg)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .mono_small()
                                        .semibold()
                                        .child(letter),
                                )
                                .child(div().id(id("author")).child(me).test_support()),
                        )
                    })
                    .child(markdown_view(
                        id("text-region"),
                        &self.markdown[..self.markdown.len().min(1)],
                        self.scope,
                    ))
                    .test_support();
                // A long reply's other pieces are items of the list: the last one carries it.
                match self.markdown.len() > 1 {
                    true => reply.into_any_element(),
                    false => {
                        let work = self.its_work(window, cx);
                        self.said_text(reply, work, p).into_any_element()
                    }
                }
            }
            // The calls that show a link are the card of links': the steps say the others.
            Block::Steps { .. } if is_hidden(&block) => div().into_any_element(),
            Block::Steps { calls } => {
                let running = calls
                    .iter()
                    .filter(|c| !c.hidden() && c.state == CallState::Running)
                    .count();
                let counted = calls.iter().filter(|c| !c.hidden()).count();
                let done = counted - running;
                let meta = match running {
                    0 => format!("{done} of {counted}"),
                    _ => "running".to_owned(),
                };
                let rows = calls
                    .iter()
                    .zip(&self.calls)
                    .enumerate()
                    .filter(|(_, (call, _))| !call.hidden())
                    .map(|(at, (call, (_, mark)))| {
                        div()
                            .id(ElementId::Name(format!("step-{}-{at}", self.at).into()))
                            // Its name and what it was called with; its mark says its state.
                            .role(Role::ListItem)
                            .aria_label(SharedString::from(format!(
                                "{} {}",
                                call.name,
                                call.path.as_ref().unwrap_or(&call.args)
                            )))
                            .flex()
                            .gap(space::MD)
                            .px(space::XS)
                            .py(space::SM)
                            .child(mark.clone())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(space::SM)
                                            .mono_code()
                                            .child(SharedString::from(call.name.clone()))
                                            .children(call.allowed_by.as_ref().map(|by| {
                                                let said =
                                                    SharedString::from(format!("allowed by {by}"));
                                                div()
                                                    .id(ElementId::Name(
                                                        format!("step-{}-{at}-allowed", self.at)
                                                            .into(),
                                                    ))
                                                    .text_small()
                                                    .text_color(p.faint)
                                                    .reads(said.clone())
                                                    .child(said)
                                                    .test_support()
                                            }))
                                            .when(call.state == CallState::Interrupted, |d| {
                                                d.child(
                                                    div()
                                                        .mono_small()
                                                        .medium()
                                                        .text_color(p.faint)
                                                        .child("INTERRUPTED"),
                                                )
                                            }),
                                    )
                                    .child(match &call.path {
                                        Some(path) => div()
                                            .text_color(p.faint)
                                            .child(path_line(
                                                ElementId::Name(
                                                    format!("step-{}-{at}-path", self.at).into(),
                                                ),
                                                path,
                                                11.5,
                                                window,
                                                cx,
                                            ))
                                            .into_any_element(),
                                        None => {
                                            let line = tipped_when_cut(
                                                div()
                                                    .id(ElementId::Name(
                                                        format!("step-{}-{at}-args", self.at)
                                                            .into(),
                                                    ))
                                                    .mono_small()
                                                    .text_color(p.faint)
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .text_ellipsis()
                                                    .child(SharedString::from(call.args.clone())),
                                                SharedString::from(call.args.clone()),
                                                window,
                                                cx,
                                            )
                                            .into_any_element();
                                            // A step of the memory fades to its new words as it
                                            // answers: `Recalls` becomes `Recalled 6 entries`.
                                            match call.memory.is_some() {
                                                true => changing(
                                                    ElementId::Name(
                                                        format!(
                                                            "step-{}-{at}-args-change",
                                                            self.at
                                                        )
                                                        .into(),
                                                    ),
                                                    SharedString::from(call.args.clone()),
                                                    move |_| line,
                                                )
                                                .into_any_element(),
                                                false => line,
                                            }
                                        }
                                    })
                                    .child({
                                        let row = self.at;
                                        let open = self.memory_open.contains(&call.id);
                                        let this = cx.entity().downgrade();
                                        let toggled = call.id.clone();
                                        memory_step(
                                            &self.page,
                                            call,
                                            &|part| {
                                                ElementId::Name(
                                                    format!("step-{row}-{at}-{part}").into(),
                                                )
                                            },
                                            open,
                                            move |_, cx| {
                                                let toggled = toggled.clone();
                                                this.update(cx, |row, cx| {
                                                    if !row.memory_open.remove(&toggled) {
                                                        row.memory_open.insert(toggled);
                                                    }
                                                    cx.notify();
                                                })
                                                .ok();
                                            },
                                            p,
                                            cx,
                                        )
                                    })
                                    .child(presence_of(
                                        ElementId::Name(
                                            format!("step-{}-{at}-refusal-line", self.at).into(),
                                        ),
                                        call.reason
                                            .clone()
                                            .filter(|_| call.retried || call.unknown)
                                            .map(SharedString::from),
                                        {
                                            let id = ElementId::Name(
                                                format!("step-{}-{at}-refusal", self.at).into(),
                                            );
                                            let ink = p.faint;
                                            move |why| {
                                                div()
                                                    .id(id)
                                                    .mono_small()
                                                    .text_color(ink)
                                                    .reads(why.clone())
                                                    .child(why)
                                                    .test_support()
                                                    .into_any_element()
                                            }
                                        },
                                    ))
                                    .child(presence(
                                        ElementId::Name(
                                            format!("step-{}-{at}-cut-line", self.at).into(),
                                        ),
                                        call.cut.is_some(),
                                        cut_said(
                                            ElementId::Name(
                                                format!("step-{}-{at}-cut", self.at).into(),
                                            ),
                                            call.cut,
                                            p.faint,
                                        ),
                                    ))
                                    // The pictures its result carried to the agent unfold under
                                    // the call once the first is read.
                                    .child({
                                        let page = self.page.upgrade();
                                        let pictures: Vec<Option<Arc<gpui_kit::Image>>> = call
                                            .pictures
                                            .iter()
                                            .map(|name| {
                                                page.as_ref()?.read(cx).pictures.get(name).cloned()
                                            })
                                            .collect();
                                        let row = self.at;
                                        presence(
                                            ElementId::Name(
                                                format!("step-{row}-{at}-pictures-line").into(),
                                            ),
                                            pictures.iter().any(Option::is_some),
                                            div().pt(space::SM).child(thumbnails(
                                                &|part| {
                                                    ElementId::Name(
                                                        format!("step-{row}-{at}-{part}").into(),
                                                    )
                                                },
                                                "pictures",
                                                &pictures,
                                                page.as_ref(),
                                                (px(120.), px(72.), 1.0),
                                                &p,
                                                cx,
                                            )),
                                        )
                                    }),
                            )
                            .children(call.path.as_ref().map(|path| {
                                copy_path(
                                    ElementId::Name(format!("step-{}-{at}-copy", self.at).into()),
                                    path,
                                )
                            }))
                            .child(div().flex_none().mono_small().text_color(p.faint).child(
                                SharedString::from(call.duration_ms().map_or("…".into(), seconds)),
                            ))
                            .test_support()
                    })
                    .collect::<Vec<_>>();
                let toggle = || {
                    cx.listener(|this, _, _, cx| {
                        this.open = !this.open;
                        cx.notify();
                    })
                };
                let chevron = |turn: f32| {
                    icon(Icon::Chevron)
                        .size(px(12.))
                        .text_color(p.faint)
                        .with_transformation(Transformation::rotate(radians(-FRAC_PI_2 * turn)))
                };
                // Folded to one discreet line until a click opens it: a long run of calls
                // would push the conversation down. The line and the card fold into each other.
                let said: Vec<&Call> = calls.iter().filter(|call| !call.hidden()).collect();
                let last = said.last().expect("a block of steps holds a call");
                let count = said.len();
                let line = SharedString::from(format!(
                    "{count} {} · {}{}",
                    if count == 1 { "step" } else { "steps" },
                    last.name,
                    allowed_said(calls)
                ));
                let folded = hoverable(
                    div()
                        .id(id("steps-toggle"))
                        .flex()
                        .items_center()
                        .gap(space::SM)
                        .py(space::XS)
                        .cursor_pointer()
                        .mono_code()
                        .child(chevron(1.))
                        .aria_label(line.clone())
                        .aria_expanded(false)
                        .child(changing(id("steps-said"), line, |line| {
                            div().child(line).into_any_element()
                        }))
                        .presses(toggle()),
                    move |d, t| d.text_color(mix(p.faint, p.mute, t)),
                );
                let card = Card::new()
                    .title(hoverable(
                        div()
                            .id(id("steps-toggle"))
                            .aria_label("Agent steps")
                            .aria_expanded(true)
                            .flex()
                            .items_center()
                            .gap(space::SM)
                            .cursor_pointer()
                            .child("Agent steps")
                            .child(chevron(0.))
                            .presses(toggle()),
                        move |d, t| d.text_color(mix(p.mute, p.text, t)),
                    ))
                    .meta(meta)
                    .child(div().px(space::MD).py(space::SM).children(rows));
                div()
                    .id(id("steps"))
                    .child(presence(id("steps-folded"), !self.open, folded))
                    .child(presence(id("steps-open"), self.open, card))
                    .test_support()
                    .into_any_element()
            }
            Block::SubAgents => {
                let by = self.label().unwrap_or_default();
                for agent in &self.sub_agents {
                    if !self.icons.contains_key(&agent.id) {
                        let status = agent.status.clone();
                        let icon = cx.new(|cx| StateIcon::new(status.clone(), cx));
                        let pill =
                            cx.new(|cx| Pill::new(status, cx).quiet_running().quiet_needs_you());
                        self.icons.insert(agent.id.clone(), icon);
                        self.pills.insert(agent.id.clone(), pill);
                    }
                }
                // A child on another machine folds away when it is gone (its machine ended it, or
                // the launch is no longer listed), and unfolds as it comes.
                self.remote_rows.sync(
                    self.sub_agents
                        .iter()
                        .filter(|agent| agent.machine.is_some())
                        .map(|agent| (agent.id.clone(), agent.clone())),
                    cx.background_executor().now(),
                    cx.reduce_motion(),
                );
                let build = |agent: &SubAgent, window: &mut Window, cx: &mut gpui_kit::App| {
                    let target = agent.id.clone();
                    let page = self.page.clone();
                    let there = agent.machine.clone();
                    // A child on another machine carries that machine's icon, in its
                    // colour, beside its state.
                    let leading = div()
                        .flex()
                        .items_center()
                        .gap(space::SM)
                        .child(self.icons[&agent.id].clone())
                        .children(agent.machine.as_ref().map(|there| {
                            crate::machines::mark(
                                format!("sub-agent-{}-mark", agent.id),
                                &there.icon,
                                &there.colour,
                                12.,
                                window,
                                cx,
                            )
                        }));
                    ListRow::new(
                        ElementId::Name(format!("sub-agent-{}", agent.id).into()),
                        SharedString::from(agent.name.clone()),
                    )
                    .leading(leading)
                    .detail(SharedString::from(agent.runs_on.clone()))
                    .meta(SharedString::from(agent.doing.clone()))
                    .trailing(self.pills[&agent.id].clone())
                    .on_click(move |_, window, cx| {
                        let Some(page) = page.upgrade() else {
                            return;
                        };
                        match &there {
                            // Its page is that machine's: it is brought in front.
                            Some(there) => {
                                let shell = page.read(cx).shell.clone();
                                let (machine, agent) = (there.machine.clone(), there.agent.clone());
                                shell
                                    .update(cx, |shell, cx| {
                                        shell.open_elsewhere(machine, agent, window, cx)
                                    })
                                    .ok();
                            }
                            None => page.update(cx, |page, cx| page.select(&target, cx)),
                        }
                    })
                };
                let mut rows: Vec<AnyElement> = self
                    .sub_agents
                    .iter()
                    .filter(|agent| agent.machine.is_none())
                    .map(|agent| build(agent, window, cx).into_any_element())
                    .collect();
                for listed in self.remote_rows.rows() {
                    rows.push(
                        Item::new(
                            ElementId::Name(format!("sub-agent-{}-item", listed.key).into()),
                            listed.placement,
                            build(listed.value, window, cx),
                        )
                        .into_any_element(),
                    );
                }
                // Folded to one line that counts them until a click opens the list: twenty
                // sub-agents would fill several screens of the conversation.
                let turn = turning(id("sub-agents-toggle"), self.open, window, cx);
                let (counts, asks) = sub_agents_said(&self.sub_agents, cx);
                let line = match asks {
                    0 => counts.clone(),
                    1 => format!("{counts} · 1 needs you"),
                    n => format!("{counts} · {n} need you"),
                };
                let (open, needs_id) = (self.open, id("sub-agents-needs"));
                let shown = SharedString::from(match open {
                    true => {
                        let sessions = self.sub_agents.iter().filter(|a| a.session).count();
                        launched_title(sessions, self.sub_agents.len() - sessions).to_owned()
                    }
                    false => line.clone(),
                });
                let (wait, _) = AgentState::NeedsYou.colors(&p);
                let title =
                    hoverable(
                        div()
                            .id(id("sub-agents-toggle"))
                            .flex()
                            .items_center()
                            .gap(space::SM)
                            .cursor_pointer()
                            .aria_label(SharedString::from(line))
                            .aria_expanded(open)
                            .child(changing(id("sub-agents-said"), shown, move |shown| {
                                match open {
                                    true => div().child(shown),
                                    false => div().flex().gap(space::XS).child(counts).when(
                                        asks > 0,
                                        |d| {
                                            d.child(
                                                div()
                                                    .id(needs_id)
                                                    .text_color(wait)
                                                    .child(match asks {
                                                        1 => "· 1 needs you".to_owned(),
                                                        n => format!("· {n} need you"),
                                                    })
                                                    .test_support(),
                                            )
                                        },
                                    ),
                                }
                                .into_any_element()
                            }))
                            .child(
                                icon(Icon::Chevron)
                                    .size(px(12.))
                                    .text_color(p.faint)
                                    .with_transformation(Transformation::rotate(radians(
                                        -FRAC_PI_2 * turn,
                                    ))),
                            )
                            .presses(cx.listener(|this, _, _, cx| {
                                this.open = !this.open;
                                cx.notify();
                            })),
                        move |d, t| d.text_color(mix(p.mute, p.text, t)),
                    );
                div()
                    .id(id("sub-agents"))
                    .child(
                        Card::new()
                            .id(id("sub-agents-card"))
                            .title(title)
                            .meta(by)
                            .block(
                                CardBlock::new()
                                    .present(id("sub-agents-list"), open)
                                    .child(div().p(space::XS).children(rows)),
                            ),
                    )
                    .test_support()
                    .into_any_element()
            }
            // On a bot's page, as its prototype draws it: who it comes from, which opens that
            // session, over the report, read whole.
            Block::Report { .. } if self.bot.is_some() => {
                let opens = self
                    .bot
                    .as_ref()
                    .zip(self.opens.as_ref())
                    .and_then(|(bot, opens)| SessionPage::reported_from(bot, opens, cx));
                let shell = self.bot.as_ref().map(|bot| bot.shell.clone());
                let said = SharedString::from(self.label().unwrap_or_default());
                let head = div()
                    .id(id("report-open"))
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .child(
                        div()
                            .id(id("report-from"))
                            .min_w_0()
                            .noted(said.clone())
                            .child(said.clone())
                            .test_support(),
                    )
                    .child(
                        icon(Icon::Next)
                            .size(px(12.))
                            .flex_none()
                            .text_color(p.faint),
                    );
                let head = match opens {
                    Some(opens) => hoverable(
                        head.cursor_pointer()
                            .aria_label(said)
                            .presses(move |_, window, cx| {
                                if let Some(shell) = &shell {
                                    let opens = opens.clone();
                                    shell
                                        .update(cx, |shell, cx| {
                                            shell.open(Selection::Session(opens), window, cx)
                                        })
                                        .ok();
                                }
                            }),
                        move |d, t| d.text_color(mix(p.mute, p.text, t)),
                    )
                    .into_any_element(),
                    None => head.text_color(p.mute).into_any_element(),
                };
                div()
                    .id(id("report"))
                    .child(
                        Card::new().title(head).child(
                            div()
                                .id(id("report-text"))
                                .px(space::LG)
                                .pb(space::MD)
                                .child(markdown_view(
                                    id("report-region"),
                                    &self.markdown,
                                    self.scope,
                                ))
                                .test_support(),
                        ),
                    )
                    .test_support()
                    .into_any_element()
            }
            // Folded to its one line until a click opens it.
            Block::Report { .. } => {
                let turn = turning(id("report-toggle"), self.open, window, cx);
                div()
                    .id(id("report"))
                    .child(
                        Card::new()
                            .title(hoverable(
                                div()
                                    .id(id("report-toggle"))
                                    .aria_label(match self.open {
                                        true => "Fold the report",
                                        false => "Unfold the report",
                                    })
                                    .aria_expanded(self.open)
                                    .flex()
                                    .items_center()
                                    .gap(space::SM)
                                    .cursor_pointer()
                                    .child(SharedString::from(self.label().unwrap_or_default()))
                                    .child(
                                        icon(Icon::Chevron)
                                            .size(px(12.))
                                            .text_color(p.faint)
                                            .with_transformation(Transformation::rotate(radians(
                                                -FRAC_PI_2 * turn,
                                            ))),
                                    )
                                    .presses(cx.listener(|this, _, _, cx| {
                                        this.open = !this.open;
                                        cx.notify();
                                    })),
                                move |d, t| d.text_color(mix(p.mute, p.text, t)),
                            ))
                            // A branch that came back from another machine is named folded too:
                            // the ref to review and merge.
                            .child(div().children(self.branches_back().map(|branches| {
                                div()
                                    .id(id("report-branch"))
                                    .reads(SharedString::from(branches.clone()))
                                    .px(space::LG)
                                    .pb(space::SM)
                                    .text_detail()
                                    .text_color(p.mute)
                                    .child(SharedString::from(branches))
                                    .test_support()
                            })))
                            .child(presence(
                                id("report-body"),
                                self.open,
                                div()
                                    .id(id("report-text"))
                                    .px(space::LG)
                                    .pt(space::MD)
                                    .pb(space::MD)
                                    .child(markdown_view(
                                        id("report-region"),
                                        &self.markdown,
                                        self.scope,
                                    ))
                                    .test_support(),
                            )),
                    )
                    .test_support()
                    .into_any_element()
            }
            // The links the agent handed the user in a row: one card, a line each with its title,
            // where it leads and Open (a thumbnail for a picture), so that a toast missed is not
            // lost. Nothing opens until the click.
            Block::Links { links } => {
                let open: Open = Rc::new(crate::tunnels::open_shown);
                let machine = self.home.machine.as_ref();
                self.links.draw(self.at, links, machine, &open, cx)
            }
            // A time not logged for want of the project's vault entry: the line, and the way to
            // the project's Settings where the user chooses one.
            Block::Notice { kind, text } if kind == TIME_LOGGING_KIND => {
                let page = self.page.clone();
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(space::LG)
                    .child(
                        div()
                            .id(id("notice"))
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .gap(space::SM)
                            .mono_code()
                            .text_color(p.faint)
                            .reads(SharedString::from(text.clone()))
                            .child(div().flex_none().child(SharedString::from(kind.clone())))
                            .child(div().min_w_0().child(SharedString::from(text.clone())))
                            .test_support(),
                    )
                    .child(
                        div().flex_none().child(
                            Button::secondary(id("time-logging-setup"), "Set up Jira API access")
                                .on_click(move |_, window, cx| {
                                    let opened = page.read_with(cx, |page, _| {
                                        (page.shell.clone(), page.project().to_owned())
                                    });
                                    if let Ok((shell, project)) = &opened {
                                        shell
                                            .update(cx, |shell, cx| {
                                                shell.open_project_settings_at(
                                                    project,
                                                    ProjectReveal::Tracker,
                                                    window,
                                                    cx,
                                                )
                                            })
                                            .ok();
                                    }
                                }),
                        ),
                    )
                    .into_any_element()
            }
            // The agent's own end is shown whole: a failure's reason, what was not done and why.
            Block::Notice { kind, text } if !is_delivery(kind) => {
                let failed = kind == COMPACTION_FAILED_KIND;
                let line = div()
                    .id(id("notice"))
                    .flex()
                    .gap(space::SM)
                    .mono_code()
                    .text_color(if failed { p.fail } else { p.faint })
                    .reads(SharedString::from(text.clone()))
                    // `Created by Ada` says its kind in its own words.
                    .when(kind != crate::conversation::CREATED_KIND, |d| {
                        d.child(div().flex_none().child(SharedString::from(kind.clone())))
                    })
                    .child(
                        div()
                            .id(id("notice-text"))
                            .min_w_0()
                            // A session's title is one line, cut; a failure's reason is whole.
                            .when(kind == STARTED_SESSION_KIND, |d| {
                                d.overflow_hidden().whitespace_nowrap().text_ellipsis()
                            })
                            .child(SharedString::from(text.clone()))
                            .test_support(),
                    )
                    .test_support()
                    .into_any_element();
                // The error line takes the place of the step that ran, fading in.
                match failed {
                    true => changing(id("compaction-swap"), kind.clone(), move |_| line)
                        .into_any_element(),
                    false => line,
                }
            }
            // A bot's routine ran: its name in a quiet line, what it said under it.
            Block::Notice { kind, text } if kind == ROUTINE_KIND => {
                let (line, summary) = text.split_once("\n\n").unwrap_or((text, ""));
                let line = SharedString::from(line.to_owned());
                let summary = SharedString::from(summary.trim().to_owned());
                div()
                    .id(id("routine"))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id(id("notice"))
                            .flex()
                            .items_center()
                            .gap(space::SM)
                            .mono_code()
                            .text_color(p.faint)
                            .reads(line.clone())
                            .child(
                                icon(Icon::Clock)
                                    .size(px(12.))
                                    .flex_none()
                                    .text_color(p.faint),
                            )
                            .child(div().min_w_0().child(line))
                            .test_support(),
                    )
                    .when(!summary.is_empty(), |d| {
                        d.child(
                            div()
                                .id(id("routine-summary"))
                                .pt(space::SM)
                                .whitespace_normal()
                                .reads(summary.clone())
                                .child(summary)
                                .test_support(),
                        )
                    })
                    .test_support()
                    .into_any_element()
            }
            // A delivery is one line, its kind and its first words, its whole text folded under
            // it until a click opens it; what woke the agent is its own line, the forge's text
            // folded under it.
            Block::Notice { kind, text } => {
                // What says itself in its own words, led by the mark that turns.
                let talk = kind == crate::conversation::TALK_KIND;
                let woke = kind == WAKE_KIND || talk;
                let whole_first =
                    woke || kind == WOKEN_BY_KIND || kind == COMPACTED_KIND || kind == MEMORY_KIND;
                let (first, rest) = match (whole_first, text.split_once('\n')) {
                    (true, Some((first, rest))) => (first.trim().to_owned(), rest.trim()),
                    (true, None) => (text.trim().to_owned(), ""),
                    (false, _) => (
                        text.split_whitespace().collect::<Vec<_>>().join(" "),
                        text.trim(),
                    ),
                };
                let given = (kind == MEMORY_KIND).then(|| crate::memory_given::lines(rest));
                // A bot's digest is its context, not a count of lines for the user: it says so,
                // and leads to the memory itself.
                let bot = self
                    .bot
                    .as_ref()
                    .filter(|_| given.is_some())
                    .map(|bot| (bot.shell.clone(), bot.id.clone()));
                let first = match bot {
                    Some(_) => BOTS_DIGEST.to_owned(),
                    None => first,
                };
                let summary = SharedString::from(first);
                let detail = SharedString::from(match &given {
                    Some(given) => crate::memory_given::plain(given),
                    None => rest.to_owned(),
                });
                let foldable = !rest.is_empty();
                let turn = turning(id("notice-toggle"), self.open, window, cx);
                let head = div()
                    .id(id("notice-toggle"))
                    .map(|d| match foldable {
                        true => d
                            .role(Role::Button)
                            .aria_label(summary.clone())
                            .aria_expanded(self.open),
                        false => d.reads(summary.clone()),
                    })
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .mono_code()
                    .when(foldable, |d| d.cursor_pointer())
                    // What woke a bot leads with the mark that turns as it opens, its words its own.
                    .when(woke, |d| {
                        d.child(
                            icon(Icon::Chevron)
                                .size(px(12.))
                                .flex_none()
                                .text_color(p.faint)
                                .with_transformation(Transformation::rotate(radians(
                                    -FRAC_PI_2 * turn,
                                ))),
                        )
                    })
                    // The digest's line says its kind in its own words: `Memory: 6 lines`.
                    .when(kind != MEMORY_KIND && !woke, |d| {
                        d.child(div().flex_none().child(SharedString::from(kind.clone())))
                    })
                    .child(
                        div()
                            .id(id("notice-summary"))
                            .min_w_0()
                            .when(foldable, |d| {
                                d.overflow_hidden().whitespace_nowrap().text_ellipsis()
                            })
                            .noted(summary.clone())
                            // An exchange's count changes as its messages come.
                            .map(|d| match talk {
                                true => d.child(changing(id("notice-said"), summary, |said| {
                                    div().child(said).into_any_element()
                                })),
                                false => d.child(summary),
                            })
                            .test_support(),
                    )
                    .when(foldable, |d| {
                        d.when(!woke, |d| {
                            d.child(
                                icon(Icon::Chevron)
                                    .size(px(12.))
                                    .flex_none()
                                    .text_color(p.faint)
                                    .with_transformation(Transformation::rotate(radians(
                                        -FRAC_PI_2 * turn,
                                    ))),
                            )
                        })
                        .presses(cx.listener(|this, _, _, cx| {
                            this.open = !this.open;
                            cx.notify();
                        }))
                    });
                let notice = div()
                    .id(id("notice"))
                    .flex()
                    .flex_col()
                    .text_color(p.faint)
                    .child(hoverable(head, move |d, t| {
                        d.text_color(mix(p.faint, p.mute, t * f32::from(u8::from(foldable))))
                    }))
                    .child(presence(
                        id("notice-body"),
                        foldable && self.open,
                        div()
                            .flex()
                            .flex_col()
                            .items_start()
                            .child(
                                div()
                                    .id(id("notice-text"))
                                    .w_full()
                                    .pt(space::XS)
                                    .reads(detail.clone())
                                    .map(|d| match (given, talk) {
                                        (Some(given), _) => {
                                            d.child(crate::memory_given::drawn(given, p))
                                        }
                                        // And the whole of it grows while it is open.
                                        (None, true) => d.mono_code().whitespace_normal().child(
                                            growing(id("notice-whole"), div().child(detail)),
                                        ),
                                        (None, false) => {
                                            d.mono_code().whitespace_normal().child(detail)
                                        }
                                    })
                                    .test_support(),
                            )
                            .children(bot.map(|(shell, bot)| {
                                hoverable(
                                    div()
                                        .id(id("notice-memory"))
                                        .pt(space::SM)
                                        .flex()
                                        .items_center()
                                        .gap(space::XS)
                                        .text_interface()
                                        .cursor_pointer()
                                        .aria_label(OPEN_ITS_MEMORY)
                                        .child(OPEN_ITS_MEMORY)
                                        .child(
                                            icon(Icon::Next)
                                                .size(px(12.))
                                                .flex_none()
                                                .text_color(p.faint),
                                        )
                                        .presses(move |_, _, cx| {
                                            shell
                                                .update(cx, |shell, cx| {
                                                    shell.open_bot_memory(&bot, cx)
                                                })
                                                .ok();
                                        }),
                                    move |d, t| d.text_color(mix(p.mute, p.text, t)),
                                )
                            })),
                    ))
                    .test_support()
                    .into_any_element();
                // The mark takes the place of the step that ran, fading in.
                match kind == COMPACTED_KIND {
                    true => changing(id("compaction-swap"), kind.clone(), move |_| notice)
                        .into_any_element(),
                    false => notice,
                }
            }
            // Folded to its path and its count until a click opens it.
            Block::Diff { path, lines } => {
                let added = lines
                    .iter()
                    .filter(|l| matches!(l, DiffLine::Added(_)))
                    .count();
                let removed = lines.len() - added;
                let turn = turning(id("diff-toggle"), self.open, window, cx);
                div()
                    .id(id("diff"))
                    .child(
                        Card::new()
                            .id(id("diff-card"))
                            .title(hoverable(
                                div()
                                    .id(id("diff-toggle"))
                                    .aria_label(SharedString::from(format!("Changes of {path}")))
                                    .aria_expanded(self.open)
                                    .flex()
                                    .items_center()
                                    .gap(space::SM)
                                    .flex_1()
                                    .min_w_0()
                                    .cursor_pointer()
                                    .child(icon(Icon::File).flex_none().text_color(p.faint))
                                    .child(path_line(id("diff-path"), path, 12.5, window, cx))
                                    .child(copy_path(id("diff-copy"), path))
                                    .child(
                                        div()
                                            .id(id("diff-chevron"))
                                            .flex_none()
                                            .ml_auto()
                                            .child(
                                                icon(Icon::Chevron)
                                                    .size(px(12.))
                                                    .text_color(p.faint)
                                                    .with_transformation(Transformation::rotate(
                                                        radians(-FRAC_PI_2 * turn),
                                                    )),
                                            )
                                            .test_support(),
                                    )
                                    .presses(cx.listener(|this, _, _, cx| {
                                        this.open = !this.open;
                                        cx.notify();
                                    })),
                                move |d, t| d.text_color(mix(p.mute, p.text, t)),
                            ))
                            .meta(format!("+{added} −{removed}"))
                            .child(presence(
                                id("diff-body"),
                                self.open,
                                div()
                                    .id(id("diff-lines"))
                                    // Folded, it is copied for nobody.
                                    .when(self.open, |d| d.reads(diff_text(lines)))
                                    .py(space::SM)
                                    .mono_code()
                                    .children(lines.iter().enumerate().map(|(at, line)| {
                                        let (text, bg, ink) = match line {
                                            DiffLine::Removed(text) => {
                                                (format!("- {text}"), p.del, p.fail)
                                            }
                                            DiffLine::Added(text) => {
                                                (format!("+ {text}"), p.add, p.ok)
                                            }
                                        };
                                        let text = SharedString::from(text);
                                        tipped_when_cut(
                                            div()
                                                .id(id(&format!("diff-line-{at}")))
                                                .px(space::LG)
                                                .bg(bg)
                                                .text_color(ink)
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .child(text.clone()),
                                            text,
                                            window,
                                            cx,
                                        )
                                    }))
                                    .test_support(),
                            )),
                    )
                    .test_support()
                    .into_any_element()
            }
            Block::Approval { number } => self.render_card(*number, window, cx).into_any_element(),
            Block::Question {
                seq,
                questions,
                answers,
                ..
            } => self.render_question(*seq, questions.len(), answers.is_none(), cx),
            Block::GivenAnswers {
                seq,
                questions,
                answers,
                unread,
            } => crate::question_card::answered_card(
                &format!("ask-{seq}"),
                &self.title(cx),
                SharedString::from(self.when.map(clock).unwrap_or_default()),
                (questions, answers),
                *unread,
                window,
                cx,
            )
            .into_any_element(),
            Block::Asked { moved, .. } => self.render_asked(*moved, cx),
            Block::VaultAsk(ask) => self.render_vault_ask((**ask).clone(), cx),
            Block::ConnectionReview(review) => self.render_connection_review(review.clone(), cx),
            Block::Answered { .. } => div().into_any_element(),
            Block::Limit { refused, at, over } => {
                let said = crate::limit_bar::kept_said(*refused, *at, *over);
                ruled(id("limit"), id("limit-said"), said, cx)
            }
            Block::Changed { said } => {
                let said = SharedString::from(said.clone());
                ruled(id("changed"), id("changed-said"), said, cx)
            }
            // Under the message it is said of, at its side.
            Block::MessageWaits { over } => presence(
                id("message-waits-block"),
                !over,
                div()
                    .id(id("message-waits"))
                    .w_full()
                    .pb(space::SM)
                    .flex()
                    .justify_end()
                    .text_detail()
                    .text_color(p.faint)
                    .reads(MESSAGE_WAITS)
                    .child(MESSAGE_WAITS)
                    .test_support(),
            )
            .into_any_element(),
            // A bot's task's card, drawn from the task as its page last read it.
            Block::TaskCard { task, title } => {
                let (shell, machine, bot, work) = match &self.bot {
                    Some(bot) => (
                        bot.shell.clone(),
                        bot.machine.clone(),
                        Some(bot.name.clone()),
                        // The handoff's text is its work: in sight with Show its work alone.
                        bot.show_work,
                    ),
                    None => (WeakEntity::new_invalid(), None, None, false),
                };
                crate::bot_tasks::card(
                    self.task.as_ref(),
                    title,
                    &mut self.task_card,
                    shell,
                    machine,
                    bot,
                    work,
                    *task,
                    cx,
                )
            }
            // A task its bot dropped: one quiet line, its reason, its references and Put it back
            // under a click (#2642).
            Block::TaskDropped { title, reason, .. } => {
                let shell = match &self.bot {
                    Some(bot) => bot.shell.clone(),
                    None => WeakEntity::new_invalid(),
                };
                let known = self.task.as_ref();
                let (lead, short) = crate::bot_tasks::dropped_words(known, title);
                let said = SharedString::from(format!("{lead} {short}"));
                let offers = crate::bot_tasks::dropped_offers(known);
                let reason = match (reason.is_empty(), known.and_then(|t| t.reason.clone())) {
                    (true, Some(kept)) => kept,
                    _ => reason.clone(),
                };
                let put_back = flottille_protocol::words::task_put_back_message(
                    known.map_or(title.as_str(), |known| known.title.as_str()),
                );
                let turn = turning(id("dropped-toggle"), self.open, window, cx);
                let why =
                    crate::bot_tasks::dropped_why(id("dropped-why"), known, &reason, shell, p);
                let head = div()
                    .id(id("dropped-toggle"))
                    .role(Role::Button)
                    .aria_label(said.clone())
                    .aria_expanded(self.open)
                    .flex()
                    .items_start()
                    .gap(space::SM)
                    .py(space::XS)
                    .text_interface()
                    .cursor_pointer()
                    .child(
                        div().flex_none().pt(space::XS).child(
                            icon(Icon::Chevron)
                                .size(px(12.))
                                .text_color(p.faint)
                                .with_transformation(Transformation::rotate(radians(
                                    -FRAC_PI_2 * turn,
                                ))),
                        ),
                    )
                    .child(
                        div()
                            .id(id("dropped-said"))
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .gap_x(space::XS)
                            .child(div().flex_none().child(changing(
                                id("dropped-lead"),
                                lead,
                                |lead| div().child(lead).into_any_element(),
                            )))
                            // The title is the event's long one until the tasks are read.
                            .child(changing(id("dropped-title"), short, move |short| {
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .medium()
                                    .text_color(p.text)
                                    .child(short)
                                    .into_any_element()
                            }))
                            .test_support(),
                    )
                    .presses(cx.listener(|this, _, _, cx| {
                        this.open = !this.open;
                        cx.notify();
                    }));
                let button = Button::secondary(
                    id("dropped-put-back"),
                    flottille_protocol::words::TASK_PUT_BACK,
                )
                .disabled(self.putting || !offers)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.putting {
                        return;
                    }
                    let said = put_back.clone();
                    let sent = this
                        .page
                        .update(cx, |page, _| page.reply().cloned())
                        .ok()
                        .flatten()
                        .is_some_and(|reply| reply.update(cx, |reply, cx| reply.say(said, cx)));
                    if sent {
                        this.putting = true;
                        cx.notify();
                    }
                }));
                div()
                    .id(id("dropped"))
                    .flex()
                    .flex_col()
                    .text_color(p.mute)
                    .child(hoverable(head, move |d, t| {
                        d.text_color(mix(p.mute, p.text, t))
                    }))
                    .child(presence(
                        id("dropped-body"),
                        self.open,
                        div()
                            .flex()
                            .flex_col()
                            .items_start()
                            .pl(space::LG)
                            .pb(space::XS)
                            .child(why)
                            // It folds away and fades out, its gap with it, once the task is open.
                            .child(
                                presence(
                                    id("dropped-put-back-fold"),
                                    offers,
                                    div().flex().child(button),
                                )
                                .space(space::SM),
                            ),
                    ))
                    .test_support()
                    .into_any_element()
            }
            // A date its bot set: in full, what for, and what one does with it while it is to come. It
            // unfolds as it is set, and folds away once it came or was removed.
            Block::DateSet { .. } => {
                if self.date.is_some() {
                    self.date_was = self.date.clone();
                }
                let card = self
                    .date_was
                    .clone()
                    .map(|date| crate::coming::card(&id, &date, self.page.clone(), p));
                let card = div()
                    .pb(crate::session::conversation::row_gap())
                    .children(card);
                presence(id("date-shown"), self.date.is_some(), card).into_any_element()
            }
            Block::Greeting { greeting, offers } => {
                let page = self.page.clone();
                let said = move |opening, _: &mut Window, cx: &mut App| {
                    let reply = page.update(cx, |page, _| page.reply().cloned());
                    if let Some(reply) = reply.ok().flatten() {
                        reply.update(cx, |reply, cx| reply.say(opening, cx));
                    }
                };
                div()
                    .max_w(crate::design::TALK)
                    .child(crate::greeting::drawn(greeting, *offers, said))
                    .into_any_element()
            }
            // One line; a click opens the output in the panel the rail opens.
            Block::Command(result) => {
                let (page, run) = (self.page.clone(), result.run.clone());
                let open = move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
                    page.update(cx, |page, cx| page.open_command(&run, cx)).ok();
                };
                runs::card(result, self.at, open, cx)
            }
        }
    }
}
