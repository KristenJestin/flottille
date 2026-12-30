//! The composer of a session: its field, its draft, its chips, what it sends.

mod send;
mod slash;

use crate::glyphs;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui_design_system::color::mix;
use gpui_design_system::motion::{HOVER, PANEL};
use gpui_design_system::{
    Button, Icon, Listing, Toast, TokenEvent, TokenField, Type, fade, palette, space, toast,
};
use gpui_kit::base::input::{Escape, InputEvent, MoveDown, MoveUp, TextareaState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, Div, Entity, Focusable as _,
    InteractiveElement, IntoElement, ParentElement, Pixels, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TestSupportExt as _, WeakEntity, Window,
    canvas, div, px,
};

use super::COMPACT_CHIP;
use super::sending::NOT_INTERRUPTED;
use super::status_line::StatusLine;
use super::waiting::Pending;
use crate::actions::Command;
use crate::attachments::Attachments;
use crate::commands::CommandInfo;
use crate::conversation::Activity;
use crate::kept::{Draft, DraftKey, Keeping, Written};
use crate::limit_bar::LimitBar;
use crate::mode::ModeSwitch;
use crate::session_options::SessionOptions;
use crate::shell::Shell;
use flottille_protocol::words::TIDIES_MEMORY;

/// The reply field's placeholder and its send button's tooltip: the field writes to the root.
pub const REPLY_PLACEHOLDER: &str = "Reply…";

/// The placeholder of a bot's composer: `Write to Ada…`.
pub fn bot_placeholder(name: &str) -> String {
    format!("Write to {name}…")
}

/// What a bot's page says before anything was said: what to write to it.
pub fn bot_empty(name: &str) -> String {
    format!(
        "Tell {name} what you want done: it launches sessions in its scope, follows them, and \
         writes here when one lands or needs you."
    )
}

/// What a bot's page says over its composer while `machine`, the one it runs on, is off: what is
/// written to it waits on this machine until that one is back (`docs/remote.md`, "Machines are
/// one").
pub fn bot_off(name: &str, machine: &str) -> String {
    format!("{name} runs on {machine}, which is off: what you write waits for it there.")
}

pub const SEND: &str = "Send";

/// What a chip takes once it gave its words up for its icon (12 px each side and the icon).
const ICON_CHIP_WIDTH: f32 = 38.;
/// The toolbar's width under which the optional chips give their words up for their icons. The
/// pickers, the mode, Compact, Attach and Send need about 720 px (a 1280 px window's toolbar is 628
/// px).
const TOOLBAR_TIGHT: f32 = 740.;
/// The room the control takes at rest (padding and its word): how wide it is while its word
/// gives way.
const COMPACT_CHIP_WIDTH: f32 = 80.;
const COMPACT_HINT: &str = "Its prompt cache expired: a summary makes the next turn read a short history instead of the whole conversation at full price.";
/// The composer's button that interrupts the turn that runs.
pub const STOP: &str = "Stop the turn";
/// The reply field is one line high when empty, and grows with its lines up to this many.
const REPLY_MAX_ROWS: usize = 10;
/// What a toast says when the daemon refuses the message, or the interruption.
pub const NOT_SENT: &str = "The message was not sent";
/// What a message says under it from the moment it is sent until the daemon records it.
pub const SENDING: &str = "Sending…";

