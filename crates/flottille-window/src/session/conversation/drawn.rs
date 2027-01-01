//! The conversation drawn: a group's line, its head, the hour, a row that folds.

use crate::a11y::{Told as _, article};
use crate::design::list::BETWEEN;
use crate::design::{Scale as _, radius, step, steps};
use std::f32::consts::FRAC_PI_2;
use std::sync::Arc;
use std::time::Duration;

use gpui_design_system::color::mix;
use gpui_design_system::motion::{HOVER, Motion, PANEL};
use gpui_design_system::{
    Button, Icon, changing, enter, fold_frame, hoverable, icon, palette, presence, presence_of,
    space, tint, tipped, tipped_when_cut, turning,
};
use gpui_kit::base::text::TextViewStyle;
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, InteractiveElement, IntoElement, ListOffset,
    ParentElement, Pixels, SharedString, StatefulInteractiveElement, Styled, TestSupportExt as _,
    Transformation, Window, div, px, radians,
};

use super::{ConversationView, Load, Segment, TIME_LINE, UNMEASURED, group_line, row_gap};
use crate::conversation::{Block, USER, is_hidden, is_step, says_nothing};
use crate::session::row::parts::ItsWork;
use crate::session::waiting::pending_part;
use crate::session::words::said_at;
use crate::shell::now_ms;

impl ConversationView {
    /// A row of the conversation as the list draws it, entering when it first shows.
    fn row_element(&self, at: usize) -> AnyElement {
        if self.in_place.contains_key(&at) {
            return self.rows[at].clone().into_any_element();
        }
        // Named by its event, not its index: a page of earlier events shifts the indices, and
        // what is read must not enter again.
        let (seq, same) = self.key_of(at);
        enter(
            ElementId::Name(format!("enter-row-{}-{seq}-{same}", self.id).into()),
            0,
            self.rows[at].clone(),
        )
        .into_any_element()
    }

    /// A group's line: how many steps, their kinds, how many failed and how long it took, or
    /// the step running now; a click unfolds its rows.
    fn render_group_line(
        &mut self,
        segment: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(Segment::Group(group)) = self.segments.get(segment) else {
            return div().into_any_element();
        };
        // A request that waits for the user before any step ran (a launch held for them): the
        // line says what the session waits for, not `0 steps · 0.0s`.
        let deciding = group.summary.steps == 0
            && group
                .needs
                .iter()
                .any(|&at| matches!(self.model.blocks()[at], Block::Approval { .. }));
        let pieces = match deciding {
            true => vec!["Waits for your decision".to_owned()],
            false => group_line(&group.summary, group.cut),
        };
        let open = group.open;
        let failed = (group.summary.failed > 0).then(|| format!("{} failed", group.summary.failed));
        let retried =
            (group.summary.retried > 0).then(|| format!("{} retried", group.summary.retried));
        let line_id = self.line_id(segment);
        let p = palette(cx);
        let id = |part: &str| ElementId::Name(format!("{line_id}{part}").into());
        // The first of the two moves from the red to the faint ink when a retry turns the one
        // failure into a retried call.
        let first = tint(
            id("-ink"),
            if failed.is_some() { p.fail } else { p.mute },
            HOVER,
            window,
            cx,
        );
        let said = SharedString::from(pieces.join(" · "));
        let turn = turning(id("-chevron"), open, window, cx);
        // The kinds and the running step are what can be long: they are cut with an ellipsis,
        // whole in a tooltip. The count, the failures and the time keep their room.
        let running = group.summary.running.clone();
        let kinds = (!group.summary.kinds.is_empty()).then(|| group.summary.kinds.join(", "));
        let shown: Vec<AnyElement> = pieces
            .into_iter()
            .enumerate()
            .map(|(n, piece)| {
                let lead = if n == 0 { "" } else { " · " };
                let part = if running.as_ref() == Some(&piece) {
                    Some("running")
                } else if n == 1 && kinds.as_ref() == Some(&piece) {
                    Some("kinds")
                } else {
                    None
                };
                let counted = [(&failed, "-failed", p.fail), (&retried, "-retried", p.mute)]
                    .into_iter()
                    .find(|(said, ..)| said.as_ref() == Some(&piece))
                    .map(|(_, part, ink)| (part, ink));
                match (counted, part) {
                    (Some((part, ink)), _) => div()
                        .flex()
                        .flex_none()
                        .child(lead)
                        .child(
                            div()
                                .id(id(part))
                                .text_color(if part == "-failed" || failed.is_none() {
                                    first
                                } else {
                                    ink
                                })
                                .noted(SharedString::from(piece.clone()))
                                .child(piece.clone())
                                .test_support(),
                        )
                        .into_any_element(),
                    (None, Some(part)) => div()
                        .flex()
                        .min_w_0()
                        .child(div().flex_none().child(lead))
                        .child(tipped_when_cut(
                            div()
                                .id(id(&format!("-{part}")))
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(SharedString::from(piece.clone())),
                            SharedString::from(piece.clone()),
                            window,
                            cx,
                        ))
                        .into_any_element(),
                    (None, None) => div()
                        .flex_none()
                        .child(format!("{lead}{piece}"))
                        .into_any_element(),
                }
            })
            .collect();
        let line = hoverable(
            div()
                .id(id(""))
                .min_w_0()
                .h(steps::HEAD)
                .flex()
                .items_center()
                .gap(space::SM)
                .pl(space::SM)
                .pr(step::SNUG)
                .rounded(radius::CONTROL)
                .cursor_pointer()
                .text_detail()
                .aria_label(said.clone())
                .aria_expanded(open)
                .child(
                    icon(Icon::Chevron)
                        .size(px(12.))
                        .flex_none()
                        .text_color(p.faint)
                        .with_transformation(Transformation::rotate(radians(-FRAC_PI_2 * turn))),
                )
                .child(changing(id("-said"), said, move |_| {
                    div()
                        .flex()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .children(shown)
                        .into_any_element()
                }))
                .presses(cx.listener(move |this, _, _, cx| this.toggle(segment, cx))),
            move |d, t| d.bg(p.hover.opacity(t)).text_color(mix(p.mute, p.text, t)),
        );
        // As wide as its words.
        div().w_full().flex().child(line).into_any_element()
    }

