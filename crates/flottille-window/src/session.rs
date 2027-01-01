//! A session's page: a header on one line (its title and its place, no state: the state is drawn
//! once, by the icons of the tree and the rail), the shown agent's conversation, live, the
//! composer that writes to the root agent (or, reading a sub-agent, a line saying it belongs to
//! its parent; once the session ended, a line saying why, with Resume when it can be), and a rail
//! with, from its top, the session's agents, its workspace, its runs, and what waits for the user
//! pinned at its bottom; the rail becomes a drawer in a narrower window. A run opens its detail in
//! a drawer that slides in from the right.
//!
//! Every row of the conversation is its own view: a message arriving adds a row or draws one row
//! again, never the others. What an agent, a file or a command said is shown as the daemon gave
//! it (masked and escaped): an agent's replies and thoughts drawn as Markdown, whose images are
//! never loaded, the rest as plain text.
//!
//! The root agent has no name on screen: where a text names it, it is "the conversation".

mod about;
mod bot;
mod browser;
mod column;
mod conversation;
mod ending;
mod follow;
mod held;
mod launched;
mod markdown;
mod memory;
mod menu;
mod over;
mod pictures;
mod quoting;
mod rail;
mod removal;
mod reply;
mod requests;
mod row;
mod runs;
mod sending;
mod start;
mod status_line;
mod timer;
mod waiting;
mod words;

pub use bot::{BotHead, Works, WorksIn};
pub(crate) use column::{Column, Panel, face_place};
pub use conversation::{ConversationView, group_line};
pub use follow::{Follow, Opened};
pub use launched::{LAUNCHED_BY, LAUNCHER_ANSWERS, LED_NOTE, Launch, NOT_STOPPED, STOP_SHOWN};
pub use markdown::{
    COPIED, MarkdownPiece, MarkdownText, markdown_pieces, markdown_style, no_image,
};
pub use memory::OPEN_ITS_MEMORY;
pub use menu::{
    COMPACT, DETACH, NOT_COMPACTED, NOT_RELOADED, OLDER_TOOLS, PIN_ENTRY, PINNED, RELOAD_COMMAND,
    RELOAD_COMMAND_LINE, RELOAD_TOOLS, RELOADED, RELOADS_AFTER_TURN, older_tools,
};
pub(crate) use over::before_title;
pub use quoting::{QUOTE, QUOTE_ID, QUOTED_GONE, SHOW_QUOTED};
pub(crate) use rail::RAIL_ROW;
pub use rail::tie::second_line;
pub(crate) use rail::tie::{FIRST_LINE, Lines, Turn, mark_column, second_line_column, tied};
pub(crate) use rail::workspace::{pull_hover, pull_row};
pub use rail::{
    AGENTS_LIST, AGENTS_SHARE, RAIL_LINE, RAIL_LIST_MAX, RailAgent, RailRow, SessionRail, fold_key,
    review_said,
};
pub(crate) use removal::removal_toast;
pub use removal::{Removed, WorkspaceAction, WorkspaceActions, workspace_menu};
pub use reply::{
    NOT_SENT, REPLY_PLACEHOLDER, Reply, SEND, SENDING, STOP, bot_empty, bot_placeholder,
};
pub use row::parts::{HIDE_ITS_WORK, SEE_ITS_WORK};
pub(crate) use row::thumbnails;
pub use row::{ApprovalCard, RemoteMark, Row, SubAgent, command_chips};
pub use sending::{AGENT_ENDED, AGENT_FAILED, NEVER_READ, NOT_INTERRUPTED, NOT_SENT_LINE, RETRY};
pub use status_line::{StatusLine, root_runs_on, runs_on};
pub use timer::ThinkingTimer;
pub use waiting::{Accepted, Origin, Pending, RequestKey, pending_part};
pub(crate) use words::local_offset;
pub use words::{
    blocked_line, blocked_tip, clock, end_sentence, name_of, said_at, said_at_offset, seconds,
    since_at_offset, state_of,
};

use crate::a11y::Told as _;
use crate::design::{self, Scale as _, step};
use crate::state::{AgentState, Status};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use gpui_design_system::color::mix;
use gpui_design_system::{
    Badge, Button, Drawer, Icon, Popover, Side, changing, enter, icon, palette, presence,
    presence_of, pressable, space, tipped_when_cut,
};
use gpui_kit::base::TextSelection;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, Focusable as _, InteractiveElement,
    IntoElement, ParentElement, Pixels, Render, SharedString, Size,
    StatefulInteractiveElement as _, Styled, Subscription, Task, TestSupportExt as _, WeakEntity,
    Window, div, px,
};

use crate::actions::Command;
use crate::browsers::BrowserList;
use crate::coming::{ComingDialogs, ComingList};
use crate::conversation::VaultAsk;
use crate::end_led::LedEnd;
use crate::exceptions::ExceptionList;
use crate::leaves::LeaveList;
use crate::listens::ListenList;
use crate::loading::SessionStarting;
use crate::model::Place;
use crate::picture_viewer::PictureViewer;
use crate::providers::Providers;
use crate::queued::QueuedMessages;
use crate::runs::{CommandList, CommandPanel, CommandRow};
use crate::sentences::say;
use crate::session_link::{self, PlaceFacts, Request, SessionLink, SessionUpdate, TreeAgent};
use crate::shell::{Layout, Shell};
use crate::subscriptions::SubscriptionList;
use crate::text_viewer::TextViewer;
use crate::tree::place_name;
use crate::waiting::Waiting;
use about::About;
use flottille_protocol::QuoteSource;
use follow::Reader;
use gpui_design_system::drawer::Closed;
use launched::Aside;
use quoting::QuoteAt;
use removal::Removal;
use runs::Watch;

pub use flottille_protocol::words::THE_CONVERSATION;

pub use flottille_protocol::words::{BASE_SAYS, EXCEPTION_SAYS, LEAVE_SAYS};