/// The composer of a session: it writes to the root agent, and only to it. A word at the cursor
/// that starts with `/` lists the project's commands: picking one completes it into `/name `, and
/// the daemon sends the instructions of each command the message uses with it. Each command the
/// message uses is a chip in the text, where it was typed, as each picture is (#773, #846).
pub struct Reply {
    /// The actions of its session's machine, given when it is made (#1271).
    asks: crate::actions::Actions,
    /// It writes to a bot (`bot.send`), not to a session.
    to_bot: bool,
    /// The dock of its page's asks: the one in front as a message is sent is answered by it.
    pub(super) dock: WeakEntity<crate::ask_dock::AskDock>,
    /// The root agent: fixed when the composer is made, the only agent it writes to.
    session: String,
    project: String,
    /// The project's commands, as the daemon listed them when `/` was last typed.
    commands: Option<Vec<CommandInfo>>,
    /// What follows the `/` of the word at the cursor, while it starts with one: the `/` list is
    /// open.
    slash: Option<String>,
    /// Where that word is in the message, its `/` included: what picking a command replaces.
    slash_at: std::ops::Range<usize>,
    /// The rows of the `/` list, which unfold as a command matches and fold away as it does not.
    /// Kept as they were while the list closes, so that it folds away with its rows.
    slash_rows: Listing<(String, String)>,
    /// Until when the closed `/` list still folds away above the page; past it the list is drawn
    /// in place, folded, and not deferred (see [`Reply::render_slash`]).
    slash_leaving: Option<std::time::Instant>,
    /// The entry of the `/` list the keyboard is on.
    highlighted: usize,
    /// Escape closed the `/` list: it stays closed until the message is no longer a `/` word.
    dismissed: bool,
    /// Review is on in the project: the `/` list offers `/review`.
    review: bool,
    /// What the window knows of the parts of Flottille the user can turn off.
    extensions: WeakEntity<crate::extensions::Registry>,
    /// The field: its text, and the chips of its commands and its pictures.
    tokens: Entity<TokenField>,
    /// Its text, as `tokens` edits it.
    field: Entity<TextareaState>,
    /// A message was put back: its commands become chips once they are known.
    rechip: bool,
    pub(super) options: Entity<SessionOptions>,
    /// What the root does while its turn runs, in the bar under the field.
    status_line: Entity<StatusLine>,
    /// Why the root's last turn failed while its session stayed, until a turn starts again.
    stayed: Option<String>,
    pub mode: Entity<ModeSwitch>,
    has_text: bool,
    focused: bool,
    sending: bool,
    /// The root runs a turn: the composer offers to interrupt it.
    running: bool,
    /// The bot tidies its memory: the bar says it, with nothing to interrupt.
    tidying: bool,
    /// Something waits over the composer, the messages being sent there included.
    pub(super) waits: bool,
    /// An interruption was asked and not answered yet.
    interrupting: bool,
    /// The root's prompt cache expired (`agent.cache_expired`): the composer offers Compact
    /// before sending until its next turn or compaction.
    compact_offered: bool,
    /// Whether that toggle is ticked: from the setting, then as the user leaves it.
    compact: bool,
    /// The width the toolbar had when it was last drawn: the optional chips give their words up
    /// for their icons while it is short.
    toolbar_width: Rc<Cell<Pixels>>,
    /// What stands on it at a usage limit.
    limit: Entity<LimitBar>,
    /// The messages sent and not recorded yet, the oldest first: each shows from the moment it
    /// is sent, and one the daemon refused stays until it is sent again or taken back.
    pending: Vec<Pending>,
    /// The key the next message sent takes.
    next_pending: u64,
    /// Deliveries that left the queue (withdrawn: `None`) or will never be read (`Some`, why)
    /// before the daemon's answer named them: the answer finds them here.
    left: HashMap<String, Option<String>>,
    /// What the root does while its turn runs, for the line above the field.
    activity: Option<Activity>,
    /// The pictures that go with the next message.
    attached: Attachments,
    /// The passages of the conversation it quotes, each a chip in the field (#1933, #2122).
    quotes: crate::quotes::Quotes,
    /// What the daemon keeps of the draft, and the wait before it is written.
    keeping: Keeping,
    renders: usize,
    _subscriptions: Vec<Subscription>,
}

impl Reply {
    /// Makes the composer the bot `name`'s: its messages go with `bot.send`, and its field says
    /// whom it writes to.
    pub fn to_bot(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.to_bot = true;
        self.limit.update(cx, |limit, _| limit.of_bot(name));
        let placeholder = bot_placeholder(name);
        self.field.update(cx, |field, cx| {
            field.set_placeholder(placeholder, window, cx)
        });
    }