    /// The first item while earlier events remain: "Show earlier", the fallback and the keys'
    /// way, or while a page comes, a quiet line saying so, and why a page did not come. Each
    /// unfolds and folds away.
    fn render_head(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let (asked, failed) = match &self.load {
            Load::Idle => (false, None),
            Load::Asked => (true, None),
            Load::Failed(why) => (false, Some(why.clone())),
        };
        // While the page fills by itself, the line comes only when that takes time, and stays
        // from one page to the next.
        let loading = self.filling.as_ref().map_or(asked, |filling| filling.long);
        let page = self.page.clone();
        let button = Button::quiet("show-earlier", "Show earlier").on_click(move |_, _, cx| {
            page.update(cx, |page, cx| page.show_earlier(cx)).ok();
        });
        let line = div()
            .id("earlier-loading-line")
            .flex()
            .items_center()
            .gap(space::SM)
            .py(space::XS)
            .text_color(p.faint)
            .reads("Loading earlier…")
            .children(self.spinner.clone())
            .child("Loading earlier…")
            .test_support();
        let reason = failed
            .filter(|_| self.earlier)
            .map(|why| SharedString::from(format!("Earlier events did not load: {why}")));
        div()
            .flex()
            .flex_col()
            .items_center()
            .child(presence(
                "show-earlier-fold",
                self.earlier && !asked && self.filling.is_none(),
                button,
            ))
            .child(presence_of("show-earlier-failed", reason, move |why| {
                div()
                    .id("show-earlier-reason")
                    .pt(space::XS)
                    .text_color(p.fail)
                    .reads(why.clone())
                    .child(why)
                    .test_support()
                    .into_any_element()
            }))
            .child(presence("earlier-loading", self.earlier && loading, line))
            .into_any_element()
    }

    /// Shows a bot's work or folds it away (`docs/bots.md`, "What the user sees"): every row of it
    /// unfolds or folds at once, the rest stays as it is.
    pub fn show_work(&mut self, shown: bool, cx: &mut Context<Self>) {
        let target = if shown { 1.0 } else { 0.0 };
        if self.work.target() == target {
            return;
        }
        let now = cx.background_executor().now();
        self.work.animate(target, PANEL, now, cx.reduce_motion());
        // What is left may not fill the height: it folds towards the bottom.
        let top = self.list.logical_scroll_top().item_ix;
        if !shown && self.earlier && (self.list.is_following_tail() || top > 0) {
            self.change_head(|this| this.room = Some(UNMEASURED));
        }
        self.offer_work(0, cx);
        self.refit(cx);
        self.measure_again(cx);
    }

    /// Whether its work is in sight, or unfolding.
    pub fn work_shown(&self) -> bool {
        self.work.target() == 1.0
    }

