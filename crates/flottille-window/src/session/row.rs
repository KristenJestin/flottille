//! A row of the conversation: its block, its Markdown, what came of it.

mod drawn;
pub(super) mod parts;
pub(super) mod steps;

use crate::a11y::Told as _;
use crate::design::{Scale as _, radius};
use crate::state::{AgentState, Pill, StateIcon, Status};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui_design_system::color::mix;
use gpui_design_system::motion::{Motion, PANEL};
use gpui_design_system::{
    Button, Icon, Listing, Palette, Piece, PulsingLabel, Toast, changing, fold_frame, hoverable,
    icon, palette, space, toast,
};
use gpui_kit::base::TextSelectionScopeId;
use gpui_kit::base::text::TextViewState;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, ElementId, Entity, InteractiveElement,
    IntoElement, ParentElement, Pixels, SharedString, StatefulInteractiveElement, Styled,
    StyledImage as _, Task, TestSupportExt as _, WeakEntity, Window, div, px,
};

use super::SessionPage;
use super::markdown::{MarkdownPiece, markdown_pieces};
use super::reply::{Reply, SENDING};
use super::requests::Asker;
use super::sending::{NOT_SENT_LINE, RETRY};
use super::timer::{ThinkingTimer, timed};
use super::waiting::{Pending, RequestKey, pending_part};
use crate::coming::ComingRow;
use crate::conversation::{Block, Call, CallState, MEMORY_KIND, USER};
use crate::inline_pictures::Pictures;
use crate::links_card::LinksCard;
use crate::shell::Shell;
use flottille_protocol::words::READ_ONCE_TIDIED;
use parts::address;

/// What the step of a compaction says while it runs, and when its agent ended before it did.
pub(super) const COMPACTING: &str = "Compacting the conversation";
const COMPACTION_STOPPED: &str = "Compaction interrupted";

/// The refs a delivery names its commits came back into from another machine: the daemon's own
/// lines (`flottille_core::prompt::came_back`), never an agent's words.
fn returned_refs(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .filter_map(flottille_core::prompt::returned_ref)
}

/// A child in the sub-agents list.
#[derive(Clone, Debug, PartialEq)]
pub struct SubAgent {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub model: Option<String>,
    /// Its provider and model, as a line.
    pub runs_on: String,
    pub doing: String,
    pub status: Entity<Status>,
    /// A request of its own waits for the user: a child never needs them itself, but what it
    /// asked and its parent forwarded is theirs to answer.
    pub asks: bool,
    /// A child session rather than a helper: the list holds both, and says each by its name.
    pub session: bool,
    /// It runs on another machine: the one it runs on, drawn on its line.
    pub machine: Option<RemoteMark>,
}

/// The machine a sub-agent runs on, when it is not this one.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteMark {
    pub machine: String,
    /// Its id on that machine.
    pub agent: String,
    /// The machine's icon and colour, as the member list signs them.
    pub icon: String,
    pub colour: String,
}

/// What a request's card shows, once the page knows it.
#[derive(Clone, Debug, PartialEq)]
pub struct ApprovalCard {
    /// Its machine and its number there.
    pub key: RequestKey,
    pub number: u64,
    /// The tool the agent called.
    pub tool: String,
    /// In the base: it always comes back to the user, whatever the mode.
    pub base: bool,
    /// What the Auto judge said, in one line, when it was judged.
    pub judgement: Option<String>,
    /// `call`, or `action` (a change of the project the agent asks for).
    pub kind: String,
    /// What it changes, in words, one line each.
    pub says: Vec<String>,
    pub asked: Option<String>,
    /// What it does, as Flottille states it: none from a machine of before.
    pub stated: Option<flottille_protocol::deeds::Stated>,
    /// When it was asked.
    pub at: u64,
    /// Who asks, when it is not the agent whose page it is on.
    pub who: Option<Asker>,
    /// The agent's own reason, under its name (`Otto says`): never a part of what is stated.
    pub said: Option<(String, String)>,
    /// The call itself, on one line: a command's line, else the tool and its arguments.
    pub call: Option<String>,
    pub why: Option<String>,
    pub source: Option<String>,
    pub asker: Option<String>,
    /// The routine it is asked for, by its name, when a run of a bot's asks it.
    pub routine: Option<String>,
    /// What a held launch needs shared before it is allowed, when it needs anything.
    pub needs: Option<crate::waiting::Needs>,
    /// The fields of About you an agent proposes for all machines: Allow signs them first.
    pub shares_about: Option<Vec<(String, String)>>,
    /// The control that gives what is left out of it, which says how much: `Show 3 more`.
    pub missing: Option<String>,
    /// Its machine left something out of it: only Show all gives the rest.
    pub cut: bool,
    /// The words the card says: its Allow answers these.
    pub words: Option<String>,
    /// How many files this window shared before it allowed it.
    pub shared: Option<usize>,
    /// `deny`, `once` or `cancelled`, once decided.
    pub decision: Option<String>,
}

impl ApprovalCard {
    /// An agent's request to write a connection: never allowed from its card, which opens the
    /// dialog that shows what it would write.
    pub fn proposes_a_connection(&self) -> bool {
        self.tool == "connections" && self.kind == "action"
    }

    /// A workspace's removal: its title says it whole.
    pub fn removes_a_workspace(&self) -> bool {
        self.tool == "workspace"
            && self
                .asked
                .as_deref()
                .is_some_and(|asked| asked.starts_with("Remove "))
    }

    /// What the removal it asks holds that is saved nowhere else, a line each: it is then allowed
    /// from its confirmation alone.
    pub fn losses(&self) -> &[String] {
        match self.tool == "workspace" {
            true => flottille_protocol::words::losses(&self.says),
            false => &[],
        }
    }

