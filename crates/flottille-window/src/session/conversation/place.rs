//! Where the conversation stands: its heights measured, its place kept as rows come, what of it is
//! read and quoted.

use crate::state::{AgentState, StateIcon, Status};
use std::rc::Rc;

use gpui_design_system::motion::{Motion, PANEL};
use gpui_design_system::{Icon, space};
use gpui_kit::{
    App, AppContext as _, AvailableSpace, Bounds, Context, Entity, FollowMode, IntoElement,
    ListOffset, Pixels, Styled, canvas, point, px,
};

use super::drawn::FRAME;
use super::{Anchor, ConversationView, Filling, Group, Load, MARGIN, Reading, Segment, Shown};
use crate::conversation::{Block, Summary, is_hidden};
use crate::loading::Opening;
use crate::session::column::Column;
use crate::session::quoting::{QUOTE, QUOTE_ID, QUOTE_UNDER, QuoteAt, quote_height};
use crate::to_end::ToEnd;

impl ConversationView {
    /// Every item is measured again as it is drawn.
    pub(in crate::session) fn measure_again(&mut self, cx: &mut Context<Self>) {
        let items = self.list.item_count();
        self.list.remeasure_items(0..items);
        cx.notify();
    }

    /// Puts its items in `column`, the page's.
    pub(in crate::session) fn set_column(&mut self, column: Column, cx: &mut Context<Self>) {
        if self.column != column {
            let raised = column == Column::Panel;
            if raised != (self.column == Column::Panel) {
                for row in &self.rows {
                    row.update(cx, |row, cx| row.set_raised(raised, cx));
                }
            }
            self.column = column;
            self.loading
                .update(cx, |loading, cx| loading.set_column(column, cx));
            self.measure_again(cx);
        }
    }