/// Width of the session page's right rail.
pub const RAIL: f32 = 290.;

/// The line of the digest among a bot's work, what it was given folded under it.
pub const BOTS_DIGEST: &str = crate::memory_given::OF_A_BOT;

/// The composer's chip while the root's prompt cache expired, and what it does (its tooltip).
pub const COMPACT_CHIP: &str = "Compact";

/// What a page says while its follow cannot start again though Flottille answers (#2143).
pub const BEHIND: &str = "This conversation may be behind, trying again";

pub struct SessionPage {
    shell: WeakEntity<Shell>,
    /// Its session's machine (`None`: this one), and the actions it asks that machine with:
    /// given when the page is made, never the machine shown when it asks (#1271).
    machine: Option<String>,
    asks: crate::actions::Actions,
    opened: Opened,
    /// What the session is about, as the daemon derives it: the Workspace section says its ticket.
    subject: Option<crate::model::Subject>,
    /// The last ticket or pull request it was about, which stays drawn while its line folds away.
    about: Option<About>,
    /// What it last held, said once it is free, which stays drawn while its line folds away.
    held: Option<String>,
    /// The last wait it had, which stays drawn while its line folds away.
    blocked_last: Option<crate::model::Blocked>,
    /// The sessions it leads, as its rail lists them, as it was last given them.
    led_lines: Vec<crate::leads::LedLine>,
    follow: Follow,
    layout: Layout,
    /// It waits on a person, at rest (`blocked`): the Workspace section says who, what and since
    /// when.
    blocked: Option<crate::model::Blocked>,
    /// The session's state, as the shell's tree draws it.
    status: Entity<Status>,
    /// The agent whose conversation is shown: the root, or a sub-agent read.
    shown: String,
    link: Option<SessionLink>,
    /// An agent the session launched on another machine than the page's, shown in the page as an
    /// agent of its own tree is (#1537): its conversation is read there, and Stop goes there.
    aside: Option<Aside>,
    /// The launches of other machines it showed, by their rows' keys.
    launches: HashMap<String, (Option<String>, Launch)>,
    tree: Vec<TreeAgent>,
    /// A bot's open tasks, the Tasks section of its rail (`docs/bots.md`, "Its rail").
    bot_tasks: Entity<crate::bot_tasks::TaskList>,
    /// What is coming for its agent, in its rail: a bot's, or a session's.
    coming: Entity<ComingList>,
    /// The dialogs of what is coming for a bot, over its page.
    coming_dialogs: Option<Entity<ComingDialogs>>,
    /// What it listens to, in its rail too.
    bot_listens: Entity<ListenList>,
    /// The providers as the daemon lists them, to name the model an agent runs on.
    providers: Providers,
    /// An agent was shown before the tree was read: `set_tree` checks that it is in it.
    unchecked: bool,
    /// One state per agent, read by its rail row and its line in the sub-agents list.
    statuses: HashMap<String, Entity<Status>>,
    /// One state per session or child this tree started on another machine, by its row's key.
    remote_statuses: RefCell<HashMap<String, Entity<Status>>>,
    /// The launches on other machines the lists were last built from: a change of them rebuilds
    /// the sub-agents lists, so that a child that goes folds away.
    remote_launched: Vec<crate::model::RemoteAgent>,
    conversation: Entity<ConversationView>,
    rail: Entity<SessionRail>,
    drawer: Entity<Drawer>,
    reply: Entity<Reply>,
    /// The asks that wait for the user, docked above the composer.
    ask_dock: Entity<crate::ask_dock::AskDock>,
    /// The conversation over it.
    talk: Entity<crate::ask_dock::Talk>,
    /// What the user wrote to the root while it worked, waiting under the conversation.
    queued: Entity<QueuedMessages>,
    /// The detail of one run, which follows its output.
    command_panel: Entity<CommandPanel>,
    /// The drawer the detail of a run slides in with.
    run_drawer: Entity<Drawer>,
    /// The command whose output the link reads, when its panel is open.
    watching: Option<String>,
    /// The launch of another machine of the tree whose link reads that output, by its row's
    /// key, for a run of its tree (#1907); none for the page's own link.
    watching_via: Option<String>,
    /// The run whose restart was refused since its task changed, and what the next one quotes.
    restart_read: Option<crate::runs::ChangedRestart>,
    /// The runs the page's own link read: the rail lists them with those of its launches on
    /// other machines.
    own_commands: Vec<CommandRow>,
    requests: HashMap<u64, Request>,
    /// The requests for a vault entry that wait for the user, those an agent of the session
    /// asked, the oldest first: their cards are in the rail's "Waiting for you".
    vault_asks: Vec<VaultAsk>,
    decisions: HashMap<u64, String>,
    /// The held launches this window allowed after sharing their files: how many it shared.
    shared: HashMap<RequestKey, usize>,
    /// What the live view of a browser tells the page comes with this token, which no new link
    /// changes (#1734).
    live_token: u64,
    /// The pieces of what the agent writes that wait for the window's next tick, with the token of
    /// their link, and what takes them then.
    pieces: Vec<(u64, SessionUpdate)>,
    written: Option<Task<()>>,
    /// The launches of other machines of its tree, by their row's key, whose requests it holds.
    watches: HashMap<String, Watch>,
    /// The browsers of the page's own machine its agents drive (#1691).
    own_browsers: Vec<crate::browsers::BrowserCard>,
    /// Those whose link is being made.
    opening_watches: HashSet<String>,
    /// How many pages of the shown agent's conversation are read, from its end.
    pages: usize,
    /// The shown agent's conversation was read by the current link.
    read: bool,
    /// How many times a conversation was read and its rows made again.
    histories: usize,
    /// The pictures sent to the shown agent, read back from the daemon by name, and the names
    /// asked for.
    pictures: HashMap<String, Arc<gpui_kit::Image>>,
    asked_pictures: HashSet<String>,
    /// What became of each note its agents took for the memory, by the note's id.
    memory_notes: HashMap<String, crate::memory::session::NoteOutcome>,
    /// The notes that ended for good, as the daemon keeps them, and those dropped while the page
    /// was open: a note dropped leaves no entry to read it from.
    memory_ended: HashMap<String, crate::memory::session::NoteOutcome>,
    memory_asked: u64,
    memory_started: bool,
    /// The picture of a bubble opened large.
    viewer: Entity<PictureViewer>,
    /// The pasted texts of the shown conversation opened so far, read back by the name of their
    /// file, and the one asked for that opens when it is read (#848).
    texts: HashMap<String, Arc<str>>,
    text_wanted: Option<String>,
    /// The pasted text of a message opened.
    text_viewer: Entity<TextViewer>,
    needs_you: bool,
    /// Whether something waits for the user in the rail's "Waiting for you".
    rail_waits: bool,
    /// The confirmation of ending the session is open.
    ending: bool,
    /// How many times a shell block of a message asked its machine something (#2140), and the
    /// blocks whose answer is waited for, by its number.
    lines_asked: u64,
    blocks_asking: HashMap<u64, WeakEntity<MarkdownPiece>>,
    /// The runs started from it whose end is still to be said, and the block of each.
    lines_started: HashMap<String, WeakEntity<MarkdownPiece>>,
    /// The led sessions that end with it, as the daemon read them when the confirmation opened.
    led: Vec<LedEnd>,
    /// What the daemon said when it refused to end the session.
    end_error: Option<SharedString>,
    /// What the header said last of who started or leads it, and the element id it said it in,
    /// kept while it fades out once the session is detached.
    by_said: (SharedString, &'static str),
    /// A resume was asked and not answered yet.
    resuming: bool,
    /// What the daemon said when it refused to resume the session.
    resume_error: Option<SharedString>,
    /// The page's follow broke and cannot start again while Flottille answers: its conversation
    /// may be behind, and why (#2143).
    behind: Option<SharedString>,
    /// What of the page could not be read, by the link that read it (#2217).
    unread: BTreeMap<Reader, session_link::Unread>,
    /// The user came by a dot that says something waits: its card is brought in sight once known.
    seeking: std::cell::Cell<bool>,
    /// The confirmation of a removal that would lose something, kept while it fades out.
    removal: Option<Removal>,
    removal_scroll: gpui_kit::ScrollHandle,
    /// The words of each request the user opened whole, by Show all.
    read_whole: HashMap<RequestKey, String>,
    /// A reload of the root's tools was asked and not answered yet.
    reloading: bool,
    /// It was opened by a switch to its machine: its sections enter, one after the other.
    arrived: bool,
    renders: usize,
    /// What its sections' entrances are kept by: the id it was made with, which a session that
    /// started in place of its stand-in keeps.
    key: String,
    /// A session being started: what stands in over the conversation until it shows the message.
    starting: Option<Entity<SessionStarting>>,
    _status: Subscription,
    _run_drawer: Subscription,
    _reply: Subscription,
    /// The composer of the session launched to last that is shown (#1696): the shell's, as on
    /// its own page. Kept once made, so that it folds away when the page shows another agent.
    launched_reply: Option<Entity<Reply>>,
    _launched_reply: Option<Subscription>,
    /// It is being asked of the shell.
    asking_reply: bool,
    /// The page is a bot's (`docs/bots.md`): its header is the bot's, and its rail the bot's work.
    bot: Option<BotHead>,
    /// The bot whose page it is over, when it is in the panel there (#2685).
    over: Option<SharedString>,
    /// It was chosen in the list of that bot's sessions, which its header leads back to (#2689).
    way_back: bool,
    /// The room the page has, as it was last laid out.
    sheet: Option<Size<Pixels>>,
    /// A bot's: where it works, and its work when it stands in a bubble, each under its button.
    bot_works: Option<Entity<Popover>>,
    bot_work: Option<Entity<Popover>>,
    /// The bubble of its work is to open, or to close.
    bubble_wanted: std::cell::Cell<Option<bool>>,
    /// The message a quote clicked was written in, until it is shown (#1933).
    quoted_wanted: Option<QuoteSource>,
    /// Where in the conversation's text a selection ended, and what it selected in which row (its
    /// event): Quote stands there until it is used or the selection goes. The passage is kept
    /// here, as a press on Quote clears the selection before its click arrives.
    quote_at: Option<QuoteAt>,
    quote_passage: Option<(u64, String)>,
    /// A press begun while Quote stood is still down: the press cleared the selection, but Quote
    /// stays until the press is released, so that a click on it held longer than its fade still
    /// lands (#2108).
    quote_held: bool,
}

/// Emitted when the user chooses the conversation of an agent of the session.
pub struct Chose(pub String);

impl EventEmitter<Chose> for SessionPage {}

impl SessionPage {
    /// The viewer of the pictures of the conversation, which a diagram also opens in.
    pub fn picture_viewer(&self) -> &Entity<PictureViewer> {
        &self.viewer
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        shell: WeakEntity<Shell>,
        opened: Opened,
        status: Entity<Status>,
        reply: Entity<Reply>,
        ask_dock: Entity<crate::ask_dock::AskDock>,
        follow: Follow,
        asked: (Option<String>, crate::actions::Actions),
        layout: Layout,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut page = Self::build(
            shell, opened, status, reply, ask_dock, follow, asked, layout, cx,
        );
        page.relink();
        page.sync_pending(cx);
        page
    }