    /// Why a base card always comes back: a session's first message to another asks a leave,
    /// which the daemon's reason names.
    pub fn always_says(&self) -> &'static str {
        flottille_protocol::words::always_says(self.why.as_deref().unwrap_or_default())
    }

    /// The one-line record a decided card folds into.
    pub fn record(&self) -> Option<String> {
        let said = match self.decision.as_deref()? {
            "deny" => "Denied",
            "once" => "Allowed",
            "cancelled" => "Cancelled",
            other => other,
        };
        let mut parts = vec![said.to_owned()];
        parts.extend(self.shared.map(|files| match files {
            1 => "1 file shared".to_owned(),
            files => format!("{files} files shared"),
        }));
        parts.extend(self.asked.clone());
        parts.extend(self.asker.clone());
        if parts.len() == 1 {
            parts.push(format!("#{}", self.number));
        }
        Some(parts.join(" · "))
    }
}

/// The pictures of a row as thumbnails, one tile each (empty while the picture is not read): a
/// click opens them large among those read, and the border of a tile fades in on the hover.
pub(crate) fn thumbnails(
    id: &dyn Fn(&str) -> ElementId,
    name: &str,
    pictures: &[Option<Arc<gpui_kit::Image>>],
    page: Option<&Entity<SessionPage>>,
    (width, height, opacity): (Pixels, Pixels, f32),
    p: &Palette,
    cx: &App,
) -> AnyElement {
    let p = *p;
    div()
        .id(id(name))
        .flex()
        .flex_wrap()
        .gap(space::SM)
        .when(opacity < 1.0, |d| d.opacity(opacity))
        .children(pictures.iter().enumerate().map(|(n, picture)| {
            let thumb = div()
                .id(id(&format!("image-{n}")))
                .flex_none()
                .w(width)
                .h(height)
                .rounded(radius::CONTROL)
                .border_1()
                .border_color(p.line2)
                .bg(p.card)
                .overflow_hidden();
            let (Some(picture), Some(page)) = (picture, page) else {
                return thumb.test_support().into_any_element();
            };
            let viewer = page.read(cx).viewer.clone();
            let loaded: Vec<Arc<gpui_kit::Image>> = pictures.iter().flatten().cloned().collect();
            let place = pictures[..n].iter().flatten().count();
            hoverable(
                thumb
                    .cursor_pointer()
                    .aria_label(SharedString::from(format!("Open picture {}", n + 1)))
                    .presses(move |_, _, cx| {
                        viewer.update(cx, |viewer, cx| viewer.show(loaded.clone(), place, cx));
                    })
                    .child(
                        gpui_kit::img(picture.clone())
                            .size_full()
                            .rounded(radius::CONTROL)
                            .object_fit(gpui_kit::ObjectFit::Cover),
                    ),
                move |d, t| d.border_color(mix(p.line2, p.mute, t)),
            )
            .into_any_element()
        }))
        .test_support()
        .into_any_element()
}

/// One row of the conversation: a block, and what the row keeps of its own (a fold, the
/// thinking timer, the call marks, the card's answer in flight).
pub struct Row {
    at: usize,
    /// The number of the event that made its block: 0 for one the daemon has not said.
    seq: u64,
    /// The agent whose conversation it is, as the page names it.
    me: String,
    /// It is the root's: a conversation with one agent needs no name over its replies.
    root: bool,
    page: WeakEntity<SessionPage>,
    /// Shared with nothing: a piece streamed is appended to it in place.
    pub(super) block: Rc<Block>,
    /// When its block came.
    when: Option<u64>,
    /// A thought, a report or an edit's diff unfolded.
    open: bool,
    /// The reply or the thought as Markdown, in the pieces [`markdown_pieces`] cuts: a piece
    /// streamed parses the last one again, never the whole reply.
    pub(super) markdown: Vec<Entity<MarkdownPiece>>,
    /// How many bytes of Markdown were handed to the parser to read again so far: a piece that
    /// did not change counts none, one that grew counts its whole length (the parser reads
    /// again its last block, which is no more than that).
    parsed: usize,
    /// It is the reply still being written: see [`crate::stream_markdown`].
    arriving: bool,
    /// Where a selection begun in its text stays: see [`MarkdownPiece`].
    scope: TextSelectionScopeId,
    /// A user's message with chips (its pictures where they were put, its commands): drawn as
    /// the composer drew them, in place of its Markdown.
    pieces: Option<Vec<Piece>>,
    thinking: Option<(Entity<PulsingLabel>, Entity<ThinkingTimer>)>,
    calls: Vec<(Entity<Status>, Entity<StateIcon>)>,
    pub(super) sub_agents: Vec<SubAgent>,
    /// The children of other machines, which fold away when they go.
    remote_rows: Listing<SubAgent>,
    /// A task's card: its sessions, as they come, and their marks.
    task_card: crate::bot_tasks::CardParts,
    pub(super) card: Option<ApprovalCard>,
    icons: HashMap<String, Entity<StateIcon>>,
    pills: HashMap<String, Entity<Pill>>,
    /// Its question waits for the user's answer, as the daemon says: its card shows.
    pub(super) asking: bool,
    /// It is a message the user sent from the composer: being sent, refused, or recorded since.
    sent: Option<Sent>,
    /// The lines of a card of links, and the pictures among them.
    links: LinksCard,
    /// What it needs of its page, given to it: two pages may be drawn at once (#2685).
    home: Home,
    /// The pictures of the conversation, which its reply draws where it wrote them.
    pictures: Option<Pictures>,
    /// The paths of files the daemon said, which its reply draws as links where it wrote them.
    paths: Option<crate::inline_paths::Paths>,
    /// It shows a reply of the agent: the pictures written in it are drawn.
    pictured: bool,
    /// The session its report comes from, as the delivery names it: the card opens it.
    pub(super) opens: Option<crate::conversation::Opens>,
    /// The bot whose page it is on, a task's card's task as the page last read it, and whether it
    /// shows the work that led to it (`None`: it offers none). Given to it and changed as they
    /// change: a row that read the page to draw would be drawn again each time the page is.
    pub(super) bot: Option<Rc<OfBot>>,
    pub(super) task: Option<crate::bot_tasks::Task>,
    /// The date of the card of one its bot set, as the page last read it, while it is to come; and
    /// what the card last said, drawn while it folds away.
    pub(super) date: Option<ComingRow>,
    pub(super) date_was: Option<ComingRow>,
    pub(super) work: Option<bool>,
    /// Put it back of a dropped task's line was pressed: its button is dimmed while the message
    /// goes, until the task is read again.
    pub(super) putting: bool,
    /// It is a message a bot told: its time stands over it, and is not said again under it.
    pub(super) timed: bool,
    /// The lines of its steps, each by the id of its first call, and those that are open.
    step_lines: Listing<steps::StepLine>,
    opened: HashSet<String>,
    /// The files its steps made, by their call's id.
    made: HashMap<String, super::edit::Edit>,
    /// The edit it shows.
    edit: Option<super::edit::Edit>,
    /// It was shown from a quote and is lit, and was ever: only then does it draw a light.
    lit: bool,
    ever_lit: bool,
    unlight: Option<Task<()>>,
    renders: usize,
}

