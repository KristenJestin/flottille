//! The conversation: a list of rows that follows its end, grouped by turn, read by parts.

mod drawn;
mod place;

use crate::a11y::{LastTold, Told as _};
use crate::state::StateIcon;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use gpui_design_system::TextStep;
use gpui_design_system::motion::{Motion, PANEL};
use gpui_design_system::{fade, palette, presence, space};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, FollowMode, InteractiveElement, IntoElement, ListAlignment,
    ListState, ParentElement, Pixels, Render, SharedString, Styled, Task, TestSupportExt as _,
    WeakEntity, Window, canvas, div, list, px,
};

use super::SessionPage;
use super::column::Column;
use super::reply::bot_empty;
use super::row::{OfBot, Row};
use super::waiting::Pending;
use super::words::seconds;
use crate::conversation::{
    Block, COMPACTION_FAILED_KIND, Change, Conversation, Ending, STARTED_SESSION_KIND, Summary,
    USER,
};
use crate::inline_pictures::Pictures;
use crate::loading::{CONVERSATION_AFTER, ConversationLoading, Opening};
use crate::runs;
use crate::sentences::say;
use crate::shell::now_ms;
use crate::to_end::ToEnd;
use drawn::FRAME;

/// What a link read of the shown agent's conversation, to make its rows again.
pub(super) struct Read {
    pub(super) events: Vec<flottille_protocol::Event>,
    /// Older events were left out.
    pub(super) earlier: bool,
    /// The requests that reached the user, each `(when it was asked, its number)`.
    pub(super) placed: Vec<(u64, u64)>,
    /// The shown agent has children, launched before the events read.
    pub(super) launched_before: bool,
    /// Its end is shown.
    pub(super) follow: bool,
}

/// The conversation: one row view per block, in a list that lays out and draws only the items in
/// view, and follows its end unless the user scrolled up to read. What the agent said, the
/// messages it was sent and the children it launched are items of their own; everything between
/// two of them is one group, folded to a line by default: the line is one item, and each of its
/// rows is one more while it is unfolded, so that a long group draws only the rows in view.
pub struct ConversationView {
    page: WeakEntity<SessionPage>,
    pub(super) id: String,
    pub(super) model: Conversation,
    /// The events folded into the model, oldest first, as [`Conversation::kept`] keeps them: a
    /// page of earlier events is folded with them, none read again.
    pub(super) events: Vec<flottille_protocol::Event>,
    pub(super) rows: Vec<Entity<Row>>,
    /// The rows that show what the tree or the requests say (the sub-agents list, the requests),
    /// brought up to date when those change.
    pub(super) specials: Vec<usize>,
    /// Older events than those read remain.
    earlier: bool,
    /// Whether a page of them is asked for, and why one failed.
    load: Load,
    /// The pages before are being read by the page itself, as what it shows does not fill its
    /// height: from its opening, until it does.
    filling: Option<Filling>,
    /// The oldest event shown when the page last asked for the page before by itself: never
    /// twice from the same.
    filled_from: Option<u64>,
    /// The empty room over what is shown while that does not fill the height, in the list's first
    /// item: the last message is at the bottom, and stays there while earlier ones come above it.
    room: Option<Pixels>,
    /// The room as the list last measured it with its first item, which it does not while that is
    /// far out of sight.
    room_drawn: Pixels,
    /// Its work folds or unfolds: the heights are measured again once it has.
    refit: Option<Task<()>>,
    /// The list's first item still stands while the line it held folds away, once nothing
    /// earlier remains.
    head_leaving: bool,
    /// Takes the head out of the list, and the spinner with it, once the line has folded.
    head_sweep: Option<Task<()>>,
    /// The spinner of the loading line: made when a page is asked for, as it turns by itself.
    spinner: Option<Entity<StateIcon>>,
    /// How many times a row was looked at or changed, for the cost of an update.
    pub(super) touched: usize,
    /// How many rows of a group were walked to say its line or what stays out of its fold: only
    /// when the group changes, never to draw it.
    walked: usize,
    /// The list's items: "Show earlier" first when older events remain, then the segments, a
    /// long reply as one item per Markdown piece: the list draws only the pieces in view.
    list: ListState,
    /// The items of each row past its first: the pieces of its reply past the first.
    more: Vec<usize>,
    /// The rows in sight and the groups, in order: one per stretch of the list.
    segments: Vec<Segment>,
    /// The segment of each row.
    segment_of: Vec<usize>,
    /// The button back to the end, over the list.
    to_end: Entity<ToEnd>,
    /// The key of the last message sent from here that brought the end in sight.
    last_sent: Option<u64>,
    /// Takes the rows that folded away out of the list once their fold has ended.
    sweep: Option<Task<()>>,
    /// The messages the user sent and the daemon has not recorded yet, after the rows: one item
    /// of the list each.
    pending: Vec<SentRow>,
    /// The rows that were a message being sent: they are drawn in its place, never entering.
    in_place: HashMap<usize, u64>,
    /// The user's messages recorded while one sent from here waits for the daemon's answer: not
    /// drawn until it says which is that one, which then becomes it in place.
    held: HashSet<usize>,
    /// The row of the reply still being written, whose end is drawn as what it is about to be.
    writing: Option<usize>,
    /// What it shows until its first page has arrived, over the list.
    loading: Entity<ConversationLoading>,
    /// The column its items are in, the page's.
    column: Column,
    /// The pictures written in its replies, read from the machine of the session.
    pictures: Pictures,
    /// The paths of files written in its replies that the daemon said: drawn as links.
    paths: crate::inline_paths::Paths,
    /// The scroll to a row shown from a quote, while it moves the list: how far it is, the
    /// distance it covers, what it scrolled so far, and the task that moves it each frame.
    glide: Option<(Motion, f32, f32, Task<()>)>,
    /// A bot's work in sight (1) or folded away (0), as its "Show its work" says: its rows fold
    /// and unfold together over [`PANEL`].
    pub(super) work: Motion,
    /// The height of each item of its work as it was last drawn, by what the item is
    /// ([`work_key`](Self::work_key)), for its fold: a position in the list moves as rows come.
    work_heights: RefCell<HashMap<String, Rc<Cell<Pixels>>>>,
    /// The message this frame told an accessibility client last: see [`article`].
    told: LastTold,
    /// The work that led to a message a bot told, unfolded from that message while the rest is
    /// folded away, by the message's event: its own fold, apart from Show its work's (#2325).
    stretches: HashMap<u64, Motion>,
    /// The day the times over a bot's messages were last said on ([`crate::message_times::day`]).
    day: i64,
    renders: usize,
}