    #[allow(clippy::too_many_arguments)]
    fn build(
        shell: WeakEntity<Shell>,
        opened: Opened,
        status: Entity<Status>,
        reply: Entity<Reply>,
        ask_dock: Entity<crate::ask_dock::AskDock>,
        follow: Follow,
        (machine, asks): (Option<String>, crate::actions::Actions),
        layout: Layout,
        cx: &mut Context<Self>,
    ) -> Self {
        let page = cx.entity().downgrade();
        let rail = cx.new(|cx| SessionRail::new(page.clone(), opened.id.clone(), &opened, cx));
        let command_panel = cx.new(|_| CommandPanel::new(page.clone()));
        let run_drawer = cx.new(|cx| Drawer::detail("run-drawer", command_panel.clone(), cx));
        // Escape, or a page left, closes the drawer: the output is read no more.
        let _run_drawer = cx.subscribe(&run_drawer, |this, _, _: &Closed, cx| {
            this.close_command(cx);
        });
        let drawer = cx.new(|_| Drawer::new("rail-drawer", Side::Right, px(RAIL), rail.clone()));
        let shown = opened.id.clone();
        ask_dock.update(cx, |dock, cx| dock.attach(page.clone(), cx));
        // What changes in the dock is its own to draw; what waits is the page's to say.
        cx.observe(&ask_dock, |_, dock, cx| {
            if dock.read(cx).is_stale() {
                cx.notify();
            }
        })
        .detach();
        reply.update(cx, |reply, _| reply.dock = ask_dock.downgrade());
        let project = opened.project.clone();
        let this = page.clone();
        let conversation = cx.new(|cx| {
            ConversationView::new(page, &shown, THE_CONVERSATION.into(), None, project, cx)
        });
        let _status = cx.observe(&status, |this, status, cx| {
            let needs_you = status.read(cx).state() == AgentState::NeedsYou;
            if this.needs_you != needs_you {
                this.needs_you = needs_you;
                cx.notify();
            }
        });
        let needs_you = status.read(cx).state() == AgentState::NeedsYou;
        // The toggle of a bot's closed rail says that something waits in it.
        let waiting = rail.read(cx).waiting.clone();
        cx.observe(&waiting, |this, waiting, cx| {
            let waits = waiting.read(cx).waits();
            if this.rail_waits != waits {
                this.rail_waits = waits;
                cx.notify();
            }
        })
        .detach();
        // A message sent, answered or recorded shows in the conversation, or under it.
        let _reply = cx.observe(&reply, |this, _, cx| this.sync_pending(cx));
        let says = crate::ask_dock::Says {
            conversation: conversation.clone(),
            starting: None,
            behind: None,
            unread: None,
            checks: None,
            column: Column::Session,
        };
        let talk = cx.new(|_| crate::ask_dock::Talk::new(this, ask_dock.clone(), says));
        let coming = rail.read(cx).dates.clone();
        // Its runs are its machine's, whichever is shown.
        let commands = rail.read(cx).commands.clone();
        commands.update(cx, |list, _| list.of_machine(machine.clone()));
        command_panel.update(cx, |panel, _| panel.of_machine(machine.clone()));
        let mut page = Self {
            shell: shell.clone(),
            machine,
            asks: asks.clone(),
            follow,
            layout,
            status,
            shown,
            link: None,
            aside: None,
            launches: HashMap::new(),
            tree: Vec::new(),
            bot_tasks: cx.new(|_| crate::bot_tasks::TaskList::new(shell.clone())),
            coming,
            coming_dialogs: None,
            bot_listens: {
                let page = cx.entity().downgrade();
                cx.new(|_| ListenList::new(page))
            },
            providers: Providers::default(),
            unchecked: false,
            statuses: HashMap::new(),
            remote_statuses: RefCell::new(HashMap::new()),
            remote_launched: Vec::new(),
            conversation,
            rail,
            drawer,
            reply,
            ask_dock,
            talk,
            queued: cx.new(|_| QueuedMessages::new(shell, opened.id.clone()).asking(asks.clone())),
            command_panel,
            run_drawer,
            watching: None,
            watching_via: None,
            restart_read: None,
            own_commands: Vec::new(),
            requests: HashMap::new(),
            vault_asks: Vec::new(),
            decisions: HashMap::new(),
            shared: HashMap::new(),
            live_token: session_link::new_token(),
            pieces: Vec::new(),
            written: None,
            watches: HashMap::new(),
            own_browsers: Vec::new(),
            opening_watches: HashSet::new(),
            pages: 1,
            read: false,
            histories: 0,
            pictures: HashMap::new(),
            asked_pictures: HashSet::new(),
            memory_notes: HashMap::new(),
            memory_ended: HashMap::new(),
            memory_asked: 0,
            memory_started: false,
            viewer: cx.new(|_| PictureViewer::new()),
            texts: HashMap::new(),
            text_wanted: None,
            text_viewer: cx.new(|_| TextViewer::new()),
            needs_you,
            rail_waits: false,
            ending: false,
            lines_asked: 0,
            blocks_asking: HashMap::new(),
            lines_started: HashMap::new(),
            led: Vec::new(),
            end_error: None,
            by_said: (SharedString::default(), "session-started-by"),
            resuming: false,
            resume_error: None,
            behind: None,
            unread: BTreeMap::new(),
            seeking: std::cell::Cell::new(false),
            removal: None,
            removal_scroll: gpui_kit::ScrollHandle::new(),
            read_whole: HashMap::new(),
            reloading: false,
            arrived: false,
            renders: 0,
            _status,
            _run_drawer,
            _reply,
            launched_reply: None,
            _launched_reply: None,
            asking_reply: false,
            bot: None,
            over: None,
            way_back: false,
            sheet: None,
            bot_works: None,
            bot_work: None,
            bubble_wanted: std::cell::Cell::new(None),
            quoted_wanted: None,
            quote_at: None,
            quote_passage: None,
            quote_held: false,
            opened,
            blocked: None,
            subject: None,
            about: None,
            held: None,
            blocked_last: None,
            key: String::new(),
            starting: None,
            led_lines: Vec::new(),
        };
        page.key = page.opened.id.clone();
        page
    }