/// What a row needs of the page it is in.
pub(super) struct Home {
    /// The machine of its session (`None`: this one), and what asks it for a file.
    pub(super) machine: Option<String>,
    pub(super) files: Option<crate::link::Connect>,
    /// It is a session's in its panel, whose ground is raised.
    pub(super) raised: bool,
}

/// What a row of a bot's page draws of the bot.
#[derive(PartialEq)]
pub(super) struct OfBot {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) machine: Option<String>,
    pub(super) show_work: bool,
    pub(super) shell: WeakEntity<Shell>,
}

/// A message of the user shown from the moment it was sent. Its fades are kept here rather than
/// by `fade` and `presence`: once the daemon records it the row moves to another item of the
/// list and is drawn under other ids, and the state of an element would start over.
struct Sent {
    key: u64,
    /// The pictures as they were sent: they need no reading back.
    images: Vec<Arc<gpui_kit::Image>>,
    /// Why the daemon refused it, the last time it did: said while the reason folds away.
    refused: Option<String>,
    /// 1 once recorded: the ink of a message sent.
    ink: Motion,
    /// 1 while it is being sent: the `Sending…` line, or, its machine off, what it waits for.
    sending: Motion,
    /// Its machine is off: why, which the line says in place of `Sending…`.
    waits: Option<String>,
    /// The bot tidies its memory and reads it right after, which the line says then.
    tidying: bool,
    sending_height: Rc<Cell<Pixels>>,
    /// 1 while refused: its reason, Retry and Edit.
    failed: Motion,
    failed_height: Rc<Cell<Pixels>>,
}

/// How much of its ink a message keeps while it is being sent.
const QUIET: f32 = 0.6;

impl Row {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn view(
        (at, seq): (usize, u64),
        block: Block,
        when: Option<u64>,
        me: String,
        root: bool,
        page: &SessionPage,
        weak: WeakEntity<SessionPage>,
        pictures: Option<Pictures>,
        paths: Option<crate::inline_paths::Paths>,
        cx: &mut gpui_kit::App,
    ) -> Entity<Row> {
        let sub_agents = match block {
            Block::SubAgents => page.sub_agents(cx),
            _ => Vec::new(),
        };
        let card = match block {
            Block::Approval { number } => page.shown_card(number),
            _ => None,
        };
        let asking = match block {
            Block::Question { seq, .. } => page.asking(seq),
            _ => false,
        };
        cx.new(|cx| {
            let mut row = Row {
                at,
                seq,
                me,
                root,
                page: weak,
                block: Rc::new(Block::Text {
                    text: String::new(),
                }),
                when,
                open: false,
                markdown: Vec::new(),
                parsed: 0,
                arriving: false,
                scope: TextSelectionScopeId::new(),
                pieces: None,
                thinking: None,
                calls: Vec::new(),
                sub_agents,
                remote_rows: Listing::default().at_rest(),
                task_card: crate::bot_tasks::CardParts::default(),
                bot: None,
                task: None,
                date: None,
                date_was: None,
                work: None,
                putting: false,
                timed: false,
                card,
                icons: HashMap::new(),
                pills: HashMap::new(),
                asking,
                sent: None,
                links: LinksCard::default(),
                home: page.home(cx),
                pictures,
                paths,
                pictured: false,
                opens: None,
                step_lines: Listing::default().at_rest(),
                opened: HashSet::new(),
                made: HashMap::new(),
                edit: None,
                lit: false,
                ever_lit: false,
                unlight: None,
                renders: 0,
            };
            row.set_block(block, cx);
            row
        })
    }

    /// The row of a message being sent: the bubble the daemon's record of it will be, quieter.
    pub(super) fn sending(
        pending: &Pending,
        root: bool,
        page: &SessionPage,
        weak: WeakEntity<SessionPage>,
        cx: &mut gpui_kit::App,
    ) -> Entity<Row> {
        let block = Block::Message {
            from: USER.into(),
            text: pending.text.clone(),
            images: (0..pending.images.len())
                .map(|n| format!("pending-{}-{n}", pending.key))
                .collect(),
            commands: None,
            quotes: pending.quotes.clone(),
        };
        let row = Row::view(
            (0, 0),
            block.clone(),
            None,
            String::new(),
            root,
            page,
            weak,
            None,
            None,
            cx,
        );
        row.update(cx, |row, cx| {
            row.sent = Some(Sent {
                key: pending.key,
                images: pending.images.clone(),
                refused: pending.refused.clone(),
                ink: Motion::settled(0.0),
                sending: Motion::settled(if pending.refused.is_some() { 0.0 } else { 1.0 }),
                waits: pending.accepted.as_ref().and_then(|a| a.waits.clone()),
                tidying: page.holds_for_memory(),
                sending_height: Rc::default(),
                failed: Motion::settled(if pending.refused.is_some() { 1.0 } else { 0.0 }),
                failed_height: Rc::default(),
            });
            // Its pasted texts' chips, which a message being sent shows before their files.
            row.set_block(block, cx);
        });
        row
    }