/// Where the page of earlier events stands.
#[derive(Clone, Debug, PartialEq)]
enum Load {
    Idle,
    Asked,
    /// It did not come, with why.
    Failed(String),
}

/// The page fills its height by itself with earlier events: whether that takes long enough to
/// say so.
struct Filling {
    long: bool,
    _delay: Task<()>,
}

impl Filling {
    fn new(cx: &mut Context<ConversationView>) -> Self {
        let delay = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CONVERSATION_AFTER).await;
            this.update(cx, |this, cx| {
                if let Some(filling) = &mut this.filling {
                    filling.long = true;
                    cx.notify();
                }
            })
            .ok();
        });
        Self {
            long: false,
            _delay: delay,
        }
    }
}

/// How much more than its height the page reads by itself: what the first scroll goes through.
/// Less than the list measures out of sight.
const MARGIN: Pixels = px(200.);

/// The room over a conversation just read, before its height is known: higher than a window, as
/// the list follows its end whatever is above.
const UNMEASURED: Pixels = px(5000.);

/// What the user was reading when a page of earlier events arrived: the block at the top of the
/// list, found again by the number of its event, and how far in it the top was.
struct Anchor {
    seq: u64,
    /// The sub-agents' card, which stands first until the event that launched them is read.
    card: bool,
    kind: Reading,
    /// How far into its item the top of the list was.
    offset: Pixels,
}

/// Which item of a block was at the top.
#[derive(Clone, Copy)]
enum Reading {
    /// A group's line.
    Line,
    /// A row, or one of the pieces of a long reply.
    Piece(usize),
}

/// A message being sent, as an item of the list: it enters as any message, and folds away when
/// it is taken back.
struct SentRow {
    key: u64,
    /// When it was sent, for the time that stands over it.
    when: u64,
    row: Entity<Row>,
    motion: Motion,
    height: Rc<Cell<Pixels>>,
}

/// A stretch of the conversation: a row in sight, or a group of the agent's work.
enum Segment {
    Row(usize),
    Group(Group),
}

/// A group of the agent's work. What its line says and which of its rows stay out of the fold
/// are kept with it, so that a frame never walks the rows it holds.
struct Group {
    rows: Range<usize>,
    summary: Summary,
    /// The rows that stay in sight while it is folded: a call held for the user, a command still
    /// running, a question asked to the user.
    needs: Vec<usize>,
    /// Older events of it are on an earlier page: its line counts only the part read.
    cut: bool,
    open: bool,
    /// Its rows that are items of the list now, in order: unfolding, shown, or folding away
    /// until the sweep takes them out.
    items: Vec<Shown>,
}

/// A row of a group that is an item of the list, with its fold.
struct Shown {
    at: usize,
    motion: Motion,
    height: Rc<Cell<Pixels>>,
}

/// What a group's fold is kept by, the same whatever page of the history was read first: the
/// event that made its first block or, while older events of it are on an earlier page, the one
/// that made the block after it (`Cut` when none came yet).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Key {
    First(u64),
    Before(u64),
    Cut,
}

/// The space between two items of the conversation, kept between the rows of a group.
pub(super) fn row_gap() -> Pixels {
    px(18.)
}

/// How high the time over a message a bot told is.
const TIME_LINE: f32 = crate::design::line_of(TextStep::Code);

/// The groups the user unfolded, by agent: kept while the window is open, never stored.
#[derive(Default)]
struct Unfolded(HashMap<String, HashSet<Key>>);

impl gpui_kit::Global for Unfolded {}

impl ConversationView {
    pub(super) fn new(
        page: WeakEntity<SessionPage>,
        id: &str,
        me: String,
        parent: Option<String>,
        project: String,
        cx: &mut Context<Self>,
    ) -> Self {
        let list = Self::list();
        let to_end = cx.new(|_| ToEnd::new(list.clone()));
        let loading = cx.new(|cx| ConversationLoading::new(id, page.clone(), cx));
        let mut model = Conversation::new(me, parent);
        model.set_project(project);
        let this = Self {
            page,
            id: id.to_owned(),
            model,
            events: Vec::new(),
            rows: Vec::new(),
            specials: Vec::new(),
            earlier: false,
            load: Load::Idle,
            filling: None,
            filled_from: None,
            room: None,
            room_drawn: px(0.),
            refit: None,
            head_leaving: false,
            head_sweep: None,
            spinner: None,
            touched: 0,
            walked: 0,
            list,
            more: Vec::new(),
            segments: Vec::new(),
            segment_of: Vec::new(),
            to_end,
            last_sent: None,
            sweep: None,
            pending: Vec::new(),
            in_place: HashMap::new(),
            held: HashSet::new(),
            writing: None,
            loading,
            column: Column::default(),
            pictures: Pictures::default(),
            paths: crate::inline_paths::Paths::default(),
            glide: None,
            work: Motion::settled(1.0),
            work_heights: RefCell::default(),
            told: Default::default(),
            stretches: HashMap::new(),
            day: crate::message_times::day(now_ms()),
            renders: 0,
        };
        this.watch(cx);
        this
    }

    /// The list's first item after the rows: the first message being sent.
    fn pending_item(&self) -> usize {
        self.item_of(self.segments.len())
    }