    /// Another day began: what says when a usage limit resets says it again.
    pub(crate) fn new_day(&mut self, cx: &mut Context<Self>) {
        for reply in [Some(&self.reply), self.launched_reply.as_ref()] {
            let limit = reply.map(|reply| reply.read(cx).limit().clone());
            if let Some(limit) = limit {
                limit.update(cx, |limit, cx| limit.new_day(cx));
            }
        }
        if self.tree.iter().any(|agent| agent.quota.is_some()) {
            self.rail.update(cx, |_, cx| cx.notify());
        }
    }

    /// What the root's events say of its prompt cache: expired, the composer offers to compact
    /// before sending, until a turn starts or the agent is compacted.
    fn cache_news(&mut self, event: &flottille_protocol::Event, cx: &mut Context<Self>) {
        if event.data["agent"].as_str() != Some(self.opened.id.as_str()) {
            return;
        }
        let offered = match event.name.as_str() {
            "agent.cache_expired" => Some(event.data["compact"] != false),
            "agent.prompted" | "agent.compacted" | "agent.turn_ended" | "agent.ended"
            | "agent.failed" => None,
            _ => return,
        };
        self.reply
            .update(cx, |reply, cx| reply.offer_compact(offered, cx));
    }

    pub fn id(&self) -> &str {
        &self.opened.id
    }