    pub fn new(
        shell: WeakEntity<Shell>,
        asks: crate::actions::Actions,
        machine: Option<String>,
        session: String,
        project: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let tokens = cx.new(|cx| TokenField::new("reply-text", window, cx).label("Message"));
        let field = tokens.read(cx).input().clone();
        field.update(cx, |field, cx| {
            field.set_auto_grow(1, REPLY_MAX_ROWS, cx);
            field.set_submit_on_enter(true, cx);
            field.set_placeholder(REPLY_PLACEHOLDER, window, cx);
        });
        let subscriptions = vec![
            cx.subscribe(&tokens, |this: &mut Self, _, event: &TokenEvent, cx| {
                this.attached.chip_changed(event, cx);
                this.quotes.chip_changed(event, &this.tokens, cx);
                this.draft_changed(cx);
            }),
            cx.subscribe_in(
                &field,
                window,
                |this, field, event, window, cx| match event {
                    InputEvent::Change => {
                        this.draft_changed(cx);
                        let text = field.read(cx).value().to_string();
                        let has_text = !text.trim().is_empty();
                        if this.has_text != has_text {
                            this.has_text = has_text;
                            cx.notify();
                        }
                        let cursor = field.read(cx).cursor();
                        this.typed_at(&text, cursor, cx);
                        this.attached.follow(cx);
                        this.quotes.follow(&this.tokens, cx);
                        this.chip_commands(false, window, cx);
                    }
                    InputEvent::PressEnter { shift: false, .. } => this.enter(window, cx),
                    InputEvent::Focus if !this.focused => {
                        this.focused = true;
                        cx.notify();
                    }
                    InputEvent::Blur if this.focused => {
                        this.focused = false;
                        cx.notify();
                    }
                    _ => {}
                },
            ),
        ];
        let mode = cx.new(|_| ModeSwitch::new(shell.clone(), session.clone()).asking(asks.clone()));
        let options =
            cx.new(|_| SessionOptions::new(shell.clone(), session.clone()).asking(asks.clone()));
        let toolbar_width = Rc::new(Cell::new(px(0.)));
        let limit = {
            let (asks, shell, session) = (asks.clone(), shell.clone(), session.clone());
            let width = toolbar_width.clone();
            cx.new(|cx| LimitBar::new(asks, shell, session, width, cx))
        };
        let reply = Self {
            asks,
            to_bot: false,
            dock: WeakEntity::new_invalid(),
            keeping: Keeping::new(DraftKey::Session {
                machine,
                agent: session.clone(),
            }),
            session,
            project,
            commands: None,
            slash: None,
            slash_at: 0..0,
            slash_rows: Listing::default(),
            slash_leaving: None,
            highlighted: 0,
            dismissed: false,
            review: false,
            extensions: WeakEntity::new_invalid(),
            attached: Attachments::new(tokens.clone()),
            quotes: crate::quotes::Quotes::default(),
            tokens,
            field,
            rechip: false,
            options,
            status_line: cx.new(|_| StatusLine::new()),
            stayed: None,
            mode,
            has_text: false,
            focused: false,
            sending: false,
            running: false,
            tidying: false,
            waits: false,
            interrupting: false,
            pending: Vec::new(),
            next_pending: 0,
            compact_offered: false,
            compact: false,
            toolbar_width,
            limit,
            left: HashMap::new(),
            activity: None,
            renders: 0,
            _subscriptions: subscriptions,
        };
        // A message put back or pasted shows its chips without a `/` typed first.
        reply.list_commands(cx);
        reply
    }

    /// The agent it writes to: the session's root.
    pub fn session(&self) -> &str {
        &self.session
    }

    /// The composer of a session being started: nothing is sent from it, there is no agent yet
    /// to take it. The session's own composer takes its place once it started.
    pub fn hold_sends(&mut self) {
        self.sending = true;
    }

    /// Takes what was typed in `other`, the composer of the page that stood in for its session
    /// while it started: its words and its pictures, and the focus if it had it.
    pub fn take_from(
        &mut self,
        other: &Entity<Reply>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Whether the window has the caret in it, not what its events said last.
        let (draft, focused) = {
            let other = other.read(cx);
            let focused = other.field.read(cx).focus_handle(cx).is_focused(window);
            (other.draft_now(cx), focused)
        };
        if draft.is_empty() {
            // Nothing typed, the caret still goes where the user put it.
            if focused {
                let focus = self.field.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
            }
            return;
        }
        let Draft {
            text,
            pictures,
            quotes,
        } = draft;
        self.restore_all(
            &text,
            pictures,
            Default::default(),
            quotes,
            focused,
            window,
            cx,
        );
        self.draft_changed(cx);
    }

    pub fn field(&self) -> &Entity<TextareaState> {
        &self.field
    }

    /// The field with its chips.
    pub fn tokens(&self) -> &Entity<TokenField> {
        &self.tokens
    }

    /// The chip of the picture `at` (in the order of [`Reply::attachments`]) is in the text.
    pub fn has_chip(&self, at: usize, cx: &App) -> bool {
        self.attached.has_chip(at, cx)
    }