    /// Whether the messages being sent wait for the bot to have tidied its memory. One recorded
    /// keeps what it said while its line folds away.
    pub(super) fn set_tidying(&mut self, tidying: bool, cx: &mut Context<Self>) {
        for shown in &self.pending {
            shown.row.update(cx, |row, cx| row.set_tidying(tidying, cx));
        }
    }

    /// Brings the end in sight when the user sent a message since the last look, wherever they
    /// were: sending is asking to see it, and what answers it.
    fn show_sent(&mut self, all: &[Pending], cx: &mut Context<Self>) {
        let last = all.iter().map(|p| p.key).max();
        if last <= self.last_sent {
            return;
        }
        self.last_sent = last;
        self.glide = None;
        // A page that fills by itself is at its end already, and one not drawn yet has no place
        // to scroll from.
        let height = self.list.viewport_bounds().size.height;
        let at_once = self.room.is_some() || self.filling.is_some() || height <= px(0.);
        let to_end = self.to_end.clone();
        // The scroll draws this view, which is held meanwhile.
        cx.defer(move |cx| {
            to_end.update(cx, |to_end, cx| match at_once {
                true => to_end.arrive(cx),
                false => to_end.go(cx),
            });
        });
    }

    /// Follows the messages being sent: the ones drawn in the conversation (not `queued`) enter
    /// at the end, fold away when gone, say a refusal on their own. One whose record is here
    /// already is that record: in its place when the record was held for it.
    pub(super) fn sync_pending(
        &mut self,
        all: &[Pending],
        page: &SessionPage,
        cx: &mut Context<Self>,
    ) {
        let root = self.id == page.id();
        if root {
            self.show_sent(all, cx);
        }
        let mut recorded = Vec::new();
        for pending in all.iter().filter(|_| root) {
            let Some(accepted) = pending
                .accepted
                .as_ref()
                .filter(|_| pending.refused.is_none())
            else {
                continue;
            };
            let at = (0..self.rows.len())
                .rev()
                .find(|&at| self.model.delivery_of(at) == Some(accepted.delivery.as_str()));
            if let Some(at) = at {
                recorded.push((pending.key, at));
            }
        }
        for &(key, at) in &recorded {
            page.reply.update(cx, |reply, cx| reply.resolve(key, cx));
            let Some(n) = self.pending.iter().position(|shown| shown.key == key) else {
                continue;
            };
            let ix = self.pending_item() + n;
            self.list.splice(ix..ix + 1, 0);
            let shown = self.pending.remove(n);
            if self.held.remove(&at) {
                let block = self.model.blocks()[at].clone();
                let when = self.model.at(at);
                shown
                    .row
                    .update(cx, |row, cx| row.recorded(at, block, when, cx));
                self.rows[at] = shown.row;
                self.in_place.insert(at, key);
                let item = self.item(at);
                self.list.remeasure_items(item..item + 1);
                self.fit(at, cx);
                self.offer_work(at, cx);
            }
        }
        let sent: Vec<&Pending> = all
            .iter()
            .filter(|p| root && !p.queued && !recorded.iter().any(|(key, _)| *key == p.key))
            .collect();
        // Nothing sent from here waits for its answer: the records held are someone else's.
        if !sent.iter().any(|p| p.in_flight()) {
            let held = std::mem::take(&mut self.held);
            for &at in &held {
                let item = self.item(at);
                self.list.remeasure_items(item..item + 1);
            }
            if let Some(&first) = held.iter().min() {
                self.offer_work(first, cx);
            }
        }
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        let mut leaving = false;
        for shown in &mut self.pending {
            match sent.iter().find(|p| p.key == shown.key) {
                Some(pending) => {
                    let refused = pending.refused.clone();
                    let waits = pending.accepted.as_ref().and_then(|a| a.waits.clone());
                    shown.row.update(cx, |row, cx| {
                        row.set_refused(refused, cx);
                        row.set_waits(waits, cx);
                    });
                }
                None if shown.motion.target() == 1.0 => {
                    shown.motion.animate(0.0, PANEL, now, reduce);
                    leaving = true;
                }
                None => {}
            }
        }
        for pending in sent {
            if self.pending.iter().any(|shown| shown.key == pending.key) {
                continue;
            }
            let row = Row::sending(pending, root, page, self.page.clone(), cx);
            let ix = self.pending_item() + self.pending.len();
            self.list.splice(ix..ix, 1);
            self.pending.push(SentRow {
                key: pending.key,
                when: now_ms(),
                row,
                motion: Motion::settled(1.0),
                height: Rc::default(),
            });
        }
        if leaving {
            self.sweep = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(PANEL + FRAME).await;
                this.update(cx, |this, cx| this.swept(cx)).ok();
            }));
        }
        cx.notify();
    }

    /// The message being sent that the block at `at`, just added, records: the one the daemon
    /// took as its delivery.
    fn sent_as(&self, at: usize, page: &SessionPage, cx: &gpui_kit::App) -> Option<u64> {
        let delivery = self.model.delivery_of(at)?;
        if self.id != page.id() {
            return None;
        }
        page.reply
            .read(cx)
            .pending()
            .iter()
            .find(|p| p.is(delivery))
            .map(|p| p.key)
    }

    /// Whether the user's message at `at` waits to be drawn: one sent from here waits for the
    /// daemon's answer, and it may be its record.
    fn holds(&self, at: usize, page: &SessionPage, cx: &gpui_kit::App) -> bool {
        let user = matches!(&self.model.blocks()[at], Block::Message { from, .. } if from == USER);
        user && self.id == page.id()
            && page
                .reply
                .read(cx)
                .pending()
                .iter()
                .any(|p| !p.queued && p.in_flight())
    }

    fn list() -> ListState {
        let list = ListState::new(0, ListAlignment::Top, px(600.));
        list.set_follow_mode(FollowMode::Tail);
        list
    }

    /// The button back to the end moves this list.
    fn watch(&self, cx: &mut Context<Self>) {
        let (list, me) = (self.list.clone(), cx.entity().downgrade());
        self.to_end
            .update(cx, |to_end, cx| to_end.watch(list, me, cx));
    }

    /// How many items of the list a segment is.
    fn items_of(&self, segment: &Segment) -> usize {
        match segment {
            Segment::Row(at) => 1 + self.more[*at],
            Segment::Group(group) => 1 + group.items.len(),
        }
    }

    /// How many items come before the segments: the line that asks for earlier events, which
    /// stays while it folds away, under the room that holds what is shown at the bottom.
    fn head(&self) -> usize {
        usize::from(self.earlier || self.head_leaving || self.room.is_some())
    }

    /// Changes what the list's first item holds: it comes, goes, or is measured again.
    fn change_head(&mut self, change: impl FnOnce(&mut Self)) {
        let had = self.head();
        change(self);
        let has = self.head();
        match had == has {
            true => self.list.remeasure_items(0..has),
            false => {
                self.list.splice(0..had, has);
                self.room_drawn = px(0.);
            }
        }
    }

    /// Whether it is a bot's conversation whose work is folded away.
    pub(super) fn hides_work(&self) -> bool {
        self.model.is_bot() && !self.work_shown()
    }

    pub fn rows(&self) -> &[Entity<Row>] {
        &self.rows
    }

    pub fn renders(&self) -> usize {
        self.renders
    }

    /// The id of the line of the group the row `at` folds into; `None` for a row in sight.
    pub fn group_line_of(&self, at: usize) -> Option<String> {
        let segment = *self.segment_of.get(at)?;
        matches!(self.segments.get(segment), Some(Segment::Group(_))).then(|| self.line_id(segment))
    }

    pub fn blocks(&self) -> &[Block] {
        self.model.blocks()
    }

    /// When the block at this index came.
    pub fn at(&self, index: usize) -> Option<u64> {
        self.model.at(index)
    }

    /// How many times a row was looked at or changed so far.
    pub fn touched(&self) -> usize {
        self.touched
    }

    /// How many rows of groups were walked so far to say their lines and what stays out of
    /// their folds.
    pub fn walked(&self) -> usize {
        self.walked
    }

    /// How many items the list holds.
    pub fn item_count(&self) -> usize {
        self.list.item_count()
    }

    /// The groups the conversation folds, each the rows it holds.
    pub fn groups(&self) -> Vec<Range<usize>> {
        self.segments
            .iter()
            .filter_map(|segment| match segment {
                Segment::Group(group) => Some(group.rows.clone()),
                Segment::Row(_) => None,
            })
            .collect()
    }

    /// The id of the line of the group that holds these rows.
    pub fn group_id(&self, rows: &Range<usize>) -> Option<String> {
        let segment = *self.segment_of.get(rows.start)?;
        matches!(self.segments[segment], Segment::Group(_)).then(|| self.line_id(segment))
    }

    /// Whether the conversation follows its end.
    pub fn is_following(&self) -> bool {
        self.list.is_following_tail()
    }

    /// The keys a group's fold is kept by, the first naming it.
    fn keys(&self, segment: usize) -> Vec<Key> {
        let Some(Segment::Group(group)) = self.segments.get(segment) else {
            return Vec::new();
        };
        let next = (group.rows.end < self.model.blocks().len())
            .then(|| Key::Before(self.model.seq_of(group.rows.end)));
        match group.cut {
            true => vec![next.unwrap_or(Key::Cut)],
            false => std::iter::once(Key::First(self.model.seq_of(group.rows.start)))
                .chain(next)
                .collect(),
        }
    }

    /// The id of a group's line, which its other ids derive from: stable while earlier history
    /// loads.
    fn line_id(&self, segment: usize) -> String {
        match self.keys(segment).first() {
            Some(Key::First(seq)) => format!("group-{seq}"),
            Some(Key::Before(seq)) => format!("group-before-{seq}"),
            _ => "group-cut".into(),
        }
    }

    fn is_unfolded(&self, segment: usize, cx: &gpui_kit::App) -> bool {
        let Some(keys) = cx
            .try_global::<Unfolded>()
            .and_then(|unfolded| unfolded.0.get(&self.id))
        else {
            return false;
        };
        self.keys(segment).iter().any(|key| keys.contains(key))
    }

    /// Keeps whether a group is unfolded, by each of its keys.
    fn keep(&self, segment: usize, cx: &mut gpui_kit::App) {
        let Some(Segment::Group(group)) = self.segments.get(segment) else {
            return;
        };
        let (open, keys) = (group.open, self.keys(segment));
        let kept = cx
            .default_global::<Unfolded>()
            .0
            .entry(self.id.clone())
            .or_default();
        for key in keys {
            match open {
                true => kept.insert(key),
                false => kept.remove(&key),
            };
        }
    }

    /// The user folds or unfolds the group of `segment`.
    fn toggle(&mut self, segment: usize, cx: &mut Context<Self>) {
        let Some(Segment::Group(group)) = self.segments.get_mut(segment) else {
            return;
        };
        group.open = !group.open;
        self.keep(segment, cx);
        self.reconcile(segment, cx);
        cx.notify();
    }

    /// Makes the rows again from what a link read: the events are folded first, then each
    /// block gets its row.
    pub(super) fn rebuild(&mut self, read: Read, page: &SessionPage, cx: &mut Context<Self>) {
        // The end stays while it is followed, or scrolled to.
        let at_end = self.list.is_following_tail() || self.to_end.read(cx).is_going();
        // A page of earlier events keeps the user where they were reading.
        let anchor = (!read.follow && !at_end).then(|| self.anchor()).flatten();
        // The rows shown stay as they are below an earlier page: only new blocks get a row.
        let mut kept = HashMap::new();
        if !read.follow {
            for (at, row) in std::mem::take(&mut self.rows).into_iter().enumerate() {
                if !self.in_place.contains_key(&at) {
                    kept.insert(self.key_of(at), row);
                }
            }
        }
        let had_head = self.head() == 1;
        self.loading
            .update(cx, |loading, cx| loading.set(Opening::Read, cx));
        self.model = self.model.restarted();
        self.model.place_approvals(read.placed);
        // What is kept to be folded again is only what the fold reads.
        self.events = read
            .events
            .into_iter()
            .map(|event| {
                self.model.apply(&event);
                self.model.kept(event)
            })
            .collect();
        if read.launched_before {
            self.model.prepend_sub_agents();
        }
        self.earlier = read.earlier;
        self.load = Load::Idle;
        if read.follow {
            // Whether it fills the height is known once it is drawn: until then it is at the
            // bottom, and "Show earlier" waits.
            self.room = self.earlier.then_some(UNMEASURED);
            self.filling = self.earlier.then(|| Filling::new(cx));
            self.filled_from = None;
        }
        if !self.earlier {
            self.filling = None;
        }
        self.room_drawn = px(0.);
        self.head_leaving = had_head && !self.earlier;
        if had_head {
            self.sweep_head(cx);
        }
        self.rows.clear();
        self.specials.clear();
        self.more.clear();
        self.segments.clear();
        self.segment_of.clear();
        self.sweep = None;
        self.in_place.clear();
        self.held.clear();
        // A message being sent that the history holds is recorded: it leaves. The user's
        // messages recorded since one was sent that waits for its answer wait with it.
        if self.id == page.id() {
            let pending = page.reply.read(cx).pending().to_vec();
            let recorded: Vec<u64> = pending
                .iter()
                .filter(|p| {
                    (0..self.model.blocks().len())
                        .any(|at| self.model.delivery_of(at).is_some_and(|d| p.is(d)))
                })
                .map(|p| p.key)
                .collect();
            for key in &recorded {
                page.reply.update(cx, |reply, cx| reply.resolve(*key, cx));
            }
            self.pending.retain(|shown| !recorded.contains(&shown.key));
            let since = pending
                .iter()
                .filter(|p| !p.queued && p.in_flight())
                .filter_map(|p| p.since)
                .min();
            if let Some(since) = since {
                let known = |at: usize| {
                    self.model
                        .delivery_of(at)
                        .is_some_and(|d| pending.iter().any(|p| p.is(d)))
                };
                self.held = (0..self.model.blocks().len())
                    .filter(|&at| {
                        matches!(&self.model.blocks()[at], Block::Message { from, .. } if from == USER)
                            && self.model.seq_of(at) > since
                            && !known(at)
                    })
                    .collect();
            }
        }
        self.pending.retain(|shown| shown.motion.target() == 1.0);
        self.writing = self.model.arriving();
        for at in 0..self.model.blocks().len() {
            let block = &self.model.blocks()[at];
            let row = kept
                .remove(&self.key_of(at))
                .filter(|row: &Entity<Row>| *row.read(cx).block == *block);
            self.add_row(at, row, page, cx);
            let arriving = self.writing == Some(at);
            self.rows[at].update(cx, |row, cx| row.set_arriving(arriving, cx));
            self.more[at] = self.rows[at].read(cx).more_pieces().len();
            self.place(at);
        }
        // Each group is said once, whole, and shows what the user left unfolded, at rest.
        for segment in 0..self.segments.len() {
            if !matches!(self.segments[segment], Segment::Group(_)) {
                continue;
            }
            self.summarise(segment);
            self.find_needs(segment, cx);
            let open = self.is_unfolded(segment, cx);
            if let Segment::Group(group) = &mut self.segments[segment] {
                group.open = open;
            }
            let Segment::Group(group) = &self.segments[segment] else {
                continue;
            };
            let wanted = self.wanted(group);
            if let Segment::Group(group) = &mut self.segments[segment] {
                group.items = wanted
                    .into_iter()
                    .map(|at| Shown {
                        at,
                        motion: Motion::settled(1.0),
                        height: Rc::default(),
                    })
                    .collect();
            }
        }
        let items = self.item_of(self.segments.len()) + self.pending.len();
        match read.follow {
            true => {
                self.list = Self::list();
                self.list.reset(items);
                self.list.scroll_to_end();
                self.watch(cx);
            }
            // Earlier pages read: the rows shown before stay where they were, below them.
            false => {
                self.list.reset(items);
                if let Some(quote) = &page.quote_at {
                    self.keep_drawn(quote, cx);
                }
                match anchor {
                    Some(anchor) => self.restore(&anchor),
                    None if at_end => self.to_end.update(cx, |to_end, cx| to_end.arrive(cx)),
                    None => {}
                }
            }
        }
        self.offer_work(0, cx);
        self.read_pictures(page, cx);
        cx.notify();
    }

    /// The bot whose page it is, for the rows that say something of it.
    pub(super) fn bot_changed(&mut self, bot: Option<Rc<OfBot>>, cx: &mut Context<Self>) {
        for row in &self.rows {
            if row.read(cx).bot != bot {
                row.update(cx, |row, cx| row.set_bot(bot.clone(), cx));
            }
        }
    }

    /// Tells each message a bot told, from the row `from` on, whether it offers the work that led
    /// to it ([`work_told`](Self::work_told)): a row never reads the page to know it.
    pub(super) fn offer_work(&mut self, from: usize, cx: &mut Context<Self>) {
        if !self.model.is_bot() {
            return;
        }
        for at in from..self.rows.len() {
            if !self.model.is_told(at) {
                continue;
            }
            let work = self.work_told(at);
            let row = self.rows[at].read(cx);
            if row.work != work || !row.timed {
                self.rows[at].update(cx, |row, cx| {
                    row.work = work;
                    row.timed = true;
                    cx.notify();
                });
                let item = self.item(at);
                self.list.remeasure_items(item..item + 1);
            }
        }
    }

    /// What names the block `at` whatever page of the history was read first: the number of its
    /// event, and how many blocks before it that event made.
    fn key_of(&self, at: usize) -> (u64, usize) {
        let seq = self.model.seq_of(at);
        let same = (0..at)
            .rev()
            .take_while(|&before| self.model.seq_of(before) == seq)
            .count();
        (seq, same)
    }

    /// Gives the block `at` its row: the one it had when it is the same block, else a new one.
    fn add_row(
        &mut self,
        at: usize,
        kept: Option<Entity<Row>>,
        page: &SessionPage,
        cx: &mut Context<Self>,
    ) {
        let block = self.model.blocks()[at].clone();
        if matches!(
            block,
            Block::SubAgents
                | Block::Approval { .. }
                | Block::Question { .. }
                | Block::Asked { .. }
        ) {
            self.specials.push(at);
        }
        if matches!(block, Block::Question { .. }) {
            page.ask_dock.update(cx, |dock, cx| dock.ask_again(cx));
        }
        let when = self.model.at(at);
        if let Some(row) = kept {
            row.update(cx, |row, cx| row.moved(at, when, cx));
            self.rows.push(row);
            self.more.push(0);
            return;
        }
        let me = self.model.me().to_owned();
        let root = self.id == page.id();
        let pictures = Some(self.pictures.clone());
        let paths = Some(self.paths.clone());
        let row = Row::view(
            (at, self.model.seq_of(at)),
            block,
            when,
            me,
            root,
            page,
            self.page.clone(),
            pictures,
            paths,
            cx,
        );
        let opens = self.model.opens(at).cloned();
        let task = match self.model.blocks()[at] {
            Block::TaskCard { task, .. } | Block::TaskDropped { task, .. } => {
                page.bot_task(task, cx)
            }
            _ => None,
        };
        let date = match &self.model.blocks()[at] {
            Block::DateSet { wake } => page.coming().read(cx).find(wake).cloned(),
            _ => None,
        };
        let bot = page.of_bot();
        row.update(cx, |row, _| {
            row.opens = opens;
            row.task = task;
            row.date = date;
            row.bot = bot;
        });
        self.rows.push(row);
        self.more.push(0);
        self.touched += 1;
    }

    /// A group changed: its line is said again, and the rows that stay out of its fold follow.
    /// Whether it is to be drawn again.
    fn group_changed(&mut self, segment: usize, cx: &mut Context<Self>) -> bool {
        let said = self.summarise(segment);
        let needs = self.find_needs(segment, cx);
        if needs || said {
            self.reconcile(segment, cx);
        }
        needs || said
    }

    /// Adds a row for each block added, and draws again each row whose block changed; a group
    /// whose line changed is drawn again with it.
    pub(super) fn changed(
        &mut self,
        changes: &[Change],
        page: &SessionPage,
        cx: &mut Context<Self>,
    ) {
        let mut redraw = false;
        // The first row added or changed: what a message after it offers may change with it.
        let mut first = usize::MAX;
        for change in changes {
            match change {
                Change::Added => {
                    let at = self.rows.len();
                    first = first.min(at);
                    let sent = self.sent_as(at, page, cx);
                    if let Some(key) = sent {
                        page.reply.update(cx, |reply, cx| reply.resolve(key, cx));
                    }
                    let shown = sent.and_then(|key| self.pending.iter().position(|s| s.key == key));
                    match shown {
                        // The message being sent becomes the daemon's, in its place.
                        Some(n) => {
                            let ix = self.pending_item() + n;
                            self.list.splice(ix..ix + 1, 0);
                            let SentRow { key, row, .. } = self.pending.remove(n);
                            let block = self.model.blocks()[at].clone();
                            let when = self.model.at(at);
                            row.update(cx, |row, cx| row.recorded(at, block, when, cx));
                            self.rows.push(row);
                            self.more.push(0);
                            self.touched += 1;
                            self.in_place.insert(at, key);
                        }
                        None => {
                            self.add_row(at, None, page, cx);
                            if sent.is_none() && self.holds(at, page, cx) {
                                self.held.insert(at);
                            }
                        }
                    }
                    let item = self.item_of(self.segments.len());
                    if self.place(at) {
                        self.list.splice(item..item, 1);
                        // The group before is no longer the last: its question folds in, and
                        // its fold is kept by the block after it too.
                        let segment = self.segments.len() - 1;
                        if segment > 0 && matches!(self.segments[segment - 1], Segment::Group(_)) {
                            self.keep(segment - 1, cx);
                            self.group_changed(segment - 1, cx);
                        }
                    }
                    let segment = self.segment_of[at];
                    if let Segment::Group(group) = &self.segments[segment] {
                        if group.rows.len() == 1 {
                            let open = self.is_unfolded(segment, cx);
                            if let Segment::Group(group) = &mut self.segments[segment] {
                                group.open = open;
                            }
                        }
                        self.summarise(segment);
                        self.find_needs(segment, cx);
                        self.reconcile(segment, cx);
                    } else {
                        self.fit(at, cx);
                    }
                    if matches!(self.model.blocks()[at], Block::Text { .. }) {
                        self.to_end.update(cx, |to_end, cx| to_end.wrote(cx));
                    }
                    redraw = true;
                }
                Change::Changed(at) => {
                    first = first.min(*at);
                    let block = self.model.blocks()[*at].clone();
                    if !matches!(
                        block,
                        Block::SubAgents | Block::Approval { .. } | Block::Question { .. }
                    ) {
                        // A request answered by a card has no card of its own to bring up to date.
                        self.specials.retain(|special| special != at);
                    }
                    if let Some(row) = self.rows.get(*at).cloned() {
                        self.touched += 1;
                        row.update(cx, |row, cx| row.set_block(block, cx));
                        let item = self.item(*at);
                        self.list.remeasure_items(item..item + 1);
                        self.fit(*at, cx);
                        let segment = self.segment_of[*at];
                        if matches!(self.segments[segment], Segment::Group(_)) {
                            redraw |= self.group_changed(segment, cx);
                        }
                    }
                }
                Change::Appended(at, piece) => {
                    if let Some(row) = self.rows.get(*at).cloned() {
                        self.touched += 1;
                        row.update(cx, |row, cx| row.append(piece, cx));
                        self.fit(*at, cx);
                    }
                }
            }
        }
        self.offer_work(first, cx);
        redraw |= self.follow_writing(cx);
        self.read_pictures(page, cx);
        if redraw {
            cx.notify();
        }
    }

    /// The pictures the daemon said since the last look are drawn again where they are written,
    /// and those of the place are read with `agent.file` from the machine of the session, this
    /// one as any other (`crate::inline_pictures`).
    fn read_pictures(&mut self, page: &SessionPage, cx: &mut Context<Self>) {
        self.pictures.view_with(&page.viewer);
        self.pictures.of_machine(page.machine());
        self.paths.of_machine(page.machine());
        // Once the turn ended, a picture never said is not awaited any more.
        if self.pictures.wait(self.model.writing()) {
            self.rows_writing("![", cx);
        }
        let (said, to_read) = self.pictures.said(self.model.pictures());
        for src in &said {
            self.picture_changed(src, cx);
        }
        // A path the daemon said is a link from now on, in every reply that writes it.
        for src in self.paths.said(self.model.paths()) {
            for row in &self.rows {
                if row.read(cx).writes(&src) {
                    row.update(cx, |row, cx| row.paths_changed(cx));
                }
            }
            cx.notify();
        }
        let connect = page.files(cx);
        for crate::inline_pictures::ToRead { src, link, mime } in to_read {
            let seq = link.seq;
            let Some(connect) = connect.clone() else {
                self.pictures.read(
                    seq,
                    Err("the machine of the session cannot be reached".into()),
                );
                self.picture_changed(&src, cx);
                continue;
            };
            let reading = cx
                .background_spawn(async move { crate::shown_files::still(&connect, &link, mime) });
            cx.spawn(async move |this, cx| {
                let read = reading.await;
                this.update(cx, |this, cx| {
                    this.pictures.read(seq, read);
                    this.picture_changed(&src, cx);
                })
                .ok();
            })
            .detach();
        }
    }

    /// The runs the user started of the conversation of `agent` changed: each shell block follows
    /// its last. A block is read first: an update builds it again even when it changes nothing.
    pub(super) fn runs_changed(
        &self,
        runs: &[runs::CommandRow],
        agent: &str,
        cx: &mut Context<Self>,
    ) {
        for row in &self.rows {
            let newer: Vec<_> = (row.read(cx).markdown.iter())
                .filter_map(|piece| {
                    let run = piece.read(cx).run_block()?.newer(runs, agent)?;
                    Some((piece.clone(), run))
                })
                .collect();
            for (piece, run) in newer {
                piece.update(cx, |piece, cx| piece.follow_run(run, cx));
            }
        }
    }

    /// The rows whose reply writes the picture `src` are drawn again.
    fn picture_changed(&mut self, src: &str, cx: &mut Context<Self>) {
        self.rows_writing(src, cx);
        cx.notify();
    }

    /// The rows whose reply holds `written` draw their pictures again. Each row is read first:
    /// an update counts as a change and builds the row again even when it notifies nothing.
    fn rows_writing(&self, written: &str, cx: &mut Context<Self>) {
        for row in &self.rows {
            if row.read(cx).writes(written) {
                row.update(cx, |row, cx| row.pictures_changed(cx));
            }
        }
    }

    /// How many pictures written in its replies are read.
    pub fn pictures_drawn(&self) -> usize {
        self.pictures.pictures_read()
    }

    /// The reply being written is another one, or none: the row that was is drawn as it is
    /// written, whole now, and the one that is with its end settled. Whether one changed.
    fn follow_writing(&mut self, cx: &mut Context<Self>) -> bool {
        let writing = self.model.arriving();
        let was = std::mem::replace(&mut self.writing, writing);
        let mut changed = false;
        for at in [was, writing].into_iter().flatten() {
            let Some(row) = self.rows.get(at).cloned() else {
                continue;
            };
            if row.update(cx, |row, cx| row.set_arriving(writing == Some(at), cx)) {
                self.fit(at, cx);
                changed = true;
            }
        }
        changed
    }

    /// A bot's tasks were read again: the card of each that changed is drawn anew from it.
    pub(super) fn tasks_changed(
        &mut self,
        list: &Entity<crate::bot_tasks::TaskList>,
        cx: &mut Context<Self>,
    ) {
        for at in 0..self.rows.len() {
            let Some(Block::TaskCard { task, .. } | Block::TaskDropped { task, .. }) =
                self.model.blocks().get(at)
            else {
                continue;
            };
            let task = list.read(cx).tasks().find(*task).cloned();
            if self.rows[at].read(cx).task != task {
                self.rows[at].update(cx, |row, cx| {
                    row.task = task;
                    // Put back, or not: its button is dimmed no more.
                    row.putting = false;
                    cx.notify();
                });
                self.card_changed(at, cx);
            }
        }
    }

    /// What is coming for a bot was read again: the card of each date that changed is drawn anew.
    pub(super) fn dates_changed(
        &mut self,
        list: &Entity<crate::coming::ComingList>,
        cx: &mut Context<Self>,
    ) {
        for at in 0..self.rows.len() {
            let Some(Block::DateSet { wake }) = self.model.blocks().get(at) else {
                continue;
            };
            let date = list.read(cx).find(wake).cloned();
            if self.rows[at].read(cx).date != date {
                self.rows[at].update(cx, |row, cx| {
                    row.date = date;
                    cx.notify();
                });
                self.card_changed(at, cx);
            }
        }
    }

    /// A row's card was brought up to date: a request answered folds into its group.
    pub(super) fn card_changed(&mut self, at: usize, cx: &mut Context<Self>) {
        if let Some(&segment) = self.segment_of.get(at)
            && matches!(self.segments[segment], Segment::Group(_))
            && self.find_needs(segment, cx)
        {
            self.reconcile(segment, cx);
        }
        let item = self.item(at);
        self.list.remeasure_items(item..item + 1);
        cx.notify();
    }

    /// Whether the row `at` of a group shows under the group's line while it is folded: a call
    /// held for the user's answer, a command still running, a question to the user the daemon
    /// says is open.
    fn needs_the_user(&self, at: usize, cx: &gpui_kit::App) -> bool {
        match &self.model.blocks()[at] {
            Block::Approval { .. } => self.rows[at]
                .read(cx)
                .card()
                .is_some_and(|card| card.decision.is_none()),
            Block::Command(card) => card.ending == Ending::Running,
            // Answered, it is what the user answered that shows, as a message of theirs.
            Block::Question { answers, .. } => self.rows[at].read(cx).asking && answers.is_none(),
            Block::GivenAnswers { answers, .. } => !answers.is_empty(),
            // Waiting for the pilot, which the user may answer first.
            Block::Asked { moved, .. } => !moved && self.rows[at].read(cx).asking,
            // Its line stays in sight once answered too: it is the conversation's one record of
            // what the user decided, and a rare one.
            Block::VaultAsk(_) => true,
            Block::ConnectionReview(review) => review.open,
            _ => false,
        }
    }
}