    /// The name of the session's own agent for an accessibility client: the bot's, else its
    /// provider's.
    fn root_voice(&self) -> Option<String> {
        if let Some(bot) = self.bot_name() {
            return Some(bot.to_owned());
        }
        let provider = &self.root()?.provider;
        let known = self.providers.get(provider);
        Some(known.map_or_else(|| provider.clone(), |known| known.title.clone()))
    }

    pub fn project(&self) -> &str {
        &self.opened.project
    }

    pub fn place(&self) -> &Place {
        &self.opened.place
    }

    /// The model of the session's row, once it has one.
    pub fn set_status(&mut self, status: Entity<Status>, cx: &mut Context<Self>) {
        if self.status == status {
            return;
        }
        self._status = cx.observe(&status, |this, status, cx| {
            let needs_you = status.read(cx).state() == AgentState::NeedsYou;
            if this.needs_you != needs_you {
                this.needs_you = needs_you;
                cx.notify();
            }
        });
        self.needs_you = status.read(cx).state() == AgentState::NeedsYou;
        self.status = status;
        cx.notify();
    }

    /// The session's state, as the shell's tree draws it.
    pub fn status(&self) -> &Entity<Status> {
        &self.status
    }

    pub fn shown(&self) -> &str {
        &self.shown
    }

    /// The providers as the daemon lists them: the lines that say what the agents run on name
    /// each provider's default model by what they say.
    pub fn set_providers(&mut self, providers: &Providers, cx: &mut Context<Self>) {
        if self.providers == *providers {
            return;
        }
        self.providers = providers.clone();
        let options = self.reply.read(cx).options.clone();
        options.update(cx, |options, cx| options.set_providers(providers, cx));
        if !self.tree.is_empty() {
            self.set_tree(self.tree.clone(), cx);
        }
    }

    pub fn token(&self) -> Option<u64> {
        self.link.as_ref().map(SessionLink::token)
    }

    /// Whether what a link of `token` sends is the page's: its own link's, or the one that reads a
    /// launch of another machine it shows.
    pub fn takes(&self, token: u64) -> bool {
        self.watches.values().any(|w| w.link.token() == token)
            || self.token() == Some(token)
            || self.live_token == token
            || self
                .aside
                .as_ref()
                .is_some_and(|aside| aside.link.token() == token)
    }

    pub fn renders(&self) -> usize {
        self.renders
    }

    /// How many times a conversation was read and its rows made again.
    pub fn histories(&self) -> usize {
        self.histories
    }

    pub fn tree(&self) -> &[TreeAgent] {
        &self.tree
    }

    pub fn rail(&self) -> &Entity<SessionRail> {
        &self.rail
    }

    /// The rail's Runs section.
    pub fn commands(&self, cx: &gpui_kit::App) -> Entity<CommandList> {
        self.rail.read(cx).commands.clone()
    }

    /// The rail's Subscriptions section.
    pub fn subscriptions(&self, cx: &gpui_kit::App) -> Entity<SubscriptionList> {
        self.rail.read(cx).subscriptions.clone()
    }

    /// The rail's Browser section (#1691).
    pub fn browsers(&self, cx: &gpui_kit::App) -> Entity<BrowserList> {
        self.rail.read(cx).browsers.clone()
    }

    /// The rail's Write access section.
    pub fn leaves(&self, cx: &gpui_kit::App) -> Entity<LeaveList> {
        self.rail.read(cx).leaves.clone()
    }

    /// The rail's Exceptions section.
    pub fn exceptions(&self, cx: &gpui_kit::App) -> Entity<ExceptionList> {
        self.rail.read(cx).exceptions.clone()
    }

    /// The rail's "Waiting for you" section.
    pub(crate) fn shell(&self) -> WeakEntity<Shell> {
        self.shell.clone()
    }

    pub fn waiting(&self, cx: &gpui_kit::App) -> Entity<Waiting> {
        self.rail.read(cx).waiting.clone()
    }

    /// The panel that follows a command's output.
    pub fn command_panel(&self) -> &Entity<CommandPanel> {
        &self.command_panel
    }

    pub fn run_drawer(&self) -> &Entity<Drawer> {
        &self.run_drawer
    }

    pub fn drawer(&self) -> &Entity<Drawer> {
        &self.drawer
    }

    pub fn conversation(&self) -> &Entity<ConversationView> {
        &self.conversation
    }

    /// The composer; `None` while a sub-agent is read: nothing writes to it.
    /// The messages that wait for the root to finish its step.
    pub fn queued(&self) -> &Entity<QueuedMessages> {
        &self.queued
    }

    pub fn reply(&self) -> Option<&Entity<Reply>> {
        (self.shown == self.opened.id).then_some(&self.reply)
    }

    /// Whether the user is typing in the composer: nothing takes the focus from it.
    pub(crate) fn typing(&self, window: &Window, cx: &gpui_kit::App) -> bool {
        self.reply
            .read(cx)
            .field()
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
    }