    /// The bot whose page it is on changed: the rows that say something of it are drawn again.
    /// Its page came in a panel, or left it: what is raised in it changes its colour.
    pub(super) fn set_raised(&mut self, raised: bool, cx: &mut Context<Self>) {
        self.home.raised = raised;
        for piece in &self.markdown {
            piece.update(cx, |piece, cx| {
                piece.raised = raised;
                cx.notify();
            });
        }
    }

    pub(super) fn set_bot(&mut self, bot: Option<Rc<OfBot>>, cx: &mut Context<Self>) {
        self.bot = bot;
        let says = match &*self.block {
            Block::Report { .. } | Block::TaskCard { .. } | Block::TaskDropped { .. } => true,
            Block::Notice { kind, .. } => kind == MEMORY_KIND,
            _ => false,
        };
        if says {
            cx.notify();
        }
    }

    /// The message being sent was refused (`Some`), or is sent again (`None`).
    pub(super) fn set_waits(&mut self, waits: Option<String>, cx: &mut Context<Self>) {
        if let Some(sent) = self.sent.as_mut()
            && sent.waits != waits
        {
            sent.waits = waits;
            cx.notify();
        }
    }

    /// The bot tidies its memory, and reads the message being sent right after; or no longer.
    pub(super) fn set_tidying(&mut self, tidying: bool, cx: &mut Context<Self>) {
        if let Some(sent) = self.sent.as_mut()
            && sent.tidying != tidying
        {
            sent.tidying = tidying;
            cx.notify();
        }
    }

    pub(super) fn set_refused(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        let (now, reduce) = (cx.background_executor().now(), cx.reduce_motion());
        let Some(sent) = self.sent.as_mut() else {
            return;
        };
        let failed = refused.is_some();
        if sent.failed.target() == f32::from(u8::from(failed)) && sent.refused == refused {
            return;
        }
        if refused.is_some() {
            sent.refused = refused;
        }
        sent.failed
            .animate(if failed { 1.0 } else { 0.0 }, PANEL, now, reduce);
        sent.sending
            .animate(if failed { 0.0 } else { 1.0 }, PANEL, now, reduce);
        cx.notify();
    }

    /// Its block is the same, at another index: older blocks came in before it.
    pub(super) fn moved(&mut self, at: usize, when: Option<u64>, cx: &mut Context<Self>) {
        self.at = at;
        self.when = when;
        cx.notify();
    }

    /// The message being sent is recorded: the row is the daemon's, at `at`, in its place, and its
    /// ink and its line move to the sent state.
    pub(super) fn recorded(
        &mut self,
        at: usize,
        block: Block,
        when: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        let (now, reduce) = (cx.background_executor().now(), cx.reduce_motion());
        self.at = at;
        self.when = when;
        if let Some(sent) = self.sent.as_mut() {
            sent.ink.animate(1.0, PANEL, now, reduce);
            sent.sending.animate(0.0, PANEL, now, reduce);
            sent.failed.animate(0.0, PANEL, now, reduce);
        }
        self.set_block(block, cx);
        cx.notify();
    }

    /// The lines under a message the user sent while they show: `Sending…`, or why it was
    /// refused with Retry and Edit; each unfolds and folds away.
    fn sent_lines(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(sent) = &self.sent else {
            return Vec::new();
        };
        let now = cx.background_executor().now();
        let p = palette(cx);
        let key = sent.key;
        let mut lines = Vec::new();
        let mut fold = |motion: &Motion, height: &Rc<Cell<Pixels>>, part: &str, line: Div| {
            let (t, running) = (motion.value(now), motion.is_running(now));
            if running {
                window.request_animation_frame();
            }
            if t > 0.0 || running {
                let frame = fold_frame(
                    pending_part(key, part),
                    motion.target() == 1.0,
                    running,
                    t,
                    height,
                    line,
                );
                lines.push(frame.into_any_element());
            }
        };
        // Its machine off, it waits on this one: the line says it, as a waiting message does.
        let said = SharedString::from(match sent.waits.as_deref() {
            Some(why) => crate::queued::waits_for_machine(why),
            None if sent.tidying => READ_ONCE_TIDIED.to_owned(),
            None => SENDING.to_owned(),
        });
        let sending = div().pt(space::XS).flex().justify_end().child(changing(
            pending_part(key, "sending-said"),
            said,
            move |said| {
                div()
                    .id(pending_part(key, "sending"))
                    .flex()
                    .items_center()
                    .gap(space::XS)
                    .text_small()
                    .text_color(p.faint)
                    .reads(said.clone())
                    .child(icon(Icon::Clock).size(px(11.)).text_color(p.faint))
                    .child(said)
                    .test_support()
                    .into_any_element()
            },
        ));
        fold(&sent.sending, &sent.sending_height, "sending-line", sending);
        let why = sent.refused.clone().unwrap_or_default();
        let said = SharedString::from(format!("{NOT_SENT_LINE} · {why}"));
        let page = self.page.clone();
        let on = move |act: fn(&mut Reply, u64, &mut Window, &mut Context<Reply>)| {
            let page = page.clone();
            move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut gpui_kit::App| {
                let Some(reply) = page.upgrade().map(|page| page.read(cx).reply.clone()) else {
                    return;
                };
                reply.update(cx, |reply, cx| act(reply, key, window, cx));
            }
        };
        let failed = div()
            .pt(space::XS)
            .flex()
            .flex_col()
            .items_end()
            .gap(space::XS)
            .child(
                // The reason is the daemon's words: the line shrinks to the room there is, and
                // they wrap in it.
                div().w_full().flex().justify_end().child(
                    div()
                        .id(pending_part(key, "failed"))
                        .min_w_0()
                        .max_w(px(540.))
                        .flex()
                        .items_center()
                        .gap(space::XS)
                        .text_small()
                        .text_color(p.fail)
                        .reads(said.clone())
                        .child(
                            icon(Icon::Warning)
                                .size(px(11.))
                                .flex_none()
                                .text_color(p.fail),
                        )
                        .child(div().min_w_0().child(said))
                        .test_support(),
                ),
            )
            .child(
                div()
                    .flex()
                    .gap(space::XS)
                    .child(
                        Button::quiet(pending_part(key, "retry"), RETRY)
                            .leading(Icon::Restart)
                            .on_click(on(|reply, key, _, cx| reply.retry(key, cx))),
                    )
                    .child(
                        Button::quiet(pending_part(key, "edit"), crate::queued::EDIT)
                            .leading(crate::glyphs::MESSAGE)
                            .on_click(on(|reply, key, window, cx| {
                                reply.edit_pending(key, window, cx)
                            })),
                    ),
            );
        fold(&sent.failed, &sent.failed_height, "failed-line", failed);
        lines
    }