    /// Measures every item again once the fold that begins has ended: an item out of sight keeps
    /// the height it had in the middle of it.
    pub(super) fn refit(&mut self, cx: &mut Context<Self>) {
        self.refit = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PANEL + FRAME).await;
            this.update(cx, |this, cx| {
                this.refit = None;
                this.measure_again(cx);
            })
            .ok();
        }));
    }

    /// The list was just laid out: while what it shows does not fill its height and [`MARGIN`]
    /// more, the page before is asked, one at a time, and what is shown stays at the bottom.
    pub(super) fn measured(&mut self, cx: &mut Context<Self>) {
        let height = self.list.viewport_bounds().size.height;
        let items = self.list.item_count();
        // Its rows were made again since, and are not laid out yet.
        let drawn = self
            .list
            .bounds_for_item(self.list.logical_scroll_top().item_ix)
            .is_some();
        if self.refit.is_some() || height <= px(0.) || !drawn {
            return;
        }
        // All of it is in sight, or it is at least as high as what the list measured.
        let all = match (
            self.list.bounds_for_item(0),
            self.list.bounds_for_item(items - 1),
        ) {
            (Some(first), Some(last)) => last.bottom() - first.top(),
            _ => self.list.max_offset_for_scrollbar().y + height,
        };
        let shown = all - self.room_drawn;
        let gap = height - shown;
        let short = shown < height + MARGIN;
        let ask =
            short && self.earlier && self.load == Load::Idle && self.filled_from != self.oldest();
        let had = self.room;
        if had.is_some() || ask {
            let room = (gap > px(0.)).then_some(gap);
            let moved = match (had, room) {
                (Some(had), Some(room)) => (had - room).abs() > px(0.5),
                (had, room) => had.is_some() != room.is_some(),
            };
            if moved {
                self.change_head(|this| this.room = room);
                cx.notify();
            }
        }
        if ask {
            self.filled_from = self.oldest();
            if self.filling.is_none() {
                self.filling = Some(Filling::new(cx));
            }
            let (page, me) = (self.page.clone(), cx.entity_id());
            cx.defer(move |cx| {
                page.update(cx, |page, cx| {
                    if page.conversation.entity_id() == me {
                        page.show_earlier(cx);
                    }
                })
                .ok();
            });
        } else if self.load != Load::Asked && self.filling.take().is_some() {
            cx.notify();
        }
    }

    /// The list's first item of a segment.
    pub(super) fn item_of(&self, segment: usize) -> usize {
        self.head()
            + self.segments[..segment.min(self.segments.len())]
                .iter()
                .map(|s| self.items_of(s))
                .sum::<usize>()
    }

    /// The list's first item of a row: its own, or its group's line while it is folded in.
    pub(super) fn item(&self, at: usize) -> usize {
        let Some(&segment) = self.segment_of.get(at) else {
            return self.item_of(self.segments.len());
        };
        let first = self.item_of(segment);
        match &self.segments[segment] {
            Segment::Group(group) => group
                .items
                .iter()
                .position(|shown| shown.at == at)
                .map_or(first, |n| first + 1 + n),
            Segment::Row(_) => first,
        }
    }

    /// The segment of the list's item `ix`, and which of its items it is.
    pub(super) fn segment_at(&self, ix: usize) -> Option<(usize, usize)> {
        let mut ix = ix.checked_sub(self.head())?;
        for (at, segment) in self.segments.iter().enumerate() {
            let items = self.items_of(segment);
            if ix < items {
                return Some((at, ix));
            }
            ix -= items;
        }
        None
    }

    /// Gives the row `at` one item per piece of its reply, and measures again its last; a row
    /// of a group is measured again.
    pub(super) fn fit(&mut self, at: usize, cx: &gpui_kit::App) {
        let first = self.item(at);
        if !matches!(self.segments[self.segment_of[at]], Segment::Row(_)) {
            self.list.remeasure_items(first..first + 1);
            return;
        }
        let more = self.rows[at].read(cx).more_pieces().len();
        let had = self.more[at];
        if more != had {
            let kept = first + 1 + had.min(more);
            self.list
                .splice(kept..first + 1 + had, more.saturating_sub(had));
            self.more[at] = more;
        }
        self.list.remeasure_items(first + more..first + more + 1);
    }

    /// Places the row `at`, just added at the end: a row of its own, or the last group grows
    /// by it. Whether a new segment was made.
    pub(super) fn place(&mut self, at: usize) -> bool {
        let prose = self.model.in_sight(at);
        if !prose
            && let Some(Segment::Group(group)) = self.segments.last_mut()
            && group.rows.end == at
        {
            group.rows.end = at + 1;
            self.segment_of.push(self.segments.len() - 1);
            return false;
        }
        // Only rows made before the events read stand before it: its start may be on an
        // earlier page.
        let cut = !prose
            && self.earlier
            && self.segments.iter().all(
                |segment| matches!(segment, Segment::Row(row) if self.model.seq_of(*row) == 0),
            );
        self.segment_of.push(self.segments.len());
        self.segments.push(match prose {
            true => Segment::Row(at),
            false => Segment::Group(Group {
                rows: at..at + 1,
                summary: Summary::default(),
                needs: Vec::new(),
                cut,
                open: false,
                items: Vec::new(),
            }),
        });
        true
    }

    /// Says the line of a group again, from its rows alone. Whether it changed.
    pub(super) fn summarise(&mut self, segment: usize) -> bool {
        let Some(Segment::Group(group)) = self.segments.get_mut(segment) else {
            return false;
        };
        let rows = group.rows.clone();
        self.walked += rows.len();
        let said = Summary::of(
            &self.model.blocks()[rows.clone()],
            &self.model.times()[rows],
        );
        let changed = group.summary != said;
        group.summary = said;
        changed
    }

    /// Finds again the rows of a group that stay out of its fold. Whether they changed.
    pub(super) fn find_needs(&mut self, segment: usize, cx: &gpui_kit::App) -> bool {
        let Some(Segment::Group(group)) = self.segments.get(segment) else {
            return false;
        };
        let rows = group.rows.clone();
        self.walked += rows.len();
        let needs: Vec<usize> = rows.filter(|&at| self.needs_the_user(at, cx)).collect();
        let Some(Segment::Group(group)) = self.segments.get_mut(segment) else {
            return false;
        };
        let changed = group.needs != needs;
        group.needs = needs;
        changed
    }

    /// The rows of a group that are to be items of the list: all of them unfolded (but a
    /// request answered by a card below it, which shows nothing), else those that stay out of
    /// the fold.
    pub(super) fn wanted(&self, group: &Group) -> Vec<usize> {
        match group.open {
            true => group
                .rows
                .clone()
                .filter(|&at| {
                    let block = &self.model.blocks()[at];
                    !matches!(block, Block::Answered { .. }) && !is_hidden(block)
                })
                .collect(),
            false => group.needs.clone(),
        }
    }

    /// Makes the items of a group's rows what its fold wants: a row that comes unfolds, one
    /// that goes folds away first, both over [`PANEL`], and the list follows.
    pub(super) fn reconcile(&mut self, segment: usize, cx: &mut Context<Self>) {
        let Some(Segment::Group(group)) = self.segments.get(segment) else {
            return;
        };
        let wanted = self.wanted(group);
        let mut ix = self.item_of(segment) + 1;
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        let Some(Segment::Group(group)) = self.segments.get_mut(segment) else {
            return;
        };
        let mut old = std::mem::take(&mut group.items).into_iter().peekable();
        let mut wanted = wanted.into_iter().peekable();
        let mut leaving = false;
        enum Step {
            Keep,
            Come(usize),
            Leave,
        }
        loop {
            let step = match (old.peek().map(|shown| shown.at), wanted.peek().copied()) {
                (None, None) => break,
                (Some(o), Some(w)) if o == w => Step::Keep,
                (Some(o), Some(w)) if w < o => Step::Come(w),
                (None, Some(w)) => Step::Come(w),
                (Some(_), _) => Step::Leave,
            };
            match step {
                Step::Keep => {
                    let mut shown = old.next().expect("peeked");
                    wanted.next();
                    if shown.motion.target() != 1.0 {
                        shown.motion.animate(1.0, PANEL, now, reduce);
                    }
                    group.items.push(shown);
                    ix += 1;
                }
                Step::Come(at) => {
                    wanted.next();
                    let mut motion = Motion::settled(0.0);
                    motion.animate(1.0, PANEL, now, reduce);
                    self.list.splice(ix..ix, 1);
                    group.items.push(Shown {
                        at,
                        motion,
                        height: Rc::default(),
                    });
                    ix += 1;
                }
                Step::Leave => {
                    let mut shown = old.next().expect("peeked");
                    if shown.motion.target() != 0.0 {
                        shown.motion.animate(0.0, PANEL, now, reduce);
                    }
                    group.items.push(shown);
                    leaving = true;
                    ix += 1;
                }
            }
        }
        if leaving {
            self.sweep = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(PANEL + FRAME).await;
                this.update(cx, |this, cx| this.swept(cx)).ok();
            }));
        }
    }

    /// Takes out of the list the rows of groups whose fold away has ended.
    pub(super) fn swept(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let mut ix = self.head();
        let mut again = false;
        for segment in 0..self.segments.len() {
            let items = self.items_of(&self.segments[segment]);
            let Segment::Group(group) = &mut self.segments[segment] else {
                ix += items;
                continue;
            };
            ix += 1;
            let list = &self.list;
            group.items.retain(|shown| {
                let leaving = shown.motion.target() == 0.0;
                let gone = leaving && !shown.motion.is_running(now);
                again |= leaving && !gone;
                match gone {
                    true => list.splice(ix..ix + 1, 0),
                    false => ix += 1,
                }
                !gone
            });
        }
        let first = self.pending_item();
        let mut n = 0;
        let list = &self.list;
        self.pending.retain(|shown| {
            let leaving = shown.motion.target() == 0.0;
            let gone = leaving && !shown.motion.is_running(now);
            again |= leaving && !gone;
            match gone {
                true => list.splice(first + n..first + n + 1, 0),
                false => n += 1,
            }
            !gone
        });
        self.sweep = again.then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(FRAME).await;
                this.update(cx, |this, cx| this.swept(cx)).ok();
            })
        });
        cx.notify();
    }

    /// How far the conversation is scrolled from its top.
    pub fn scroll_offset(&self) -> Pixels {
        -self.list.scroll_px_offset_for_scrollbar().y
    }

    /// Scrolls the conversation by `by`, down when it is positive, as the wheel over it does.
    pub fn scroll_by(&mut self, by: Pixels, cx: &mut Context<Self>) {
        self.list.scroll_by(by);
        if by > px(0.) && self.scroll_offset() >= self.list.max_offset_for_scrollbar().y - px(1.) {
            self.list.set_follow_mode(FollowMode::Tail);
        }
        // It tells this view in its turn, which is held meanwhile.
        let to_end = self.to_end.clone();
        cx.defer(move |cx| to_end.update(cx, |to_end, cx| to_end.scrolled(cx)));
        cx.notify();
    }

    /// The button back to the end.
    pub fn to_end(&self) -> &Entity<ToEnd> {
        &self.to_end
    }

    /// Whether older events than those shown remain.
    pub fn has_earlier(&self) -> bool {
        self.earlier
    }

    /// The number of the oldest event shown: the page before it is the one to read.
    pub(crate) fn oldest(&self) -> Option<u64> {
        self.events.first().map(|event| event.seq)
    }

    /// What the user selected in the conversation, and the event of the row it is in: the first
    /// row holding a selection (a selection stays in the message it begins in).
    pub fn selected_passage(&self, cx: &App) -> Option<(u64, String)> {
        self.rows.iter().enumerate().find_map(|(at, row)| {
            let text = row.read(cx).selected_text(cx);
            (!text.trim().is_empty()).then(|| (self.model.seq_of(at), text))
        })
    }

    /// The list's item that holds the piece `piece` of row `at`; none while it is folded away.
    fn item_of_piece(&self, at: usize, piece: usize) -> Option<usize> {
        match &self.segments[*self.segment_of.get(at)?] {
            Segment::Group(group) => {
                let shown = group.items.iter().any(|shown| shown.at == at);
                shown.then(|| self.item(at))
            }
            Segment::Row(_) => Some(self.item(at) + piece.min(self.more[at])),
        }
    }

    /// The place of the text selected that is the nearest to `at`, a point of the window: where
    /// Quote stands by it.
    pub(in crate::session) fn quote_at(
        &self,
        at: gpui_kit::Point<Pixels>,
        cx: &App,
    ) -> Option<QuoteAt> {
        let row =
            (self.rows.iter()).position(|row| !row.read(cx).selected_text(cx).trim().is_empty())?;
        let pieces = self.rows[row].read(cx).markdown.iter().enumerate();
        let (_, piece, item, text) = pieces
            .filter_map(|(piece, markdown)| {
                let state = markdown.read(cx).state.read(cx);
                if state.selected_text().trim().is_empty() {
                    return None;
                }
                let item = self.list.bounds_for_item(self.item_of_piece(row, piece)?)?;
                let away = (item.top() - at.y).max(at.y - item.bottom()).max(px(0.));
                Some((away, piece, item, state.bounds()))
            })
            .min_by_key(|(away, ..)| *away)?;
        let y = at.y.clamp(item.top(), item.bottom());
        let head = text.top() - item.top();
        Some(QuoteAt {
            row: self.rows[row].downgrade(),
            piece,
            head,
            at: point(at.x - text.left(), y - item.top() - head),
            text: text.size,
            under: y - quote_height() < self.list.viewport_bounds().top(),
        })
    }

    /// The row Quote stands in now, and the list's item that holds its text.
    fn place_of(&self, quote: &QuoteAt) -> Option<(usize, usize)> {
        let row = (self.rows.iter()).position(|row| row.entity_id() == quote.row.entity_id())?;
        Some((row, self.item_of_piece(row, quote.piece)?))
    }

    /// Has the list go on drawing the text Quote stands by once it is scrolled out of sight: a
    /// text no longer drawn loses its selection. The list does it for the item that holds the
    /// focus, which a press on a text gives it.
    pub(in crate::session) fn keep_drawn(&self, quote: &QuoteAt, cx: &App) {
        let Some((row, item)) = self.place_of(quote) else {
            return;
        };
        let Some(piece) = self.rows[row].read(cx).markdown.get(quote.piece) else {
            return;
        };
        let focus = piece.read(cx).state.read(cx).focus_handle().clone();
        let top = self.list.logical_scroll_top();
        self.list.splice_focusable(item..item + 1, [Some(focus)]);
        // An item replaced at the top of the list is shown from its start.
        if top.item_ix == item && !self.list.is_following_tail() {
            self.list.scroll_to(top);
        }
    }

    /// The point of the window Quote stands over now, inside the list: none while its passage is
    /// out of the list's sight. Read once the list is laid out.
    fn quote_stands(&self, quote: &QuoteAt, cx: &App) -> Option<gpui_kit::Point<Pixels>> {
        let (row, item) = self.place_of(quote)?;
        let item = self.list.bounds_for_item(item)?;
        let piece = self.rows[row].read(cx).markdown.get(quote.piece)?;
        // Only its sides and its size: a row the list scrolls as it was painted keeps the height
        // it was painted at.
        let text = piece.read(cx).state.read(cx).bounds();
        let mut at = quote.at;
        // The text is wrapped anew in another width, and nothing says where its passage went:
        // it is about as far along.
        if (text.size.width - quote.text.width).abs() > px(0.5) {
            at.x *= text.size.width / quote.text.width.max(px(1.));
            at.y *= text.size.height / quote.text.height.max(px(1.));
        }
        let (x, y) = (text.left() + at.x, item.top() + quote.head + at.y);
        let view = self.list.viewport_bounds();
        if y > item.bottom() || y < view.top() || y > view.bottom() {
            return None;
        }
        let height = quote_height();
        let bottom = match quote.under {
            true => y + QUOTE_UNDER + height,
            false => y,
        };
        // Never over the header nor the composer.
        let bottom = bottom.min(view.bottom()).max(view.top() + height);
        Some(point(x, bottom))
    }

    /// Quote, by the passage it is offered for. It is placed once the list is laid out, so that it
    /// moves in the very frame its passage does.
    pub(super) fn quote(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let (view, page) = (cx.entity(), self.page.clone());
        canvas(
            move |_, window, cx| {
                let offered = page
                    .upgrade()
                    .and_then(|page| page.read(cx).quote_at.clone());
                let at = offered.and_then(|quote| view.read(cx).quote_stands(&quote, cx));
                let mut quote = gpui_design_system::FloatingAction::new(QUOTE_ID, QUOTE)
                    .leading(Icon::Quote)
                    .at(at)
                    .on_click(move |_, window, cx| {
                        page.update(cx, |page, cx| page.quote_offer(window, cx))
                            .ok();
                    })
                    .into_any_element();
                let room = window.viewport_size().map(AvailableSpace::Definite);
                quote.prepaint_as_root(point(px(0.), px(0.)), room, window, cx);
                quote
            },
            |_, mut quote, window, cx| quote.paint(window, cx),
        )
        .absolute()
        .size_0()
    }

    /// Where the list is drawn, in the window: what is inside it is in sight.
    pub fn viewport(&self) -> Bounds<Pixels> {
        self.list.viewport_bounds()
    }

    /// The number of the event that made row `at`.
    pub fn seq_of(&self, at: usize) -> u64 {
        self.model.seq_of(at)
    }

    /// The row the event `seq` made, among those read.
    pub fn row_of(&self, seq: u64) -> Option<usize> {
        (0..self.rows.len()).find(|&at| self.model.seq_of(at) == seq)
    }

    /// Brings row `at` to the top of the list and lights it (a quote's source shown): the list
    /// glides there when it knows how far it is, and jumps where it does not (a row above those
    /// it measured).
    pub fn show_row(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(&segment) = self.segment_of.get(at) else {
            return;
        };
        let item_ix = match &self.segments[segment] {
            Segment::Group(_) => self.item_of(segment),
            Segment::Row(_) => self.item(at),
        };
        self.list.pause_following_tail();
        let top = self.list.viewport_bounds().top() + space::MD;
        match self.list.bounds_for_item(item_ix) {
            Some(bounds) => {
                let distance = f32::from(bounds.top() - top);
                let mut motion = Motion::settled(0.0);
                let now = cx.background_executor().now();
                motion.animate(1.0, PANEL, now, cx.reduce_motion());
                let steps = cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(FRAME).await;
                        let more = this.update(cx, |this, cx| this.glide(cx)).unwrap_or(false);
                        if !more {
                            break;
                        }
                    }
                });
                self.glide = Some((motion, distance, 0.0, steps));
                self.glide(cx);
            }
            None => {
                self.glide = None;
                self.list.scroll_to(ListOffset {
                    item_ix,
                    offset_in_item: px(0.),
                });
            }
        }
        if let Some(row) = self.rows.get(at) {
            row.update(cx, |row, cx| row.light(cx));
        }
        cx.notify();
    }

    /// One step of the glide to a row: whether it goes on.
    fn glide(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((motion, distance, done, steps)) = self.glide.take() else {
            return false;
        };
        let now = cx.background_executor().now();
        let aim = distance * motion.value(now);
        self.list.scroll_by(px(aim - done));
        cx.notify();
        let more = motion.is_running(now);
        if more {
            self.glide = Some((motion, distance, aim, steps));
        }
        more
    }

    /// How many bytes of events the view holds beside its rows.
    pub fn held(&self) -> usize {
        self.events
            .iter()
            .map(|event| serde_json::to_string(event).map_or(0, |held| held.len()))
            .sum()
    }

    /// The events folded, for a page of earlier events to be folded in front of them.
    pub(in crate::session) fn take_events(&mut self) -> Vec<flottille_protocol::Event> {
        std::mem::take(&mut self.events)
    }

    /// The user scrolled the list: a page of earlier events is asked when what is left above
    /// is about a window's worth. Only a scroll of the user's gets here, never the list
    /// opening on its end nor the jump back to it.
    pub(crate) fn scrolled(&mut self, cx: &mut Context<Self>) {
        if !self.earlier || self.load != Load::Idle || !self.near_top() {
            return;
        }
        let page = self.page.clone();
        // The list is still borrowed while it tells: the page is asked once the scroll is done.
        cx.defer(move |cx| {
            page.update(cx, |page, cx| page.show_earlier(cx)).ok();
        });
    }

    /// Whether the items above the list's top are no more than those in sight. The list measures
    /// only what it draws, so heights above would count what was never seen as nothing.
    fn near_top(&self) -> bool {
        let top = self.list.logical_scroll_top();
        let area = self.list.viewport_bounds();
        let in_sight = (top.item_ix..)
            .take_while(|&ix| {
                self.list
                    .bounds_for_item(ix)
                    .is_some_and(|bounds| bounds.top() < area.bottom())
            })
            .count();
        top.item_ix <= in_sight.max(1)
    }

    /// A page of earlier events is asked: whether it is a page asked again after it failed, or
    /// `None` when there is none to ask or one is on its way already.
    pub(crate) fn asking(&mut self, cx: &mut Context<Self>) -> Option<bool> {
        if !self.earlier {
            return None;
        }
        let again = match self.load {
            Load::Asked => return None,
            Load::Failed(_) => true,
            Load::Idle => false,
        };
        self.load = Load::Asked;
        self.head_sweep = None;
        if self.spinner.is_none() {
            let status = cx.new(|_| Status::new(AgentState::Running));
            self.spinner = Some(cx.new(|cx| StateIcon::new(status, cx)));
        }
        cx.notify();
        Some(again)
    }

    /// Whether its first page has arrived.
    pub fn is_read(&self, cx: &gpui_kit::App) -> bool {
        *self.loading.read(cx).opening() == Opening::Read
    }

    /// Its first page could not be read, with why: it says so, unless a page arrived before.
    pub(crate) fn unread(&mut self, why: String, cx: &mut Context<Self>) {
        self.loading.update(cx, |loading, cx| {
            if *loading.opening() != Opening::Read {
                loading.set(Opening::Unread(why), cx);
            }
        });
    }

    /// Its first page is asked again.
    pub(crate) fn read_again(&mut self, cx: &mut Context<Self>) {
        self.loading
            .update(cx, |loading, cx| loading.set(Opening::Waiting, cx));
    }

    /// The page asked for did not come, with why.
    pub(crate) fn load_failed(&mut self, why: String, cx: &mut Context<Self>) {
        if self.load == Load::Idle || self.load == Load::Failed(why.clone()) {
            return;
        }
        self.load = Load::Failed(why);
        self.filling = None;
        self.filled_from = None;
        self.sweep_head(cx);
        cx.notify();
    }

    /// Lets the loading line fold away before the head and the spinner go.
    pub(super) fn sweep_head(&mut self, cx: &mut Context<Self>) {
        self.head_sweep = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PANEL + FRAME).await;
            this.update(cx, |this, cx| this.head_swept(cx)).ok();
        }));
    }

    fn head_swept(&mut self, cx: &mut Context<Self>) {
        if self.head_leaving {
            self.change_head(|this| this.head_leaving = false);
        }
        if self.load != Load::Asked {
            self.spinner = None;
        }
        cx.notify();
    }

    /// What is at the top of the list, to put it back there once the rows are made again.
    pub(super) fn anchor(&self) -> Option<Anchor> {
        let top = self.list.logical_scroll_top();
        let (segment, piece, offset) = match self.segment_at(top.item_ix) {
            Some((segment, piece)) => (segment, piece, top.offset_in_item),
            // On the head, the first block is what is read, at its top.
            None if top.item_ix < self.head() && !self.segments.is_empty() => (0, 0, px(0.)),
            None => return None,
        };
        let (at, kind) = match &self.segments[segment] {
            Segment::Row(at) => (*at, Reading::Piece(piece)),
            Segment::Group(group) if piece == 0 => (group.rows.start, Reading::Line),
            Segment::Group(group) => (group.items.get(piece - 1)?.at, Reading::Piece(0)),
        };
        Some(Anchor {
            seq: self.model.seq_of(at),
            card: matches!(self.model.blocks()[at], Block::SubAgents),
            kind,
            offset,
        })
    }

    /// Scrolls the list to what the user was reading, wherever it is now: older rows came in
    /// above it.
    pub(super) fn restore(&self, anchor: &Anchor) {
        let found = match anchor.card {
            true => {
                (0..self.rows.len()).find(|&at| matches!(self.model.blocks()[at], Block::SubAgents))
            }
            false => (0..self.rows.len())
                .rev()
                .find(|&at| self.model.seq_of(at) <= anchor.seq),
        };
        let Some(at) = found else {
            return;
        };
        let segment = self.segment_of[at];
        let item_ix = match (&self.segments[segment], anchor.kind) {
            (Segment::Group(_), Reading::Line) => self.item_of(segment),
            (Segment::Row(_), Reading::Piece(piece)) => self.item(at) + piece.min(self.more[at]),
            _ => self.item(at),
        };
        self.list.scroll_to(ListOffset {
            item_ix,
            offset_in_item: anchor.offset,
        });
    }
}