    /// Makes a chip of each command the text names (`all`: the word at the caret too).
    fn chip_commands(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(commands) = &self.commands else {
            return;
        };
        let names: Vec<String> = commands.iter().map(|c| c.name.clone()).collect();
        crate::tokens::chip_commands(
            &self.tokens,
            |name| names.iter().any(|known| known == name),
            all,
            window,
            cx,
        );
    }

    /// The provider shown and the model and effort pickers under the field.
    pub fn options(&self) -> &Entity<SessionOptions> {
        &self.options
    }

    pub fn is_sending(&self) -> bool {
        self.sending
    }

    /// An interruption was asked and not answered yet.
    pub fn is_interrupting(&self) -> bool {
        self.interrupting
    }

    /// The messages sent and not recorded yet, the oldest first.
    pub fn pending(&self) -> &[Pending] {
        &self.pending
    }

    /// The pictures that go with the next message.
    pub fn attachments(&self) -> Vec<Arc<gpui_kit::Image>> {
        self.attached.pictures()
    }

    /// How many times the draft was written to the daemon.
    pub fn drafts_sent(&self) -> usize {
        self.keeping.sent()
    }

    /// How many writes of the draft were asked and not answered yet.
    pub fn drafts_unanswered(&self) -> usize {
        self.keeping.unanswered()
    }

    /// The composer as the daemon keeps it: its text with each quote's marker where its chip is,
    /// its pictures and its quotes.
    fn draft_now(&self, cx: &App) -> Draft {
        let mut quotes = Vec::new();
        let (text, pictures) = self.attached.draft_with(
            &mut |id| crate::quotes::Quotes::mark(id, &mut quotes, cx),
            cx,
        );
        Draft {
            text,
            pictures,
            quotes: quotes.into_iter().map(|(_, quote)| quote).collect(),
        }
    }

    /// The message as it would be sent now: its text, each quote's chip as its marker (#2122),
    /// and its quotes in that order.
    fn message_now(&self, cx: &App) -> (String, Vec<flottille_protocol::Quote>) {
        let mut quotes = Vec::new();
        let text = self.attached.message_with(
            &mut |id| crate::quotes::Quotes::mark(id, &mut quotes, cx),
            cx,
        );
        (text, quotes.into_iter().map(|(_, quote)| quote).collect())
    }

    /// Quotes `quote` in the field, a chip where the caret is, and puts the caret right after it,
    /// ready to answer (#2122).
    pub fn quote(
        &mut self,
        quote: flottille_protocol::Quote,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.quotes.add(quote, &self.tokens, window, cx);
        let focus = self.field.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.draft_changed(cx);
        cx.notify();
    }

    /// The keys of the passages it quotes, in the order of their chips: `quote-<key>`.
    pub fn quote_keys(&self) -> Vec<u64> {
        self.quotes.keys()
    }

    /// The passages it quotes, as they would be sent now.
    pub fn quoted(&self, cx: &App) -> Vec<flottille_protocol::Quote> {
        self.message_now(cx).1
    }

    /// Its text as it would be sent now, each quote's chip as its marker.
    pub fn message_text(&self, cx: &App) -> String {
        self.message_now(cx).0
    }

    /// The field, its text and its chips, its edge lit while it has the caret.
    fn render_field(&self, focus: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        div()
            .id("reply-field")
            .rounded(px(11.))
            .bg(p.field)
            .border_1()
            .border_color(mix(p.field_line, p.focus_line, focus))
            .min_h(px(60.))
            .px(space::LG)
            .py(space::MD)
            .text_size(px(14.))
            .line_height(px(21.))
            .cursor_text()
            .child(self.tokens.clone())
            .on_click(cx.listener(|this, _, window, cx| {
                let focus = this.field.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
            }))
            .test_support()
    }

    /// The draft changed: it is written 500 ms after the last change.
    fn draft_changed(&mut self, cx: &mut Context<Self>) {
        self.keeping.changed(cx, Self::keep_draft_now);
    }

    /// Writes the draft to the daemon now, when it does not hold it already. Asked once this
    /// update is over: the shell may be the one updating (it started or answered something).
    fn keep_draft_now(&mut self, cx: &mut Context<Self>) {
        if let Some(write) = self.draft_to_write(cx, false) {
            self.asks.send(write);
        }
    }