    pub fn block(&self) -> &Block {
        &self.block
    }

    /// Its question is open, or no longer: its card unfolds or folds away.
    pub(super) fn set_asking(&mut self, asking: bool, cx: &mut Context<Self>) {
        if self.asking != asking {
            self.asking = asking;
            cx.notify();
        }
    }

    /// The refs a report says its commits came back into from another machine, in words:
    /// `Branch back: refs/flottille/machines/server/<launch>/feat/export`.
    fn branches_back(&self) -> Option<String> {
        let Block::Report { text, .. } = &*self.block else {
            return None;
        };
        let refs: Vec<&str> = returned_refs(text).collect();
        match refs.as_slice() {
            [] => None,
            [one] => Some(format!("Branch back: {one}")),
            many => Some(format!("Branches back: {}", many.join(", "))),
        }
    }

    /// The line drawn over the row, when it has one: who sent a message (none for the user's:
    /// the bubble says it), whose report it is, who launched the sub-agents, who asked a request.
    pub fn label(&self) -> Option<String> {
        match &*self.block {
            Block::Message { from, .. } if from != USER => Some(from.clone()),
            Block::Relayed { peer, sent, .. } => Some(match sent {
                true => format!("to {peer}"),
                false => format!("from {peer}"),
            }),
            Block::Text { .. } => self.author().map(str::to_owned),
            Block::Report { from, .. } => Some(format!("Report from {from}")),
            Block::SubAgents => Some(format!("launched by {}", self.me)),
            Block::Approval { .. } => self
                .card
                .as_ref()
                .and_then(|card| card.record().or_else(|| card.source.clone())),
            _ => None,
        }
    }

    /// Whose reply it is: a session's own agent has no name on screen, it is told by the bot's
    /// or its provider's.
    fn voice(&self, cx: &App) -> String {
        let page = self.page.upgrade().filter(|_| self.root);
        page.and_then(|page| page.read(cx).root_voice())
            .unwrap_or_else(|| self.me.clone())
    }

    /// Who says it, when the row is a message: the name of the article an accessibility client
    /// reads.
    pub(super) fn teller(&self, cx: &App) -> Option<SharedString> {
        let author = match &*self.block {
            Block::Message { from, .. } if from == USER => "You".to_owned(),
            Block::Message { from, .. } => from.clone(),
            Block::Text { .. } => self.voice(cx),
            Block::Relayed { peer, sent, .. } => {
                let named = self
                    .page
                    .upgrade()
                    .map_or_else(|| peer.clone(), |page| page.read(cx).peer_named(peer, cx));
                let way = if *sent { "to" } else { "from" };
                format!("{way} {named}")
            }
            Block::Report { .. } => self.label()?,
            _ => return None,
        };
        Some(author.into())
    }