    /// The first row of the segment `segment`.
    fn first_row(&self, segment: usize) -> Option<usize> {
        match self.segments.get(segment)? {
            Segment::Row(at) => Some(*at),
            Segment::Group(group) => Some(group.rows.start),
        }
    }

    /// Whether the row `at` of a bot's conversation is a message: the user's, or one it told.
    fn is_message(&self, at: usize) -> bool {
        self.model.is_told(at)
            || matches!(self.model.blocks().get(at), Some(Block::Message { from, .. }) if from == USER)
    }

    /// The message drawn before the row `at`, the bot's or the user's.
    fn message_before(&self, at: usize) -> Option<usize> {
        (0..at)
            .rev()
            .find(|&before| self.is_message(before) && !self.held.contains(&before))
    }

    /// The message the bot's work at the row `at` led to: the one that follows it, when the bot
    /// told it. Work the user's message follows, or nothing yet, led to none.
    fn led_to(&self, at: usize) -> Option<usize> {
        (at..self.model.blocks().len())
            .find(|&after| self.is_message(after))
            .filter(|&after| self.model.is_told(after))
    }

    /// Whether the message `at` shows the work that led to it, while its bot's work is folded
    /// away: `None` when it offers none (no work since the message before but telling it, or
    /// all of it in sight already).
    pub fn work_told(&self, at: usize) -> Option<bool> {
        if self.work_shown() || !self.model.is_told(at) {
            return None;
        }
        let first = self.message_before(at).map_or(0, |before| before + 1);
        (first..at)
            .any(|row| self.model.is_work_to_see(row))
            .then(|| {
                self.stretches
                    .get(&self.model.seq_of(at))
                    .is_some_and(|motion| motion.target() == 1.0)
            })
    }

    /// See its work, or Hide its work, was pressed on the message `at`: what led to it unfolds
    /// above it, or folds away again.
    pub(in crate::session) fn toggle_work_told(&mut self, at: usize, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        let motion = self
            .stretches
            .entry(self.model.seq_of(at))
            .or_insert(Motion::settled(0.0));
        let open = motion.target() != 1.0;
        motion.animate(if open { 1.0 } else { 0.0 }, PANEL, now, reduce);
        // A list keeps what is at its top in place: work that starts above it would unfold out of
        // sight, so the list goes to where it starts.
        let first = self.message_before(at).map_or(0, |before| before + 1);
        let item_ix = self
            .segment_of
            .get(first)
            .map(|&segment| self.item_of(segment))
            .filter(|&item| open && self.list.bounds_for_item(item).is_none());
        self.offer_work(at, cx);
        self.refit(cx);
        self.measure_again(cx);
        if let Some(item_ix) = item_ix {
            self.list.scroll_to(ListOffset {
                item_ix,
                offset_in_item: px(0.),
            });
        }
    }

    /// Another day began: the times over a bot's messages say it (`Yesterday 18:40`), and their
    /// messages are not drawn again.
    pub(crate) fn tick(&mut self, now: u64, cx: &mut Context<Self>) {
        let day = crate::message_times::day(now);
        if self.model.is_bot() && self.day != day {
            cx.notify();
        }
        self.day = day;
    }

    /// The id of the time that stands over the message `at`, when one does.
    fn time_id(&self, at: usize) -> ElementId {
        let (seq, same) = self.key_of(at);
        ElementId::Name(format!("time-{}-{seq}-{same}", self.id).into())
    }

    /// The message a bot told that the list's item `ix` starts.
    fn told_from(&self, ix: usize) -> Option<usize> {
        let (segment, piece) = self.segment_at(ix)?;
        match self.segments.get(segment)? {
            Segment::Row(at) if piece == 0 && self.model.is_bot() && self.model.is_told(*at) => {
                Some(*at)
            }
            _ => None,
        }
    }

    /// The time over the message `at` a bot told, at its left: when it was, the whole date in its
    /// tooltip. It enters with its message.
    fn render_told_time(
        &self,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let when = self.model.at(at)?;
        let id = self.time_id(at);
        let part = |part: &str| ElementId::NamedChild(Arc::new(id.clone()), part.to_owned().into());
        let (text, entrance) = (part("text"), part("enter"));
        let said = SharedString::from(crate::message_times::said(when, now_ms()));
        let line = div()
            .id(id)
            .h(px(TIME_LINE))
            .mono_code()
            .text_color(palette(cx).faint)
            .reads(said.clone())
            .child(changing(text, said, |said| {
                div().child(said).into_any_element()
            }));
        // As wide as its words: its tooltip is centred under them.
        let frame = self.column.frame(window).flex().pb(space::XS);
        let line = tipped(line, said_at(when), TIME_LINE, window, cx);
        let line = self.column.set(frame.child(line));
        Some(enter(entrance, 0, line).into_any_element())
    }