    /// The state the page draws an agent of its tree with.
    pub fn state(&self, agent: &str, cx: &gpui_kit::App) -> Option<AgentState> {
        self.statuses.get(agent).map(|s| s.read(cx).state())
    }

    /// The agents ending the session would end: the root and the children of its tree that did
    /// not end.
    pub fn end_count(&self) -> usize {
        self.tree
            .iter()
            .filter(|a| !matches!(a.state.as_str(), "ended" | "failed"))
            .count()
    }

    /// The session's root, once the tree is read.
    fn root(&self) -> Option<&TreeAgent> {
        self.tree.iter().find(|a| a.parent.is_none())
    }

    /// Whom it waits on, as the daemon derives it now: the Workspace section's line unfolds,
    /// changes or folds away, and the Agents row takes the person.
    pub fn set_blocked(&mut self, blocked: Option<crate::model::Blocked>, cx: &mut Context<Self>) {
        if self.blocked != blocked {
            if blocked.is_some() {
                self.blocked_last = blocked.clone();
            }
            self.blocked = blocked;
            self.show_states(cx);
            cx.notify();
        }
    }

    /// The Workspace section's facts, as the daemon says them now.
    pub fn set_place(&mut self, place: Option<PlaceFacts>, cx: &mut Context<Self>) {
        self.rail.update(cx, |rail, cx| rail.set_place(place, cx));
    }

    /// The Agents row of the root is the person while the session waits on someone else.
    fn state_shown(&self, agent: &TreeAgent) -> AgentState {
        match state_of(agent) {
            AgentState::Waiting if agent.parent.is_none() && self.blocked.is_some() => {
                AgentState::Blocked
            }
            state => state,
        }
    }

    /// Draws each agent of the tree in the state it is shown with.
    fn show_states(&mut self, cx: &mut Context<Self>) {
        let tree = self.tree.clone();
        for agent in &tree {
            let state = self.state_shown(agent);
            if let Some(status) = self.statuses.get(&agent.id)
                && status.read(cx).state() != state
            {
                status.update(cx, |status, cx| status.set(state, cx));
            }
        }
    }

    /// The wait it has now, and the last one it had.
    fn wait_now(&self) -> (Option<crate::model::Blocked>, Option<crate::model::Blocked>) {
        (self.blocked.clone(), self.blocked_last.clone())
    }

    pub fn blocked(&self) -> Option<&crate::model::Blocked> {
        self.blocked.as_ref()
    }

    /// What the header says.
    pub fn header(&self) -> &str {
        &self.opened.header
    }

    pub fn set_layout(&mut self, layout: Layout, cx: &mut Context<Self>) {
        if self.layout != layout {
            self.layout = layout;
            if layout == Layout::Wide {
                self.drawer.update(cx, |drawer, cx| drawer.close(cx));
            }
            cx.notify();
        }
    }

    /// Opens the place in the user's editor, with the system's default handler.
    pub fn open_in_editor(&self) {
        if let Some(folder) = &self.opened.folder {
            (self.follow.opener)(folder);
        }
    }

    /// Opens a link (a pull request, a ticket) with the system's default handler.
    pub fn open_link(&self, url: &str) {
        (self.follow.opener)(std::path::Path::new(url));
    }

    /// Asks the daemon, off the UI thread.
    fn perform(&self, command: Command, _: &mut Context<Self>) {
        self.asks.send(command);
    }

    /// The machine of its session, `None` for this one.
    pub fn machine(&self) -> Option<&str> {
        self.machine.as_deref()
    }

    /// The machine (`None`: this one) the request `key` was asked on, where it is answered.
    pub fn machine_of(&self, key: &RequestKey) -> Option<String> {
        match &key.origin {
            Origin::Page => self.machine.clone(),
            Origin::Machine(machine) => machine.clone(),
        }
    }

    fn has_children(&self) -> bool {
        self.tree
            .iter()
            .any(|a| a.parent.as_deref() == Some(&self.shown))
    }