    /// The words of the message, copied when they are asked: the block is only held until then.
    pub(super) fn words(&self) -> impl FnOnce() -> String + 'static {
        let block = self.block.clone();
        move || match &*block {
            Block::Message { text, .. }
            | Block::Text { text }
            | Block::Relayed { text, .. }
            | Block::Report { text, .. } => text.clone(),
            _ => String::new(),
        }
    }

    /// The head of a compaction that runs: its label, then how long it has taken.
    pub fn compaction_head(&self, cx: &gpui_kit::App) -> Option<String> {
        let Block::Compacting { .. } = &*self.block else {
            return None;
        };
        let (label, timer) = self.thinking.as_ref()?;
        Some(format!(
            "{} {}",
            label.read(cx).text(),
            timer.read(cx).time()
        ))
    }

    /// The head of a thought: what its label says, then the time it took when one is shown.
    pub fn thought_head(&self, cx: &gpui_kit::App) -> Option<String> {
        let Block::Thought { since, until, .. } = &*self.block else {
            return None;
        };
        let (label, timer) = self.thinking.as_ref()?;
        let label = label.read(cx).text();
        Some(match until.is_none() || timed(*since, *until) {
            true => format!("{label} {}", timer.read(cx).time()),
            false => label.to_owned(),
        })
    }

    /// How many bytes of Markdown were handed to the parser to read again so far: what a piece
    /// streamed costs the parser, whatever the machine does meanwhile.
    pub fn parsed(&self) -> usize {
        self.parsed
    }

    /// How many times the pieces of its Markdown were drawn so far: a frame draws the pieces in
    /// view, never all of a long reply.
    pub fn pieces_drawn(&self, cx: &gpui_kit::App) -> usize {
        self.markdown.iter().map(|m| m.read(cx).renders).sum()
    }

    /// The text a reply or a thought shows, its Markdown drawn: as of the last parse that landed.
    pub fn rendered(&self, cx: &gpui_kit::App) -> Option<String> {
        let pieces = self
            .markdown
            .iter()
            .map(|piece| piece.read(cx).state.read(cx));
        let rendered = pieces.map(|state| state.rendered_text().as_str().to_owned());
        matches!(
            *self.block,
            Block::Text { .. }
                | Block::Thought { .. }
                | Block::Message { .. }
                | Block::Relayed { .. }
                | Block::Report { .. }
        )
        .then(|| rendered.collect())
    }

    /// Selects all the text the row shows, as `Ctrl+A` over it does.
    pub fn select_all(&self, cx: &mut Context<Self>) {
        for piece in &self.markdown {
            let state = piece.read(cx).state.clone();
            state.update(cx, |state, cx| state.select_all(cx));
        }
    }

    /// What the user selected in the text the row shows.
    pub fn selected_text(&self, cx: &gpui_kit::App) -> String {
        let pieces = self.markdown.iter();
        let selected: Vec<String> = pieces
            .map(|piece| piece.read(cx).state.read(cx).selected_text())
            .filter(|text| !text.is_empty())
            .collect();
        selected.join("\n\n")
    }

    /// Every Markdown piece it draws.
    pub fn pieces(&self) -> &[Entity<MarkdownPiece>] {
        &self.markdown
    }

    /// The pieces of a reply past its first, which the list draws as items of their own.
    pub fn more_pieces(&self) -> &[Entity<MarkdownPiece>] {
        match *self.block {
            Block::Text { .. } => self.markdown.get(1..).unwrap_or_default(),
            _ => &[],
        }
    }

    /// Shows `text` as Markdown: each piece that did not change keeps its parse, and one that
    /// grew parses what it gained.
    fn set_markdown(&mut self, text: &str, muted: bool, chips: bool, cx: &mut Context<Self>) {
        // A shell block of a reply is a piece of its own, which its foot goes under.
        let cuts = match self.pictured {
            true => crate::run_block::cut(text),
            false => vec![crate::run_block::Cut {
                text: text.into(),
                at: 0,
                depth: 0,
                block: None,
            }],
        };
        let pieces: Vec<(&str, usize, &crate::run_block::Cut)> = (cuts.iter())
            .flat_map(|cut| {
                let mut from = cut.at;
                let whole = match cut.block {
                    Some(_) => vec![&*cut.text],
                    None => markdown_pieces(&cut.text),
                };
                whole.into_iter().map(move |piece| {
                    let at = from;
                    from += piece.len();
                    (piece, at, cut)
                })
            })
            .collect();
        for (at, &(piece, offset, cut)) in pieces.iter().enumerate() {
            let (depth, block) = (cut.depth, cut.block.clone());
            // Only the end of a reply still arriving is not what it will be.
            let arriving = self.arriving && at + 1 == pieces.len();
            let piece = match arriving {
                true => crate::stream_markdown::arriving(piece),
                false => piece.into(),
            };
            // The paths of a reply the daemon said are written as links, which only a piece
            // given their plugin parses: the others keep the view's own parser.
            let linked = self
                .paths
                .as_ref()
                .filter(|_| self.pictured && !arriving)
                .and_then(|paths| paths.linked(&piece));
            let paths = linked.as_ref().and(self.paths.clone());
            let piece: &str = linked.as_deref().unwrap_or(&piece);
            // Only a piece that writes a picture is given the parser of pictures: another parser
            // configuration than the view's own parses the piece again, whole and at once.
            let pictures = self
                .pictures
                .clone()
                .filter(|_| self.pictured && piece.contains("!["));
            match self.markdown.get(at) {
                Some(markdown) => {
                    let (state, grew) = markdown.update(cx, |markdown, cx| {
                        markdown.chips = chips;
                        if markdown.arriving != arriving {
                            markdown.arriving = arriving;
                            cx.notify();
                        }
                        // A block whose fence closes while the piece arrives is coloured: its
                        // highlighter reads the text.
                        markdown.text = arriving.then(|| Arc::from(piece));
                        if !markdown.draws && crate::drawn_blocks::may_draw(piece) {
                            markdown.draws = true;
                            cx.notify();
                        }
                        if (markdown.offset, markdown.depth) != (offset, depth) {
                            (markdown.offset, markdown.depth) = (offset, depth);
                            cx.notify();
                        }
                        markdown.set_block(self.seq, block, cx);
                        // Once given, it keeps it: its configuration changes once at most.
                        if markdown.pictures.is_none() && pictures.is_some() {
                            markdown.pictures = pictures;
                            cx.notify();
                        }
                        if markdown.paths.is_none() && paths.is_some() {
                            markdown.paths = paths;
                            cx.notify();
                        }
                        let grew = markdown.bytes != piece.len();
                        markdown.bytes = piece.len();
                        let language = super::markdown::language(piece);
                        if markdown.language != language {
                            markdown.language = language;
                            cx.notify();
                        }
                        (markdown.state.clone(), grew)
                    });
                    self.parsed += if grew { piece.len() } else { 0 };
                    state.update(cx, |state, cx| state.set_text(piece, cx));
                }
                None => {
                    let state = cx.new(|cx| TextViewState::markdown(piece, cx));
                    let scope = self.scope;
                    self.parsed += piece.len();
                    let page = Some(self.page.clone());
                    let raised = self.home.raised;
                    self.markdown.push(cx.new(|_| MarkdownPiece {
                        state,
                        muted,
                        chips,
                        scope,
                        arriving,
                        text: arriving.then(|| Arc::from(piece)),
                        highlighter: None,
                        page,
                        draws: crate::drawn_blocks::may_draw(piece),
                        bytes: piece.len(),
                        language: super::markdown::language(piece),
                        pictures,
                        paths,
                        offset,
                        depth,
                        run: block.map(|block| crate::run_block::RunBlock::new(self.seq, block)),
                        raised,
                        renders: 0,
                    }));
                }
            }
        }
        self.markdown.truncate(pieces.len());
    }

    /// The name over an agent's reply: none for the root's.
    pub fn author(&self) -> Option<&str> {
        match *self.block {
            Block::Text { .. } if !self.root => Some(&self.me),
            _ => None,
        }
    }

    pub fn renders(&self) -> usize {
        self.renders
    }

    pub fn sub_agents(&self) -> &[SubAgent] {
        &self.sub_agents
    }

    pub fn card(&self) -> Option<&ApprovalCard> {
        self.card.as_ref()
    }

    /// The state each call's mark shows.
    pub fn marks(&self, cx: &gpui_kit::App) -> Vec<AgentState> {
        self.calls.iter().map(|(s, _)| s.read(cx).state()).collect()
    }

    pub(super) fn set_block(&mut self, block: Block, cx: &mut Context<Self>) {
        self.pictured = matches!(block, Block::Text { .. });
        if let Block::Links { links } = &block {
            let home = (self.home.machine.as_deref(), self.home.files.clone());
            self.links
                .show(links, home, cx, |row: &mut Row| &mut row.links);
        }
        if let Block::Text { text }
        | Block::Thought { text, .. }
        | Block::Report { text, .. }
        | Block::Question { text, .. }
        | Block::Asked { text, .. } = &block
        {
            let muted = matches!(block, Block::Thought { .. });
            self.set_markdown(text, muted, false, cx);
        }
        // The user's own message is selectable like a reply: the same view, fed what was typed.
        // One with chips (a picture where it was put, a command) shows them as the composer did,
        // and nothing of what the agent received for a command (#846).
        match &block {
            Block::Message {
                text,
                commands,
                images,
                quotes,
                ..
            } => {
                let names: &[String] = commands.as_ref().map_or(&[][..], |c| c.names.as_slice());
                // A marker typed by hand, with no picture of its place, stays text.
                let pieces = crate::tokens::pieces_of(
                    text,
                    |name| names.iter().any(|known| known == name),
                    |at, found| {
                        (at < images.len()).then(|| {
                            gpui_design_system::Token::new(
                                format!("picture-{at}"),
                                crate::tokens::sent_picture_look(found.number, &found.name),
                            )
                        })
                    },
                );
                // A message still being sent has no file yet for its pasted texts nor its files.
                let sending = self
                    .sent
                    .as_ref()
                    .is_some_and(|sent| sent.ink.target() == 0.0);
                let pieces = crate::tokens::shown_chips(pieces, sending);
                // A quote is a chip where it was put (#2122).
                let pieces = crate::quotes::Quotes::shown(pieces, quotes);
                self.pieces = crate::tokens::has_tokens(&pieces).then_some(pieces);
                self.set_markdown(&as_typed(text), false, false, cx);
            }
            // Another session's words are an agent's, written in Markdown as its replies are.
            Block::Relayed { text, .. } => self.set_markdown(text, false, false, cx),
            _ => {}
        }
        match &block {
            Block::Thought { since, until, .. } => {
                let (since, until) = (*since, *until);
                let ended = if timed(since, until) {
                    "Thought for"
                } else {
                    "Thought"
                };
                match &self.thinking {
                    None => {
                        let label = cx.new(|cx| {
                            PulsingLabel::new(
                                if until.is_none() { "Thinking" } else { ended },
                                until.is_none(),
                                cx,
                            )
                        });
                        let timer = cx.new(|_| ThinkingTimer::new(since, until));
                        self.thinking = Some((label, timer));
                    }
                    Some((label, timer)) if until.is_some() => {
                        label.update(cx, |label, cx| {
                            label.set_active(false, cx);
                            label.set_text(ended, cx);
                        });
                        timer.update(cx, |timer, cx| timer.end(until, cx));
                    }
                    Some(_) => {}
                }
            }
            Block::Compacting { since, until } => {
                let (since, until) = (*since, *until);
                let said = match until {
                    None => COMPACTING,
                    Some(_) => COMPACTION_STOPPED,
                };
                match &self.thinking {
                    None => {
                        let label = cx.new(|cx| PulsingLabel::new(said, until.is_none(), cx));
                        let timer = cx.new(|_| ThinkingTimer::new(since, until));
                        self.thinking = Some((label, timer));
                    }
                    Some((label, timer)) if until.is_some() => {
                        label.update(cx, |label, cx| {
                            label.set_active(false, cx);
                            label.set_text(said, cx);
                        });
                        timer.update(cx, |timer, cx| timer.end(until, cx));
                    }
                    Some(_) => {}
                }
            }
            Block::Diff { path, lines, .. } => {
                self.edit = Some(super::edit::Edit::new(lines.clone(), path))
            }
            Block::Steps { calls } => {
                for (at, call) in calls.iter().enumerate() {
                    if let (Some(made), Some(path)) = (&call.made, &call.path)
                        && !self.made.contains_key(&call.id)
                    {
                        let edit = super::edit::Edit::new(made.lines.clone(), path);
                        self.made.insert(call.id.clone(), edit);
                    }
                    let state = call_state(call);
                    match self.calls.get(at) {
                        Some((status, _)) => {
                            if status.read(cx).state() != state {
                                status.update(cx, |status, cx| status.set(state, cx));
                            }
                        }
                        None => {
                            let status = cx.new(|_| Status::new(state));
                            let icon = cx.new(|cx| StateIcon::new(status.clone(), cx));
                            self.calls.push((status, icon));
                        }
                    }
                }
            }
            _ => {}
        }
        if !matches!(block, Block::Approval { .. }) {
            self.card = None;
        }
        // A step that ran and became its mark keeps no timer.
        if !matches!(block, Block::Thought { .. } | Block::Compacting { .. }) {
            self.thinking = None;
        }
        self.block = Rc::new(block);
        cx.notify();
    }

    /// Whether it shows a reply of the agent whose text holds `written`.
    pub(super) fn writes(&self, written: &str) -> bool {
        matches!(&*self.block, Block::Text { text } if text.contains(written))
    }

    /// A path it writes was said: its text is drawn again, the path a link.
    pub(super) fn paths_changed(&mut self, cx: &mut Context<Self>) {
        if let Block::Text { text } = &*self.block {
            let text = text.clone();
            self.set_markdown(&text, false, false, cx);
            cx.notify();
        }
    }

    /// A picture it writes was said, read or no longer awaited: its pieces draw it again.
    pub(super) fn pictures_changed(&mut self, cx: &mut Context<Self>) {
        for piece in &self.markdown {
            piece.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    }

    /// Its reply is still being written, or no longer. Whether that changed it.
    pub(super) fn set_arriving(&mut self, arriving: bool, cx: &mut Context<Self>) -> bool {
        if self.arriving == arriving {
            return false;
        }
        self.arriving = arriving;
        if let Block::Text { text } = &*self.block {
            let text = text.clone();
            self.set_markdown(&text, false, false, cx);
            cx.notify();
        }
        true
    }

    /// The reply or the thought it shows goes on with `piece`.
    pub(super) fn append(&mut self, piece: &str, cx: &mut Context<Self>) {
        let block = Rc::make_mut(&mut self.block);
        let muted = matches!(block, Block::Thought { .. });
        if let Block::Text { text } | Block::Thought { text, .. } = block {
            text.push_str(piece);
            let text = text.clone();
            self.set_markdown(&text, muted, false, cx);
            cx.notify();
        }
    }
}