    /// What the daemon must be asked to keep the draft as it is now, if it does not hold it
    /// (`closing`: the window is closing, `Keeping::write`).
    pub fn draft_to_write(&mut self, cx: &mut Context<Self>, closing: bool) -> Option<Command> {
        let now = self.draft_now(cx);
        self.keeping.write(now, closing)
    }

    /// Whether the daemon answered the read of the draft.
    pub fn draft_was_read(&self) -> bool {
        self.keeping.was_read()
    }

    /// The daemon answered the read of the draft: a composer still empty takes it, a field the
    /// user typed in meanwhile keeps their words, and is written.
    pub fn draft_read(
        &mut self,
        found: Option<Draft>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let typed = !self.draft_now(cx).is_empty();
        self.keeping.answered(found.clone());
        match found {
            Some(draft) if !typed => {
                let Draft {
                    text,
                    pictures,
                    quotes,
                } = draft;
                self.restore_all(
                    &text,
                    pictures,
                    Default::default(),
                    quotes,
                    false,
                    window,
                    cx,
                );
            }
            _ if typed => self.draft_changed(cx),
            _ => {}
        }
        // The row says whether it holds a draft, and now it knows.
        cx.notify();
    }

    /// The daemon did not answer the read of the draft: nothing is written, and it is asked
    /// again.
    pub fn draft_read_failed(&mut self, cx: &mut Context<Self>) {
        self.keeping.read_failed(cx, Self::read_draft_again);
    }

    fn read_draft_again(&mut self, _: &mut Context<Self>) {
        let key = self.keeping.key().clone();
        self.asks.send(Command::DraftRead { key });
    }

    /// The daemon answered a write of the draft.
    pub fn draft_written(&mut self, result: Written, cx: &mut Context<Self>) {
        if self.keeping.wrote(result) {
            self.draft_changed(cx);
        }
    }

    /// The composer holds something the user has not sent: text, a picture or a quote.
    pub fn holds_draft(&self) -> bool {
        self.has_text || !self.attachments().is_empty() || !self.quotes.is_empty()
    }

    /// A big picture is still being scaled down.
    pub fn is_scaling(&self) -> bool {
        self.attached.is_scaling()
    }

    /// The line above the field: what the root does while a turn runs, that a bot tidies its
    /// memory, else why its last turn
    /// failed while its session stayed.
    pub fn status(&self) -> Option<String> {
        match self.running {
            true => self.activity.as_ref().map(Activity::line),
            false if self.tidying => Some(TIDIES_MEMORY.to_owned()),
            false => self.stayed.clone(),
        }
    }

    pub(super) fn set_tidying(&mut self, tidying: bool, cx: &mut Context<Self>) {
        if self.tidying != tidying {
            self.tidying = tidying;
            self.sync_status(cx);
            cx.notify();
        }
    }

    pub(super) fn set_stayed(&mut self, stayed: Option<String>, cx: &mut Context<Self>) {
        if self.stayed != stayed {
            self.stayed = stayed;
            self.sync_status(cx);
            cx.notify();
        }
    }

    pub(super) fn set_activity(&mut self, activity: Option<Activity>, cx: &mut Context<Self>) {
        if self.activity != activity {
            self.activity = activity;
            self.sync_status(cx);
            cx.notify();
        }
    }

    /// Hands the bar's status line what the root does now, or none once the turn ended.
    fn sync_status(&mut self, cx: &mut Context<Self>) {
        let status = self.status().map(SharedString::from);
        self.status_line.update(cx, |line, cx| line.set(status, cx));
    }

    pub(super) fn set_images(&mut self, images: Option<bool>) {
        self.attached.set_takes(images);
    }

    fn attached_of(&mut self) -> &mut Attachments {
        &mut self.attached
    }

    /// Attaches a picture, or says in a toast why not; the text in the field stays.
    pub fn attach(&mut self, image: gpui_kit::Image, cx: &mut Context<Self>) {
        self.attached.attach(image, cx, Self::attached_of);
        self.draft_changed(cx);
    }

    /// Attaches a file (dropped on the composer, or picked): a picture, or any other.
    pub fn attach_file(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        self.attached.attach_file(path, cx, Self::attached_of);
        self.draft_changed(cx);
    }

    /// Attaches a large text as a file, as a paste of it does (#848).
    pub fn attach_text(&mut self, text: String, cx: &mut Context<Self>) {
        self.attached.attach_text(text, cx);
    }