/// Whether a notice is a delivery the agent was sent, folded to one line, rather than the
/// agent's own end or resumption, or a session it started, said whole.
pub(super) fn is_delivery(kind: &str) -> bool {
    !matches!(
        kind,
        "failed"
            | "ended"
            | "resumed"
            | STARTED_SESSION_KIND
            | COMPACTION_FAILED_KIND
            | crate::conversation::TASK_KIND
            | crate::conversation::CREATED_KIND
    )
}

/// The pieces of a group's line: how many steps (of the part read, when its start is on an
/// earlier page) and how long they took, how many failed, who let them through, the step running now.
pub fn group_line(summary: &Summary, cut: bool) -> Vec<String> {
    let steps = format!(
        "{} {}{}",
        summary.steps,
        if summary.steps == 1 { "step" } else { "steps" },
        if cut { " loaded" } else { "" }
    );
    let over = match summary.ms {
        Some(ms) => say!("steps.over", steps = steps, time = took(ms)),
        None => steps,
    };
    let mut pieces = vec![over];
    if summary.failed > 0 {
        pieces.push(format!("{} failed", summary.failed));
    }
    if summary.retried > 0 {
        pieces.push(format!("{} retried", summary.retried));
    }
    if summary.unknown > 0 {
        pieces.push(format!("{} unknown", summary.unknown));
    }
    pieces.extend(summary.allowed.iter().map(|(who, count)| {
        // Of the steps that can be let through: a thought or a delivery is none.
        match *count == summary.calls {
            true => say!("steps.allowed_by", who = who),
            false => say!("steps.some_allowed_by", count = count, who = who),
        }
    }));
    pieces.extend(summary.running.clone());
    pieces
}