/// The line of a step whose result Flottille cut at the source (`docs/tools.md`, "Long
/// results"): how many characters were left out. Empty, and unlabelled, while none was.
fn cut_said(id: ElementId, cut: Option<u64>, ink: gpui_kit::Hsla) -> impl IntoElement {
    let said = cut.map(|left_out| {
        SharedString::from(format!(
            "cut at the source · {} characters left out",
            crate::settings::grouped(left_out as usize)
        ))
    });
    div()
        .id(id)
        .mono_small()
        .text_color(ink)
        .when_some(said.clone(), |d, said| d.reads(said))
        .children(said)
        .test_support()
}

/// How many child sessions and helpers a session launched: `2 child sessions · 1 helper`, a kind
/// it launched none of never said.
pub(super) fn launched_counts(sessions: usize, helpers: usize) -> String {
    let helpers_said = match helpers {
        1 => "1 helper".to_owned(),
        n => format!("{n} helpers"),
    };
    match (sessions, helpers) {
        (0, _) => helpers_said,
        (n, 0) => flottille_core::leads::child_sessions(n),
        (n, _) => format!(
            "{} · {helpers_said}",
            flottille_core::leads::child_sessions(n)
        ),
    }
}

/// The title of the open list, by what it holds.
pub(super) fn launched_title(sessions: usize, helpers: usize) -> &'static str {
    match (sessions, helpers) {
        (0, _) => "Helpers",
        (_, 0) => "Child sessions",
        _ => "Child sessions and helpers",
    }
}