    pub fn detach(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.attached.detach(at, window, cx);
        self.draft_changed(cx);
    }

    /// The root runs a turn.
    pub fn is_running(&self) -> bool {
        self.running
    }

    /// Whether the composer offers Compact before sending, ticked as `compact` says when it
    /// starts to.
    pub fn offer_compact(&mut self, offered: Option<bool>, cx: &mut Context<Self>) {
        if offered.is_some() == self.compact_offered {
            return;
        }
        self.compact_offered = offered.is_some();
        if let Some(compact) = offered {
            self.compact = compact;
        }
        cx.notify();
    }

    /// The toggle shows, and whether it is ticked.
    pub fn compact_offer(&self) -> Option<bool> {
        self.compact_offered.then_some(self.compact)
    }

    pub fn toggle_compact(&mut self, cx: &mut Context<Self>) {
        if !self.compact_offered {
            return;
        }
        self.compact = !self.compact;
        cx.notify();
    }

    /// What the control's tooltip says: what it does and why it is offered.
    pub fn compact_hint(&self) -> &'static str {
        COMPACT_HINT
    }

    /// Measures the toolbar as it is drawn, and draws the composer again when its width changed.
    fn toolbar_measure(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (width, id) = (self.toolbar_width.clone(), cx.entity_id());
        canvas(
            move |bounds: Bounds<Pixels>, _, cx: &mut App| {
                if width.get() != bounds.size.width {
                    width.set(bounds.size.width);
                    cx.notify(id);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }

    /// Whether the toolbar is too short for its optional chips' words: they show their icons.
    fn toolbar_tight(&self) -> bool {
        let width = self.toolbar_width.get();
        width > px(0.) && width < px(TOOLBAR_TIGHT)
    }

    /// A chip's room while `squeeze` (0 to 1) takes its words from it: `full` wide with them,
    /// the icon's width without; at rest it is its natural width.
    fn squeezed(chip: AnyElement, full: f32, squeeze: f32) -> Div {
        div()
            .flex_none()
            .when(squeeze > 0.0 && squeeze < 1.0, |d| {
                d.w(px(full + (ICON_CHIP_WIDTH - full) * squeeze))
                    .overflow_hidden()
            })
            .child(chip)
    }

    /// Compact before sending, a ghost control just left of Send, drawn only while there is
    /// something to compact: its room opens and it fades in, folds and fades out, the status line
    /// beside it giving way and taking back the room over the same time, so no control jumps and
    /// the toolbar keeps its height. Its ground follows the toggle, never the accent fill; in a
    /// short toolbar its word gives way to its icon (the room closes over `PANEL`).
    fn render_compact(
        &self,
        squeeze: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let shown = fade(
            "reply-compact-shown",
            self.compact_offered,
            PANEL,
            window,
            cx,
        );
        if !self.compact_offered && shown == 0.0 {
            return None;
        }
        let icon_only = squeeze > 0.5;
        let chip = Button::choice("reply-compact", COMPACT_CHIP, self.compact)
            .ghost()
            .when(icon_only, |b| b.leading(Icon::Fold))
            .icon_only(icon_only)
            .tooltip(self.compact_hint())
            .on_click(cx.listener(|this, _, _, cx| this.toggle_compact(cx)));
        let room = COMPACT_CHIP_WIDTH + (ICON_CHIP_WIDTH - COMPACT_CHIP_WIDTH) * squeeze;
        Some(
            Self::squeezed(chip.into_any_element(), COMPACT_CHIP_WIDTH, squeeze)
                .opacity(shown)
                .when(shown < 1.0, |d| d.w(px(room) * shown).overflow_hidden())
                .into_any_element(),
        )
    }

    /// What stands on it at a usage limit.
    pub fn limit(&self) -> &Entity<LimitBar> {
        &self.limit
    }

    pub(super) fn set_running(&mut self, running: bool, cx: &mut Context<Self>) {
        if self.running != running {
            self.running = running;
            self.sync_status(cx);
            cx.notify();
        }
    }

    /// Interrupts the turn that runs: the agent stays alive, and the turn ends cancelled. Nothing
    /// happens while no turn runs.
    pub fn interrupt(&mut self, cx: &mut Context<Self>) {
        if !self.running || self.interrupting {
            return;
        }
        self.interrupting = true;
        let command = Command::Interrupt {
            session: self.session.clone(),
        };
        self.asks.send(command);
        cx.notify();
    }

    /// What the daemon answered to an interruption.
    pub fn interrupted(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        self.interrupting = false;
        if let Some(why) = refused {
            toast(Toast::failure(NOT_INTERRUPTED).detail(why), cx);
        }
        cx.notify();
    }

    pub fn renders(&self) -> usize {
        self.renders
    }
}

impl Render for Reply {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focus = fade("reply-focus", self.focused, HOVER, window, cx);
        self.renders += 1;
        crate::timings::built::<Self>(cx);
        let p = palette(cx);
        let can_send = (self.has_text || !self.attached.is_empty() || !self.quotes.is_empty())
            && !self.sending;
        let squeeze = fade(
            "reply-toolbar-tight",
            self.toolbar_tight(),
            PANEL,
            window,
            cx,
        );
        let swap = fade(
            "reply-stop-swap",
            self.running && !can_send,
            HOVER,
            window,
            cx,
        );
        self.attached.place(window, cx);
        if self.rechip && self.commands.is_some() {
            self.rechip = false;
            self.chip_commands(true, window, cx);
        }
        let strip = self.attached.strip(window, cx, |this, tile, window, cx| {
            this.attached.detach_tile(tile, window, cx);
            this.draft_changed(cx);
        });
        let slash = self.render_slash(window, cx);
        let composer =
            Attachments::taken_by(div().id("reply").relative().w_full(), cx, Self::attached_of)
                // While the `/` list is open, the arrows move in it and Escape closes it, before the
                // field takes them.
                .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                    if this.slash_open() {
                        cx.stop_propagation();
                        this.highlight(-1, cx);
                    }
                }))
                .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                    if this.slash_open() {
                        cx.stop_propagation();
                        this.highlight(1, cx);
                    }
                }))
                .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                    if this.slash_open() {
                        cx.stop_propagation();
                        this.dismissed = true;
                        cx.notify();
                    }
                }))
                .child(slash)
                // Escape interrupts the turn that runs; with none running it is left to others.
                .on_key_down(cx.listener(|this, event: &gpui_kit::KeyDownEvent, _, cx| {
                    if this.running && event.keystroke.key == "escape" {
                        cx.stop_propagation();
                        this.interrupt(cx);
                    }
                }))
                .p(space::SM)
                .rounded(px(16.))
                .bg(p.shell)
                .border_1()
                .border_color(p.line)
                .shadow_lg()
                .ui_text()
                .text_color(p.text)
                .child(strip)
                .child(self.render_field(focus, cx))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(space::XS)
                        .relative()
                        .pt(space::SM)
                        .px(space::XS)
                        .child(self.toolbar_measure(cx))
                        // A bot's mode and models are in its settings only (`docs/bots.md`).
                        .when(!self.to_bot, |d| {
                            d.child(self.options.clone()).child(self.mode.clone())
                        })
                        .child(Attachments::button(cx, Self::attached_of))
                        // What the root does while its turn runs, where the line above the field was.
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .justify_end()
                                .pr(space::MD)
                                .child(self.status_line.clone()),
                        )
                        .children(
                            self.render_compact(squeeze, window, cx)
                                .filter(|_| !self.to_bot),
                        )
                        .child(
                            // Stop takes Send's place while Send has nothing to send: the two cross-fade
                            // in one slot.
                            div()
                                .id("reply-send-slot")
                                .relative()
                                .flex_none()
                                .size(px(30.))
                                .when(swap < 1.0, |d| {
                                    d.child(
                                        div().absolute().inset_0().opacity(1.0 - swap).child(
                                            Button::round("reply-send", Icon::Send, SEND)
                                                .disabled(!can_send)
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.send(window, cx)
                                                })),
                                        ),
                                    )
                                })
                                .when(swap > 0.0, |d| {
                                    d.child(
                                        div().absolute().inset_0().opacity(swap).child(
                                            Button::round("reply-stop", glyphs::STOP, STOP)
                                                .disabled(self.interrupting)
                                                .on_click(
                                                    cx.listener(|this, _, _, cx| {
                                                        this.interrupt(cx)
                                                    }),
                                                ),
                                        ),
                                    )
                                })
                                .test_support(),
                        ),
                )
                .test_support();
        div()
            .w_full()
            .flex()
            .flex_col()
            .child(self.limit.clone())
            .child(composer)
    }
}