    /// What the root does, for the line above the composer: read from its conversation, which is
    /// the shown one only while the root is shown.
    fn note_activity(&self, cx: &mut Context<Self>) {
        if self.shown != self.opened.id {
            return;
        }
        let activity = self.conversation.read(cx).model.activity();
        self.reply
            .update(cx, |reply, cx| reply.set_activity(Some(activity), cx));
    }
}

impl SessionPage {
    /// The title in the header: a click on it renames the session.
    fn header_title(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = palette(cx);
        // Another machine's session is known in the window by its row.
        let id = match &self.machine {
            Some(machine) => crate::model::elsewhere_id(machine, &self.opened.id),
            None => self.opened.id.clone(),
        };
        let shell = self.shell.clone();
        let title = SharedString::from(self.opened.header.clone());
        // The row's words, which fade in over the ones before: another session's, a rename, a new
        // ticket.
        let fading = gpui_design_system::changed(&"session-title".into(), &title, window, cx);
        let words = tipped_when_cut(
            div()
                .id("session-title")
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_heading()
                .opacity(fading)
                .reads(title.clone())
                .child(title.clone()),
            title,
            window,
            cx,
        );
        pressable(
            div()
                .id("session-rename")
                .min_w_0()
                .cursor_pointer()
                .aria_label("Rename the session")
                .child(words)
                .presses(move |_, window, cx| {
                    shell
                        .update(cx, |shell, cx| shell.rename_of(&id, window, cx))
                        .ok();
                }),
            move |title, hover, press| title.text_color(mix(p.text, p.mute, hover.max(press))),
        )
    }
}

impl Render for SessionPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        crate::timings::built::<Self>(cx);
        // The selection Quote stood by went (a click elsewhere, a copy that cleared it): so does
        // Quote, once the press that cleared it is released.
        if self.quote_at.is_some() && !self.quote_held && !TextSelection::has_selection(window, cx)
        {
            self.quote_at = None;
            self.conversation.update(cx, |_, cx| cx.notify());
        }
        if !self.memory_started {
            self.memory_started = true;
            let this = cx.entity().downgrade();
            cx.defer(move |cx| {
                this.update(cx, |page, cx| page.read_memory(cx)).ok();
            });
        }
        let launched = cx
            .try_global::<crate::model::RemoteAgents>()
            .map(|launched| launched.0.clone())
            .unwrap_or_default();
        if self.remote_launched != launched {
            self.remote_launched = launched;
            self.refresh_conversation(cx);
            // A launch's machine that goes off or comes back: its runs say so.
            self.sync_run_names(cx);
        }
        self.ask_launched_reply(window, cx);
        self.sync_watches(window, cx);
        let asks = self.asks(cx);
        if let Some(given) = self.given_answers(&asks, cx) {
            let dock = self.ask_dock.downgrade();
            self.queued
                .update(cx, |queued, cx| queued.set_answers(given, dock, cx));
            self.say_what_waits(cx);
        }
        let p = palette(cx);
        let narrow = self.layout == Layout::Narrow;
        self.sync_bubble(window, cx);
        let column = self.column();
        // Narrower than the composer by a step on each side: it stands on it, apart.
        let beside = match (column, narrow) {
            (Column::Bot { .. }, true) => space::SM,
            (_, true) => space::XL,
            (Column::Bot { .. }, false) => space::XXL,
            (_, false) => space::XXXL,
        };
        self.ask_dock
            .update(cx, |dock, cx| dock.sync(asks, beside, window, cx));
        let says = self.says();
        if *self.talk.read(cx).says() != says {
            self.talk.update(cx, |talk, cx| talk.set(says, cx));
        }
        let wide = self.layout == Layout::Wide;
        let drawer = self.drawer.clone();
        let place = self.opened.place.clone();
        // The machine the session runs on, when the user has several: `[icon] server / main`.
        let machine = self.shell.upgrade().and_then(|shell| {
            shell
                .read(cx)
                .machines()
                .read(cx)
                .machines()
                .and_then(|read| crate::machines::front_choice(read, self.machine.as_deref()))
        });
        let header = div()
            .id("session-header")
            .flex_none()
            .map(|d| match (&self.over, narrow) {
                (Some(_), true) => d.h(design::HEADER).pl(space::LG).pr(step::WIDE),
                (Some(_), false) => d.h(design::HEADER).pl(space::XXL).pr(step::WIDE),
                (None, true) => d.h(px(44.)).pl(space::MD).pr(space::MD),
                (None, false) => d.h(px(44.)).pl(space::XL).pr(space::MD),
            })
            .flex()
            .items_center()
            .gap(space::MD)
            // In its panel no rule is under it, as under a bot's.
            .when(self.over.is_none(), |d| d.border_b_1().border_color(p.line))
            .children(self.way_back(window, cx))
            .children(self.over_bot(cx))
            .child(self.header_title(window, cx))
            .children(machine.map(|machine| {
                enter(
                    "session-machine-enter",
                    0,
                    div()
                        .id("session-machine")
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(space::SM)
                        .text_color(p.faint)
                        .reads(SharedString::from(machine.title.clone()))
                        .child(crate::machines::mark(
                            "session-machine-mark",
                            &machine.icon,
                            &machine.colour,
                            13.,
                            window,
                            cx,
                        ))
                        .child(
                            div()
                                .mono_code()
                                .text_color(p.mute)
                                .child(SharedString::from(machine.title)),
                        )
                        .child(div().mono_code().child("/"))
                        .test_support(),
                )
            }))
            .child(
                div()
                    .id("session-place")
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .text_color(p.faint)
                    .reads(SharedString::from(place_name(&place).to_owned()))
                    .child(
                        icon(match place {
                            None => Icon::Folder,
                            Some(_) => Icon::Branch,
                        })
                        .size(px(12.))
                        .text_color(p.faint),
                    )
                    .child(
                        div()
                            .mono_code()
                            .child(SharedString::from(place_name(&place).to_owned())),
                    )
                    .test_support(),
            )
            .child(self.by_line(window, cx))
            .child(self.launched_by(cx))
            .child(div().flex_1())
            .children(self.end_error.clone().map(|error| {
                div()
                    .id("session-end-error")
                    .text_detail()
                    .text_color(p.fail)
                    .child(error)
                    .test_support()
            }))
            .when(!wide, |d| {
                let mut agents = Button::icon("open-rail", Icon::PanelRight, "Session details")
                    .on_click(move |_, _, cx| {
                        crate::timings::opened("panel", cx);
                        drawer.update(cx, |d, cx| d.open(cx))
                    });
                if self.needs_you {
                    agents = agents.badge(Badge::alert());
                }
                d.child(agents)
            })
            .children(self.close_panel())
            .test_support();
        // A bot's work opens and closes where it stands on its page, remembered for the bot
        // (#2124). Until the window read what the daemon keeps, and the page was laid out, it is
        // not drawn: its first value is then the one kept, with nothing that closes before the
        // user's eyes.
        let work = self
            .bot
            .is_some()
            .then(|| self.work_place().zip(self.bot_rail_open(cx)))
            .flatten();
        // A bot's page says its name, where it works, its work and its ⋯: nothing more.
        let header = match self.bot.clone() {
            Some(head) => div()
                .id("session-header")
                .flex_none()
                .h(design::HEADER)
                .pl(if narrow { space::LG } else { space::XXL })
                .pr(step::WIDE)
                .flex()
                .items_center()
                .child(crate::bots::header(
                    &head.bot,
                    head.home.as_ref(),
                    self.bot_works.clone().map(IntoElement::into_any_element),
                    self.bot_work.clone().map(IntoElement::into_any_element),
                    head.menu,
                    window,
                    cx,
                ))
                .test_support(),
            None => header,
        };
        let root = self.shown == self.opened.id;
        // The session launched to last shown, once its composer is made.
        let launched_reply = self.lasting_shown().filter(|(_, agent, _)| {
            self.launched_reply
                .as_ref()
                .is_some_and(|reply| reply.read(cx).session() == agent)
        });
        let older =
            older_tools(self.root().filter(|_| root && self.bot.is_none())).map(SharedString::from);
        let after_turn = (root && self.reloads_after_turn()).then_some(RELOADS_AFTER_TURN.into());
        let reloader = cx.entity().downgrade();
        let reloading = self.reloading;
        // The bot's living face, beside its field whatever stands over it.
        let face = self.bot.clone().map(|head| {
            crate::bots::beside_field(&head.bot, head.picture, head.waiting, column, window, cx)
        });
        let machines = self.shell.clone();
        let dock = column
            .frame(window)
            .when(narrow && self.bot.is_none(), |d| d.px(space::MD))
            .relative()
            .children(face)
            // Built on every frame: the line unfolds when the session falls behind its role's
            // tools and folds away once it lists them again or restarts.
            .child(presence_of(
                "session-older-tools-line",
                older,
                move |said| {
                    div()
                        .flex()
                        .items_center()
                        .gap(space::MD)
                        .pb(space::SM)
                        .child(
                            div()
                                .id("session-older-tools")
                                .flex_1()
                                .min_w_0()
                                .text_detail()
                                .text_color(p.faint)
                                .reads(said.clone())
                                .child(said)
                                .test_support(),
                        )
                        .child(
                            Button::secondary("session-reload-tools", RELOAD_TOOLS)
                                .disabled(reloading)
                                .on_click(move |_, _, cx| {
                                    reloader.update(cx, |page, cx| page.reload_tools(cx)).ok();
                                }),
                        )
                        .into_any_element()
                },
            ))
            // A led session: the user's messages reach it, not its pilot. It folds away once the
            // user detached it.
            .child(presence_of(
                "session-led-note-line",
                (self.opened.led_by.is_some() && root || launched_reply.is_some())
                    .then(|| LED_NOTE.into()),
                move |said| {
                    div()
                        .id("session-led-note")
                        .pb(space::SM)
                        .text_detail()
                        .text_color(p.faint)
                        .reads(said.clone())
                        .child(said)
                        .test_support()
                        .into_any_element()
                },
            ))
            // A bot whose machine is off: said over its composer while it is, folding away once
            // it is back.
            .child(presence_of(
                "bot-off-line",
                self.bot.as_ref().and_then(|head| {
                    let machine = head.bot.machine.as_deref()?;
                    (head.bot.state == "offline").then(|| {
                        say!("bot_page.off.title", machine = machine, bot = head.bot.name).into()
                    })
                }),
                move |said| crate::bots::off_card(said, machines, p),
            ))
            // While a reload waits for the turn to end; it folds away once it ended.
            .child(presence_of(
                "session-reload-after-turn-line",
                after_turn,
                move |said| {
                    div()
                        .id("session-reload-after-turn")
                        .pb(space::SM)
                        .text_detail()
                        .text_color(p.faint)
                        .reads(said.clone())
                        .child(said)
                        .test_support()
                        .into_any_element()
                },
            ))
            .map(|d| match (root, self.ended_line()) {
                (true, None) if self.opened.child_of.is_some() => d.child(self.read_only(cx)),
                (true, None) => d.child(self.queued.clone()).child(self.reply.clone()),
                (true, Some(ended)) => d.child(self.ended_bar(ended, cx)),
                (false, _) => d.child(self.read_only(cx)),
            })
            // A session launched to last takes the user's messages, as on its own page: its
            // composer unfolds under the bar, and folds away with it.
            // From one launched session to another, the composer cross-fades to the new one's.
            .children(self.launched_reply.clone().map(|reply| {
                let whose = reply.read(cx).session().to_owned();
                presence(
                    "session-launched-reply",
                    launched_reply.is_some(),
                    div().pt(space::SM).child(changing(
                        "session-launched-reply-whose",
                        whose,
                        move |_| reply.into_any_element(),
                    )),
                )
            }));
        // Outside the column, whose foot the face stands on.
        let dock = div()
            .w_full()
            .flex_none()
            .pb(match (column, narrow) {
                (Column::Bot { .. }, _) => space::LG,
                (_, true) => space::MD,
                (_, false) => space::XL,
            })
            .child(column.set(dock));
        // A bot's header goes over its work too: the page lays it out.
        let (over_all, header) = match self.bot.is_some() {
            true => (Some(self.section(0, header)), None),
            false => (None, Some(self.section(0, header))),
        };
        let talk = div()
            .id("session-column")
            .flex_1()
            .min_w_0()
            .h_full()
            .relative()
            .flex()
            .flex_col()
            .children(header)
            .child(div().flex_1().min_h_0().child(self.talk.clone()))
            .child(self.section(1, dock))
            .test_support();
        let under = match (self.bot.is_some(), work) {
            (true, work) => self.with_work(talk, work, window, cx),
            (false, _) => div()
                .size_full()
                .flex()
                .child(talk)
                .when(wide, |d| {
                    d.child(
                        div()
                            .id("session-rail")
                            .flex_none()
                            .w(px(RAIL))
                            .h_full()
                            .bg(p.side)
                            .border_l_1()
                            .border_color(p.line)
                            .child(self.rail.clone())
                            .test_support(),
                    )
                })
                .into_any_element(),
        };
        div()
            .id("session-page")
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .children(over_all)
            .child(div().flex_1().min_h_0().w_full().child(under))
            .when(!wide && self.bot.is_none(), |d| {
                d.child(self.drawer.clone())
            })
            .child(self.run_drawer.clone())
            .child(self.end_modal(cx))
            .children(self.coming_dialogs.clone())
            // Under the viewer Show all opens.
            .children(self.removal_dialog(cx))
            .child(self.viewer.clone())
            .child(self.text_viewer.clone())
            .test_support()
    }
}

#[cfg(test)]
mod tests;