/// What the folded sub-agents card says: how many there are and in which state, as in
/// `23 helpers · 21 completed · 2 running`, and how many wait for the user, who are counted
/// there and not under their state.
fn sub_agents_said(agents: &[SubAgent], cx: &App) -> (String, usize) {
    let asks = agents.iter().filter(|agent| agent.asks).count();
    let sessions = agents.iter().filter(|agent| agent.session).count();
    let mut line = launched_counts(sessions, agents.len() - sessions);
    for state in [
        AgentState::Completed,
        AgentState::Running,
        AgentState::Waiting,
        AgentState::Idle,
        AgentState::Stopped,
        AgentState::Failed,
    ] {
        let n = agents
            .iter()
            .filter(|agent| !agent.asks && agent.status.read(cx).state() == state)
            .count();
        if n > 0 {
            line.push_str(&format!(" · {n} {}", state.label().to_lowercase()));
        }
    }
    (line, asks)
}

/// What the user typed, as the Markdown that draws it as typed: each mark is escaped, each line
/// keeps its break and its indentation. An address the renderer links by itself is left as typed:
/// an escape inside it would be drawn, backslash and all.
pub(super) fn as_typed(text: &str) -> String {
    let line = |line: &str| {
        let indent = line.len() - line.trim_start_matches(' ').len();
        let mut out = "\u{a0}".repeat(indent);
        let line = &line[indent..];
        let mut at = 0;
        let mut previous = None;
        while at < line.len() {
            let ahead = &line[at..];
            if let Some(length) = address(previous, ahead) {
                out.push_str(&ahead[..length]);
                at += length;
                previous = ahead[..length].chars().last();
                continue;
            }
            let c = ahead.chars().next().unwrap_or_default();
            if "\\`*_{}[]()#+-.!|<>~&$".contains(c) {
                out.push('\\');
            }
            out.push(c);
            at += c.len_utf8();
            previous = Some(c);
        }
        out
    };
    text.split("\n\n")
        .map(|paragraph| paragraph.lines().map(line).collect::<Vec<_>>().join("\\\n"))
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The button that copies a file's whole path, the one a line cut with an ellipsis stands for.
/// Its click is its own: it neither opens the edit nor folds the steps.
pub(super) fn copy_path(id: ElementId, path: &str) -> Button {
    let path = path.to_owned();
    Button::icon(id, Icon::Copy, "Copy the path").on_click(move |_, _, cx| {
        cx.stop_propagation();
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(path.clone()));
        toast(Toast::success("Path copied").detail(path.clone()), cx);
    })
}

fn call_state(call: &Call) -> AgentState {
    match call.state {
        CallState::Running => AgentState::Running,
        CallState::Done => AgentState::Completed,
        // Refused for its input and made again right: nothing went wrong that was not mended.
        CallState::Failed if call.retried => AgentState::Denied,
        // Cut off: it may have been done.
        CallState::Failed if call.unknown => AgentState::Denied,
        CallState::Failed => AgentState::Failed,
        CallState::Interrupted => AgentState::Stopped,
    }
}

/// Where the commands of a message the user typed stand: each `/name` of `names`.
pub fn command_chips(text: &str, names: &[String]) -> Vec<std::ops::Range<usize>> {
    flottille_core::commands::used(text, |name| names.iter().any(|known| known == name))
        .into_iter()
        .map(|(range, _)| range)
        .collect()
}