/// How long the steps took: `1.2s`, `45s`, `3 min`.
fn took(ms: u64) -> String {
    match ms {
        0..120_000 => seconds(ms),
        _ => say!("steps.minutes", count = ms / 60_000),
    }
}

impl Render for ConversationView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        crate::timings::built::<Self>(cx);
        self.told = Default::default();
        let _frame = crate::timings::frame("conversation", cx);
        if crate::timings::on(cx) && self.is_read(cx) {
            crate::timings::shown_once_drawn("session", window, cx);
        }
        let p = palette(cx);
        let narrow = window.viewport_size().width < px(crate::shell::NARROW);
        let id = SharedString::from(format!("conversation-{}", self.id));
        let nothing = self.rows.is_empty() && !self.earlier && self.pending.is_empty();
        // A bot's page says what to write to it until something is said: the line stands over
        // the list and folds away at the first message.
        let bot = self
            .page
            .upgrade()
            .and_then(|page| page.read(cx).bot_name().map(str::to_owned));
        if nothing && bot.is_none() {
            // Nothing was said only once the history says so: until then it is being read.
            let read = self.is_read(cx);
            let empty = fade(
                SharedString::from(format!("conversation-empty-fade-{}", self.id)),
                read,
                PANEL,
                window,
                cx,
            );
            return div()
                .id(id)
                .size_full()
                .relative()
                .when(read || empty > 0.0, |d| {
                    d.child(
                        div()
                            .id(SharedString::from(format!(
                                "conversation-empty-{}",
                                self.id
                            )))
                            .max_w(px(780.))
                            .w_full()
                            .mx_auto()
                            .px(self.column.inset(window))
                            .pt(if narrow { space::XL } else { space::XXL })
                            .text_color(p.faint)
                            .opacity(empty)
                            .reads("Nothing said yet.")
                            .child("Nothing said yet.")
                            .test_support(),
                    )
                })
                .child(self.loading.clone())
                .into_any_element();
        }
        // After the list, which is laid out first.
        let measure = (self.earlier || self.room.is_some()).then(|| {
            let view = cx.entity().downgrade();
            canvas(
                move |_, _, cx| {
                    cx.defer(move |cx| {
                        view.update(cx, |view, cx| view.measured(cx)).ok();
                    });
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_0()
        });
        let conversation = div()
            .id(id)
            .size_full()
            .relative()
            .child(
                list(
                    self.list.clone(),
                    cx.processor(|this, ix, window, cx| this.render_item(ix, window, cx)),
                )
                .size_full(),
            )
            .children(measure)
            .child(self.quote(cx))
            .child(self.to_end.clone())
            .child(self.loading.clone())
            .test_support();
        let Some(name) = bot else {
            return conversation.into_any_element();
        };
        let said = SharedString::from(bot_empty(&name));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(presence(
                SharedString::from(format!("bot-empty-line-{}", self.id)),
                nothing && self.is_read(cx),
                self.column.set(
                    self.column
                        .frame(window)
                        .pt(if narrow { space::XL } else { space::XXL })
                        .child(
                            div()
                                .id("bot-empty")
                                .text_color(p.mute)
                                .whitespace_normal()
                                .reads(said.clone())
                                .child(said)
                                .test_support(),
                        ),
                ),
            ))
            .child(div().flex_1().min_h_0().child(conversation))
            .into_any_element()
    }
}