    /// The time over the list's item `ix`, when it is a message of the user's in a bot's
    /// conversation: its id, what it says where one stands ([`crate::message_times`]), and whether
    /// it enters with its message (one that was being sent is in its place already).
    fn time_over(&self, ix: usize) -> Option<(ElementId, Option<String>, bool)> {
        if !self.model.is_bot() {
            return None;
        }
        let said = |before: Option<u64>, at: Option<u64>| {
            crate::message_times::between(before?, at?, now_ms())
        };
        if let Some((segment, piece)) = self.segment_at(ix) {
            let at = match self.segments.get(segment)? {
                Segment::Row(at)
                    if piece == 0 && self.is_message(*at) && !self.held.contains(at) =>
                {
                    *at
                }
                _ => return None,
            };
            let before = self
                .message_before(at)
                .and_then(|before| self.model.at(before));
            let enters = !self.in_place.contains_key(&at);
            return Some((self.time_id(at), said(before, self.model.at(at)), enters));
        }
        let n = ix.checked_sub(self.pending_item())?;
        let sent = self.pending.get(n)?;
        let before = match n {
            0 => self
                .message_before(self.model.blocks().len())
                .and_then(|before| self.model.at(before)),
            n => Some(self.pending[n - 1].when),
        };
        // It folds away with a message taken back.
        let before = before.filter(|_| sent.motion.target() == 1.0);
        let id = pending_part(sent.key, "time");
        Some((id, said(before, Some(sent.when)), true))
    }

    /// The list's item `ix`, the time that stands over it above it.
    fn render_timed_item(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let item = self.render_shown_item(ix, window, cx);
        if let Some(at) = self.told_from(ix) {
            return div()
                .w_full()
                .flex()
                .flex_col()
                .children(self.render_told_time(at, window, cx))
                .child(item)
                .into_any_element();
        }
        let Some((id, said, enters)) = self.time_over(ix) else {
            return item;
        };
        let p = palette(cx);
        let part = |part: &str| ElementId::NamedChild(Arc::new(id.clone()), part.to_owned().into());
        let (fold, entrance) = (part("fold"), part("enter"));
        let set = self.column;
        let frame = set.frame(window).flex().justify_center().pb(row_gap());
        let time = presence_of(fold, said.map(SharedString::from), move |said| {
            let line = set.set(
                frame.child(
                    div()
                        .id(id)
                        .mono_small()
                        .text_color(p.faint)
                        .reads(said.clone())
                        .child(said)
                        .test_support(),
                ),
            );
            match enters {
                true => enter(entrance, 0, line).into_any_element(),
                false => line.into_any_element(),
            }
        });
        div()
            .w_full()
            .flex()
            .flex_col()
            .child(time)
            .child(item)
            .into_any_element()
    }

    /// What the list's item `ix` is when it is a bot's work, `None` otherwise: a group's line
    /// (its own id), a row of a group that waits for nobody (`row-3`), or a piece of a row in
    /// sight that is no message to or from the user (`row-5-0`). Its fold is named by it.
    pub fn work_key(&self, ix: usize) -> Option<String> {
        if !self.model.is_bot() || (self.head() == 1 && ix == 0) {
            return None;
        }
        let (segment, piece) = self.segment_at(ix)?;
        match self.segments.get(segment)? {
            Segment::Group(_) if piece == 0 => Some(self.line_id(segment)),
            Segment::Group(group) => group
                .items
                .get(piece - 1)
                .filter(|shown| self.model.is_work(shown.at))
                .map(|shown| format!("row-{}", shown.at)),
            Segment::Row(at) => self.model.is_work(*at).then(|| format!("row-{at}-{piece}")),
        }
    }

    /// The list's item `ix`, the page's space above the first one, which stays when that one is a
    /// bot's work folded away.
    pub(super) fn render_item(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let item = self.render_folding_item(ix, window, cx);
        if ix > 0 {
            return item;
        }
        let narrow = window.viewport_size().width < px(crate::shell::NARROW);
        div()
            .w_full()
            .pt(if narrow { space::XL } else { space::XXL })
            .child(item)
            .into_any_element()
    }

    /// The list's item `ix`, a bot's work folded with "Show its work".
    fn render_folding_item(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(key) = self.work_key(ix) else {
            return self.render_timed_item(ix, window, cx);
        };
        let now = cx.background_executor().now();
        let shown = self.work.target() == 1.0;
        // The message it led to, which unfolds it alone while the rest of the bot's work stays
        // folded away (#2325).
        let told = self
            .segment_at(ix)
            .and_then(|(segment, _)| self.led_to(self.first_row(segment)?))
            .map(|at| self.model.seq_of(at));
        let mut stretch_motion = Motion::settled(0.0);
        if let Some(motion) = told.and_then(|seq| self.stretches.get_mut(&seq)) {
            if !motion.is_running(now) {
                motion.settle(now);
            }
            stretch_motion = *motion;
        }
        let running = self.work.is_running(now) || stretch_motion.is_running(now);
        let open = shown || stretch_motion.target() == 1.0;
        let value = self.work.value(now).max(stretch_motion.value(now));
        if running {
            window.request_animation_frame();
        }
        if !open && !running {
            return div().into_any_element();
        }
        let item = self.render_shown_item(ix, window, cx);
        // Measured while it is in sight, so that its fold starts from its height.
        let id = ElementId::Name(format!("work-{}-{key}", self.id).into());
        let height = self
            .work_heights
            .borrow_mut()
            .entry(key)
            .or_default()
            .clone();
        fold_frame(id, open, running, value, &height, item).into_any_element()
    }

    /// The list's item `ix`: "Show earlier", a row, a piece of a row's long reply, a group's
    /// line or one of its rows, in the conversation's column.
    fn render_shown_item(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (segment, piece) = self.segment_at(ix).unwrap_or((usize::MAX, 0));
        let last = ix + 1 == self.pending_item() + self.pending.len();
        let set = self.column;
        let base = set.frame(window);
        let column = move |below: Pixels| base.pb(below);
        // In a bot's conversation the line under a message, unseen until the pointer is on it, is
        // the space under it already, with room for a focus ring; the same whether it is the last,
        // so that nothing moves when more comes.
        let message = self.model.is_bot()
            && match self.segments.get(segment) {
                Some(Segment::Row(at)) => self.is_message(*at),
                Some(Segment::Group(_)) => false,
                None => ix >= self.pending_item(),
            };
        let gap = match (message, last) {
            (true, _) => space::XS,
            (false, true) => px(20.),
            (false, false) => row_gap(),
        };
        // A list's item is not stretched to its width: the column is placed in a full one.
        let centred = |column: Div| set.set(column).into_any_element();
        if self.head() == 1 && ix == 0 {
            let head = self.render_head(cx);
            self.room_drawn = self.room.unwrap_or_default();
            return div()
                .w_full()
                .children(self.room.map(|room| div().h(room)))
                .child(set.set(column(gap).child(head)))
                .into_any_element();
        }
        match self.segments.get(segment) {
            // The steps of links shown are their card's: a group of nothing else has no line.
            Some(Segment::Group(group))
                if piece == 0
                    && group
                        .rows
                        .clone()
                        .all(|at| is_hidden(&self.model.blocks()[at])) =>
            {
                div().into_any_element()
            }
            Some(Segment::Group(group)) if piece == 0 => {
                let open = group.open;
                let line = self.render_group_line(segment, window, cx);
                // Its steps are right under it: the gap closes as they unfold.
                let id = format!("{}-chevron", self.line_id(segment));
                let folded = turning(ElementId::Name(id.into()), open, window, cx);
                let gap = space::XS + (gap - space::XS) * folded;
                centred(column(gap).child(line))
            }
            Some(Segment::Group(group)) => {
                let Some(shown) = group.items.get(piece - 1) else {
                    return div().into_any_element();
                };
                let (at, motion, height) = (shown.at, shown.motion, shown.height.clone());
                // Two steps are two lines of one list; a step whose row comes after it has none.
                let steps = |at: usize| is_step(&self.model.blocks()[at]);
                let next = group.items.get(piece).map(|next| next.at);
                let gap = match next {
                    _ if says_nothing(&self.model.blocks()[at]) => px(0.),
                    Some(next) if steps(at) && steps(next) => BETWEEN,
                    _ => gap,
                };
                let now = cx.background_executor().now();
                let running = motion.is_running(now);
                let open = motion.target() == 1.0;
                if !open && !running {
                    return div().into_any_element();
                }
                if running {
                    window.request_animation_frame();
                }
                let t = motion.value(now);
                let id = ElementId::Name(format!("{}-row-{at}", self.line_id(segment)).into());
                let row = fold_frame(id, open, running, t, &height, self.rows[at].clone());
                let row = self.told(at, 0, row.into_any_element(), window, cx);
                // The gap under it folds with it.
                centred(column(gap * t).child(row))
            }
            Some(Segment::Row(at)) if self.held.contains(at) => div().into_any_element(),
            Some(Segment::Row(at)) => {
                let (at, more) = (*at, self.more[*at]);
                // What says that a message waits is right under it, and keeps the space there was:
                // nothing moves for it while it says nothing.
                let waits = |at: usize| {
                    let block = self.model.blocks().get(at);
                    matches!(block, Some(Block::MessageWaits { .. }))
                };
                // The card of a date takes its space with it as it comes and goes.
                let dated = matches!(self.model.blocks().get(at), Some(Block::DateSet { .. }));
                let gap = match (waits(at + 1), waits(at)) {
                    _ if dated => px(0.),
                    (true, _) => space::XS,
                    (_, true) if self.model.is_bot() => px(0.),
                    (_, true) => row_gap() - space::XS,
                    _ => gap,
                };
                if piece == 0 {
                    // Between the pieces of one reply, the gap of its paragraphs.
                    let below = match more {
                        0 => gap,
                        _ => TextViewStyle::default()
                            .paragraph_gap()
                            .to_pixels(window.rem_size()),
                    };
                    let row = self.told(at, 0, self.row_element(at), window, cx);
                    return centred(column(below).child(row));
                }
                let below = match piece < more {
                    true => TextViewStyle::default()
                        .paragraph_gap()
                        .to_pixels(window.rem_size()),
                    false => gap,
                };
                let work = self
                    .work_told(at)
                    .filter(|_| piece == more)
                    .map(|open| ItsWork::new(&self.page, at, open, window, cx));
                let row = self.rows[at].read(cx);
                let shown = row.more_pieces().get(piece - 1).cloned();
                // The last piece of a long reply carries its time and Copy.
                if piece == more {
                    let p = palette(cx);
                    let said = row.said_text(div().children(shown), work, p);
                    let said = self.told(at, piece, said.into_any_element(), window, cx);
                    return centred(column(below).child(said));
                }
                let shown = div().children(shown).into_any_element();
                centred(column(below).child(self.told(at, piece, shown, window, cx)))
            }
            None => {
                let Some(shown) = ix
                    .checked_sub(self.pending_item())
                    .and_then(|n| self.pending.get(n))
                else {
                    return div().into_any_element();
                };
                let now = cx.background_executor().now();
                let running = shown.motion.is_running(now);
                let open = shown.motion.target() == 1.0;
                if !open && !running {
                    return div().into_any_element();
                }
                if running {
                    window.request_animation_frame();
                }
                let t = shown.motion.value(now);
                let key = shown.key;
                let row = enter(
                    ElementId::Name(format!("enter-pending-{}-{key}", self.id).into()),
                    0,
                    shown.row.clone(),
                );
                let row = fold_frame(
                    pending_part(key, "item"),
                    open,
                    running,
                    t,
                    &shown.height,
                    row,
                )
                .into_any_element();
                let sent = shown.row.read(cx);
                let row = match sent.teller(cx) {
                    Some(author) => article(
                        pending_part(key, "article"),
                        (usize::MAX, key as usize),
                        author,
                        sent.words(),
                        &self.told,
                        window,
                        row,
                    ),
                    None => row,
                };
                // The gap under it folds with it.
                centred(column(gap * t).child(row))
            }
        }
    }

    /// The piece `piece` of the row `at` as an accessibility client is told it: an article named
    /// by its author when it is a message, the row as it is otherwise.
    fn told(
        &self,
        at: usize,
        piece: usize,
        content: AnyElement,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        // Named by its event, as its entrance is: what is in it keeps its state when earlier rows
        // come in.
        let (seq, same) = self.key_of(at);
        let row = self.rows[at].read(cx);
        match row.teller(cx) {
            Some(author) => article(
                ElementId::Name(format!("article-{seq}-{same}-{piece}").into()),
                (at, piece),
                author,
                row.words(),
                &self.told,
                window,
                content,
            ),
            None => content,
        }
    }
}

/// How often a motion the conversation drives itself moves: one frame.
pub(super) const FRAME: Duration = Duration::from_millis(16);
