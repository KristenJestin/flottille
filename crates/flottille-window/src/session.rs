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

use crate::a11y::{LastTold, Told as _, article};
use crate::glyphs;
use crate::state::{AgentState, Pill, StateIcon, Status};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::f32::consts::FRAC_PI_2;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_design_system::card::Block as CardBlock;
use gpui_design_system::color::mix;
use gpui_design_system::motion::{HOVER, Motion, PANEL};
use gpui_design_system::typography::BODY;
use gpui_design_system::{
    Badge, Button, Card, Disclosure, Drawer, Icon, Item, ListRow, Listing, Menu, Modal, Palette,
    Piece, PulsingLabel, Side, Skeleton, Tie, TieAt, Toast, TokenEvent, TokenField, TokenText,
    Type, awaiting, changed, changing, enter, fade, fold_frame, follow_theme, growing, hoverable,
    icon, palette, path_line, presence, presence_of, section_label, selectable, space, text_input,
    text_region, tint, tipped, tipped_when_cut, toast, toggle_id, tree_through, tree_tie_at,
    turning, with_menu,
};
use gpui_kit::base::input::{
    Escape, Input, InputEvent, InputState, MoveDown, MoveUp, TextareaState,
};
use gpui_kit::base::text::{TextView, TextViewState, TextViewStyle};
use gpui_kit::base::{ElementExt as _, TextSelection, TextSelectionScopeId};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, AvailableSpace, Bounds, Context, Div, ElementId, Entity,
    EventEmitter, FocusHandle, Focusable as _, FollowMode, ImageCacheError, ImageSource,
    InteractiveElement, IntoElement, ListAlignment, ListOffset, ListState, MouseButton,
    ParentElement, Pixels, Render, Role, ScrollHandle, SharedString, SharedUri, Stateful,
    StatefulInteractiveElement, Styled, StyledImage as _, Subscription, Task, TestSupportExt as _,
    Transformation, WeakEntity, Window, canvas, div, list, point, px, radians,
};

use crate::actions::{
    Answer, AttachedFile, Command, ListenAct, Pasted, Picture, RepositoryStatus, RunAct, RunAnswer,
    RunFrom,
};
use crate::attachments::{Attachments, STILL_SCALING};
use crate::browsers::{BrowserCard, BrowserList};
use crate::clock;
use crate::commands::{CommandInfo, spaced};
use crate::conversation::{
    Activity, Block, COMPACTED_KIND, COMPACTION_FAILED_KIND, Call, CallState, Change,
    ConnectionReview, Conversation, DiffLine, Ending, MEMORY_KIND, MemoryCall, ROUTINE_KIND,
    STARTED_SESSION_KIND, Summary, TIME_LOGGING_KIND, USER, VaultAsk, WAKE_KIND, WOKEN_BY_KIND,
    is_hidden,
};
use crate::document_page::DocumentPage;
use crate::documents::{DocumentList, Showing};
use crate::end_led::{self, LedEnd};
use crate::exceptions::ExceptionList;
use crate::inline_pictures::Pictures;
use crate::kept::{Draft, DraftKey, Keeping, Written};
use crate::leaves::LeaveList;
use crate::link::{Connect, Updates};
use crate::links_card::{LinksCard, Open};
use crate::listens::ListenList;
use crate::loading::{CONVERSATION_AFTER, ConversationLoading, Opening, SessionStarting, Start};
use crate::mode::ModeSwitch;
use crate::model::Place;
use crate::open::Opener;
use crate::picture_viewer::PictureViewer;
use crate::project::removal_refused;
use crate::project_settings::Reveal as ProjectReveal;
use crate::providers::Providers;
use crate::queued::QueuedMessages;
use crate::runs::{
    self, CommandList, CommandPanel, CommandRow, EndedFold, rail_fold, rail_section,
};
use crate::session_link::{
    self, ForgeFacts, PlaceFacts, PullRequest, Quota, RepositoryFacts, Request, SessionLink,
    SessionUpdate, TicketFacts, TreeAgent, Where,
};
use crate::session_options::{Runs, SessionOptions};
use crate::shell::{Layout, Selection, Shell, now_ms};
use crate::subscriptions::SubscriptionList;
use crate::text_viewer::TextViewer;
use crate::to_end::ToEnd;
use crate::tree::place_name;
use crate::waiting::Waiting;
use flottille_protocol::QuoteSource;
use flottille_protocol::quote::FromDocument;
use flottille_protocol::words::{
    READ_ONCE_TIDIED, TIDIES_MEMORY, forwarded, judged, sentences, source as source_line,
};
use gpui_design_system::drawer::Closed;

/// Width of the session page's right rail.
pub const RAIL: f32 = 290.;

pub use flottille_protocol::words::THE_CONVERSATION;

/// What the confirmation of ending a session says: how many agents end.
pub fn end_sentence(count: usize) -> String {
    match count {
        0 | 1 => format!("This ends {THE_CONVERSATION}. Its workspace stays."),
        n => format!(
            "This ends {n} agents: {THE_CONVERSATION} and its {} sub-agent{}. Workspaces stay.",
            n - 1,
            if n == 2 { "" } else { "s" }
        ),
    }
}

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

/// What the page says over its composer while the user's corrections of its documents wait to be
/// read.
pub fn corrections_read(bot: Option<&str>, count: usize) -> SharedString {
    let what = match count {
        1 => "correction".to_owned(),
        count => format!("{count} corrections"),
    };
    let who = bot.unwrap_or("The agent");
    format!("{who} reads your {what} with your next message.").into()
}

pub const SEND: &str = "Send";
/// The line of the digest among a bot's work, what it was given folded under it.
pub const BOTS_DIGEST: &str = crate::memory_given::OF_A_BOT;
/// The link under it, to the bot's Memory.
pub const OPEN_ITS_MEMORY: &str = "Open its memory";
/// What the chip that resumes the session at its quota's reset does (its tooltip).
const QUOTA_HINT: &str = "Its quota is spent: at the reset, Flottille tells it to continue where it stopped. Only this session; Settings, Agents holds the default.";
/// The composer's chip while the root's prompt cache expired, and what it does (its tooltip).
pub const COMPACT_CHIP: &str = "Compact";

/// What a session is about, as the Workspace section says it: a ticket or a pull request.
#[derive(Clone, Debug, PartialEq)]
struct About {
    /// A pull request (`#12`); else a ticket.
    pull: bool,
    key: SharedString,
    /// The repository of a pull request, its path in the project, when the daemon says it.
    repository: Option<String>,
    title: Option<String>,
    url: Option<String>,
    /// Where it comes from, in a few words: the line's tooltip.
    from: String,
}

/// Whether the pull request `number` of `repository` is the one a wait names (`repository` none:
/// the daemon did not say it, the number alone tells): #12 of another repository is not.
fn is_that_pull(on: Option<&str>, number: u64, repository: Option<&str>, other: u64) -> bool {
    number == other && on.is_none_or(|on| repository.is_none_or(|repository| repository == on))
}

/// Whether two keys say the same ticket, however they are spelt: `#5` and `5`, `abc-1` and `ABC-1`.
fn same_ticket(a: &str, b: &str) -> bool {
    let plain = |key: &str| key.trim().trim_start_matches('#').to_uppercase();
    plain(a) == plain(b)
}

/// The number of a pull request's key (`#12`).
fn pull_number(key: &str) -> Option<u64> {
    key.trim().trim_start_matches('#').parse().ok()
}

/// What a subject is about, as the Workspace section says it; none when it is free.
fn about_of(subject: &crate::model::Subject) -> Option<About> {
    let pull = match subject.kind.as_str() {
        "ticket" => false,
        "pull_request" => true,
        _ => return None,
    };
    let key = subject.key.clone()?;
    // A pull request's page is the one its subject carries beside it.
    let url = subject.url.clone().or_else(|| {
        subject
            .pull
            .as_ref()
            .filter(|_| pull)
            .map(|pull| pull.url.clone())
            .filter(|url| !url.is_empty())
    });
    Some(About {
        pull,
        key: SharedString::from(key),
        repository: subject
            .pull
            .as_ref()
            .filter(|_| pull)
            .map(|pull| pull.repository.clone())
            .filter(|repository| !repository.is_empty()),
        title: subject.title.clone(),
        url,
        from: subject.from.clone(),
    })
}

/// What the Workspace section says of a session's subject now, and what it said last (a line
/// stays drawn while it folds away).
#[derive(Default)]
struct AboutNow {
    /// It is about a ticket or a pull request now.
    present: bool,
    about: Option<About>,
    /// It is free and says what it last held now.
    held_present: bool,
    held: Option<String>,
}

/// The key of the ticket a subject is about, said in the Workspace section; none for another kind.
fn ticket_key(subject: &crate::model::Subject) -> Option<SharedString> {
    subject
        .key
        .clone()
        .filter(|_| subject.kind == "ticket")
        .map(SharedString::from)
}
/// The same for `Resume at 13:00`.
const QUOTA_CHIP_WIDTH: f32 = 136.;
/// What a chip takes once it gave its words up for its icon (12 px each side and the icon).
const ICON_CHIP_WIDTH: f32 = 38.;
/// The toolbar's width under which the optional chips give their words up for their icons. The
/// pickers, the mode, Compact, Attach, the `Resume at …` chip and Send need about 720 px: the
/// limit holds for the chips whether or not the `Resume at …` chip shows, so that its coming moves
/// no control (a 1280 px window's toolbar is 628 px).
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

/// Why the confirmation of a removal is not answered yet.
const REMOVAL_REWORDED: &str = "The request says something else now: read it before you answer.";
const REMOVAL_EMPTY: &str = "It says nothing it would lose: answer its card.";
const REMOVAL_UNREAD: &str = "Not all of it is here: open the rest first.";
/// What a page says while its follow cannot start again though Flottille answers (#2143).
pub const BEHIND: &str = "This conversation may be behind, trying again";
/// What a message the daemon refused says before its reason.
pub const NOT_SENT_LINE: &str = "Not sent";
/// The button of a refused message that sends it again.
pub const RETRY: &str = "Retry";
/// Why a message the daemon took is not sent after all: the agent failed, or ended, first.
pub const AGENT_FAILED: &str = "the agent failed before it read it";
/// What the step of a compaction says while it runs, and when its agent ended before it did.
const COMPACTING: &str = "Compacting the conversation";
const COMPACTION_STOPPED: &str = "Compaction interrupted";
pub const AGENT_ENDED: &str = "the session ended before the agent read it";
pub const NEVER_READ: &str = "the agent ended before it read it";
pub const NOT_INTERRUPTED: &str = "The turn was not interrupted";
/// The state an agent of the tree is drawn with, from what the daemon says of it: only a root can
/// need the user; a child waiting on its parent is waiting, in the colour of what waits outside.
pub fn state_of(agent: &TreeAgent) -> AgentState {
    match agent.state.as_str() {
        "failed" => AgentState::Failed,
        "ended" if agent.state_reason.as_deref() == Some("it reported") => AgentState::Completed,
        "ended" => AgentState::Stopped,
        // A lasting launch is its launcher's child in the tree, and a root of its own: what it
        // needs of the user is said (#1537).
        _ if (agent.parent.is_none() || agent.lasting) && agent.needs_user => AgentState::NeedsYou,
        // Not idle, nor waiting for what happens outside: it works on its conversation.
        _ if agent.compacting => AgentState::Running,
        _ if agent.parent.is_some() && agent.waiting_on.as_deref() == Some("parent") => {
            AgentState::Waiting
        }
        // A lasting launch waits on its launcher's answer as a child waits on its parent's.
        _ if agent.lasting && agent.waiting_on.as_deref() == Some("pilot") => AgentState::Waiting,
        // Between turns, for what happens outside: a pull request's checks, a review.
        _ if agent.waiting_on.as_deref() == Some("subscription") => AgentState::Waiting,
        // Between turns, for its quota's reset.
        "idle" if agent.quota.is_some() => AgentState::Waiting,
        "starting" | "working" => AgentState::Running,
        _ => AgentState::Idle,
    }
}

/// How a session waiting for its quota's reset says its state: `Out of quota, resets at 13:00`,
/// the reset in the machine's local time, its whole date when it is not today (`resets on 27 Dec
/// 2026, 13:00`), or `Out of quota` when it is unknown.
pub fn out_of_quota(reset_at: Option<u64>) -> String {
    match reset_at.and_then(resets) {
        Some(when) => format!("Out of quota, resets {when}"),
        None => "Out of quota".to_owned(),
    }
}

/// The same on a row's second line, in lower case: `out of quota until 13:00`, or `out of quota`.
pub fn out_of_quota_line(reset_at: Option<u64>) -> String {
    match reset_at.and_then(resets) {
        Some(when) => {
            let when = when.split_once(' ').map_or(when.as_str(), |(_, when)| when);
            format!("out of quota until {when}")
        }
        None => "out of quota".to_owned(),
    }
}

fn resets(at: u64) -> Option<String> {
    flottille_core::provider::reset_said(at, crate::shell::now_ms())
}

/// The composer's switch while the session waits for a known reset: `Resume at 13:00`.
pub fn resume_at(reset_at: u64) -> String {
    format!("Resume at {}", clock(reset_at))
}

/// How the page names an agent: its role for the root, its task's title for a child.
pub fn name_of(agent: &TreeAgent) -> String {
    match (&agent.parent, &agent.title) {
        (None, _) => match agent.role.as_str() {
            "" => "root".into(),
            role => role.to_owned(),
        },
        (Some(_), Some(title)) if !title.trim().is_empty() => title.clone(),
        (Some(_), _) => format!("agent {}", agent.id),
    }
}

/// A duration as the page says it: `0.4s`, `38s`, `4m`.
pub fn seconds(ms: u64) -> String {
    match ms {
        0..10_000 => format!("{:.1}s", ms as f64 / 1000.0),
        10_000..120_000 => format!("{}s", ms / 1000),
        _ => format!("{}m", ms / 60_000),
    }
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// When a message was said, in the machine's local time: `31 Oct 2026, 14:05`.
pub fn said_at(ms: u64) -> String {
    said_at_offset(ms, local_offset(ms))
}

/// The time of day of `ms` on the machine's clock: `10:42`.
pub fn clock(ms: u64) -> String {
    let said = said_at(ms);
    said.rsplit(", ").next().unwrap_or(&said).to_owned()
}

/// [`said_at`] at `offset` seconds east of UTC.
pub fn said_at_offset(ms: u64, offset: i64) -> String {
    let seconds = (ms / 1000) as i64 + offset;
    let (days, time) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // The civil date of a count of days since 1970 (Howard Hinnant's `civil_from_days`).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{day} {} {year}, {:02}:{:02}",
        MONTHS[(month - 1) as usize],
        time / 3600,
        time % 3600 / 60
    )
}

/// What the Workspace section's line of a session blocked by someone else says: `Waits for Maya ·
/// since 14:02`, the day said too when it is not today.
pub fn blocked_line(blocked: &crate::model::Blocked, what: bool) -> String {
    let since = since_at_offset(blocked.since, now_ms(), local_offset(blocked.since));
    match what {
        true => format!(
            "Waits for {}: {} · since {since}",
            blocked.who(),
            blocked.why
        ),
        false => format!("Waits for {} · since {since}", blocked.who()),
    }
}

/// The line's tooltip: it needs nothing of the user.
pub fn blocked_tip(blocked: &crate::model::Blocked) -> String {
    let answers = match blocked.by.len() {
        1 => format!("{} answers", blocked.who()),
        _ => "they answer".to_owned(),
    };
    format!("It comes back by itself when {answers}.")
}

/// When `ms` was, as a wait says it at `now`, `offset` seconds east of UTC: its time of day
/// when it is the same day, else its date too (`31 Oct 2026, 14:05`).
pub fn since_at_offset(ms: u64, now: u64, offset: i64) -> String {
    let said = said_at_offset(ms, offset);
    let today = said_at_offset(now, offset);
    let day = |at: &str| at.rsplit_once(", ").map(|(day, _)| day.to_owned());
    match day(&said) == day(&today) {
        true => said.rsplit(", ").next().unwrap_or(&said).to_owned(),
        false => said,
    }
}

/// How far east of UTC the machine's clock was at `ms`, in seconds.
pub(crate) fn local_offset(ms: u64) -> i64 {
    let time = (ms / 1000) as libc::time_t;
    // SAFETY: `localtime_r` writes only into `tm`, which outlives the call; a zeroed `tm` is a
    // valid one.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    match unsafe { libc::localtime_r(&time, &mut tm) }.is_null() {
        true => 0,
        false => tm.tm_gmtoff,
    }
}

/// What the page needs of the shell to follow a session.
#[derive(Clone)]
pub struct Follow {
    pub connect: Connect,
    pub updates: Updates,
    pub opener: Opener,
    /// What shows a file in its folder, selected, rather than open it: a program an agent showed.
    pub reveal: Opener,
    /// For a page of another machine: where its sessions' ghosts are read, at once and while
    /// that machine is off (`docs/remote.md`, "Machines are one").
    pub ghost: Option<crate::session_link::Ghosted>,
    /// What the window's own link heard of this machine: a page's link that stays behind it
    /// starts again from its last event (#2143).
    pub heard: Option<Arc<crate::link::Seen>>,
}

/// What the shell knows of the session when it opens it.
#[derive(Clone, Debug, PartialEq)]
pub struct Opened {
    /// The root agent.
    pub id: String,
    pub title: String,
    /// What the header says: the sidebar row's first line, by its rule (#1661).
    pub header: String,
    pub project: String,
    pub place: Place,
    /// The place's folder, for the editor.
    pub folder: Option<PathBuf>,
    /// The agent that started the session for the user, by the name it goes by; `None` for a
    /// session the user started. The header says it, not the left tree.
    pub started_by: Option<String>,
    /// The agent that leads it, by the name it goes by; `None` for a session no agent leads.
    pub led_by: Option<String>,
    /// The agent of another machine whose child its root is (`agent b1 of pc`): its parent writes
    /// to it, never the user, so no composer is drawn.
    pub child_of: Option<String>,
}

/// A launch of another machine than the page's, as its row in the Agents list names it.
#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
    /// Its row's key among the Agents: the page's `shown` while it is shown.
    pub key: String,
    /// Its id on its machine.
    pub agent: String,
    /// The agent of the page's tree that launched it.
    pub launcher: String,
    pub title: String,
    /// A session launched to last (a led session), which the user writes to, not a child.
    pub lasting: bool,
}

/// A launch of another machine shown in the page, and the link that reads it there.
struct Aside {
    launch: Launch,
    /// Its machine (`None`: this one), whose answers to what it asks are the page's.
    machine: Option<String>,
    /// Its machine's actions, and where its conversation is read.
    asks: crate::actions::Actions,
    follow: Follow,
    link: SessionLink,
    /// It, as its machine's tree says it: its state and the questions it asks its launcher;
    /// `None` before it is read.
    agent: Option<TreeAgent>,
    /// The decisions on requests its conversation says: numbers of its machine, never mixed
    /// with those of the page's.
    decisions: HashMap<u64, String>,
}

/// The confirmation of a removal that would lose something: what the card said when it opened.
#[derive(Clone, Debug, PartialEq)]
struct Removal {
    key: RequestKey,
    card: ApprovalCard,
    open: bool,
}

/// The links a page reads through: its own, that of the launch of another machine shown in its
/// place, and that of each launch of its tree on another machine, by its key.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Reader {
    Page,
    Aside,
    Launch(String),
}

/// A launch of another machine than the page's, of an agent of its tree, whose requests to the
/// user the page holds as it holds its own tree's, while it is open (#1696): read on its machine,
/// answered there.
struct Watch {
    /// Its machine (`None`: this one).
    machine: Option<String>,
    /// The way to its machine, which the live view of its browsers reads through.
    connect: Connect,
    /// Its id there, and its title.
    agent: String,
    title: String,
    asks: crate::actions::Actions,
    link: SessionLink,
    /// Its tree there, to place each request in its session's conversation.
    tree: Vec<TreeAgent>,
    requests: HashMap<u64, Request>,
    /// The requests for a vault entry its tree asked there, answered there (`docs/vault.md`).
    vault_asks: Vec<VaultAsk>,
    /// The decisions answered from here, before its link reads them.
    decisions: HashMap<u64, String>,
    /// A child of the tree, not a session it leads: the browsers it drives there are the page's,
    /// as a child's of this machine are (#1691).
    child: bool,
    /// The browsers its tree drives there that are open.
    browsers: Vec<crate::browsers::BrowserCard>,
    /// The agent of the page's tree that launched it: the runs of its tree are listed under it.
    caller: String,
    /// The runs of its tree there, as its link last read them: kept while its machine is off.
    commands: Vec<CommandRow>,
}

/// Where a request was asked: on the machine of the page, or on another one (`None`: this one),
/// whose numbers are its own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Origin {
    #[default]
    Page,
    Machine(Option<String>),
}

/// A request as the page and its rail tell it from any other: its machine and its number there.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RequestKey {
    pub origin: Origin,
    pub number: u64,
}

impl RequestKey {
    /// A request of the page's own machine.
    pub fn page(number: u64) -> Self {
        Self {
            origin: Origin::Page,
            number,
        }
    }
}

/// What the ids of a card end with: its number for the page's machine, as always; its machine
/// first for another one.
impl std::fmt::Display for RequestKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.origin {
            Origin::Page => write!(f, "{}", self.number),
            Origin::Machine(Some(machine)) => write!(f, "{machine}-{}", self.number),
            Origin::Machine(None) => write!(f, "here-{}", self.number),
        }
    }
}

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
    /// The document open beside the conversation, and those the session handed.
    documents: Entity<DocumentPage>,
    /// One is open, and the page has the room of both: decided as it is drawn.
    document_open: bool,
    beside: bool,
    /// The corrections of its documents the agent reads with the user's next message.
    untold: usize,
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
    /// The page is a bot's (`docs/bots.md`): its header is the bot's, and it has no rail.
    bot: Option<BotHead>,
    /// The message a quote clicked was written in, until it is shown (#1933).
    quoted_wanted: Option<QuoteSource>,
    /// The message sought is no quote's: not finding it says nothing.
    quietly_sought: bool,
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

/// What a bot's page header draws.
#[derive(Clone)]
pub struct BotHead {
    pub bot: crate::model::Bot,
    pub picture: Option<Arc<gpui_kit::Image>>,
    pub menu: Entity<gpui_design_system::Menu>,
    /// Whether a question of the bot's waits for the user: its face asks.
    pub waiting: bool,
    /// What it is doing: its header names its machine while it is off.
    pub status: crate::model::BotStatus,
    /// The machine it runs on, marked after its name, when it is another (#2101).
    pub home: Option<crate::model::Home>,
}

/// Emitted when the user chooses the conversation of an agent of the session.
pub struct Chose(pub String);

impl EventEmitter<Chose> for SessionPage {}

/// What the page says above the composer of a session that runs an older list of tools than its
/// role has (`docs/tools.md`, "When the tools change").
pub const OLDER_TOOLS: &str = "This session runs an older list of tools than its role has now: \
    reload them for the new one.";

/// The action that restarts the root's process on its conversation with the tools its role has
/// now: the outdated line's button, the root's menu and `/reload-tools`.
pub const RELOAD_TOOLS: &str = "Reload tools";

/// The name of the composer's own command that reloads the tools.
pub const RELOAD_COMMAND: &str = "reload-tools";

/// What `/reload-tools` says in the composer's list.
pub const RELOAD_COMMAND_LINE: &str =
    "Restart the agent on its conversation with the tools its role has now";

/// What the page says above the composer while a reload waits for the turn to end.
pub const RELOADS_AFTER_TURN: &str = "Reloads after this turn";

/// The toast of a reload asked between turns: the tools come with the next message, which
/// starts the next process.
pub const RELOADED: &str = "Tools reload at its next message";

/// The entry of the rail's menu that detaches the session from the agent that started it.
pub const DETACH: &str = "Detach from its lead";

/// The switch of the session's menus that pins it: a pinned session is never closed for
/// inactivity (`agent.pin`).
pub const PIN_ENTRY: &str = "Stays open: never closed for inactivity";

/// What the rail and the row's pin say of a pinned session, and the toast once it is pinned.
pub const PINNED: &str = "Stays open: never closed for inactivity";

/// The toast once a session is unpinned.
pub const UNPINNED: &str = "May close for inactivity again";

/// The entry of the session's menu that compacts its conversation now, or once its turn ends.
pub const COMPACT: &str = "Compact conversation";

/// The toast of a compaction the daemon refused.
pub const NOT_COMPACTED: &str = "The conversation was not compacted";

/// The toast of a reload the daemon refused.
pub const NOT_RELOADED: &str = "The tools were not reloaded";

/// The line of an older list of tools, for the session's root: only while it has not ended.
pub fn older_tools(root: Option<&TreeAgent>) -> Option<&'static str> {
    root.filter(|root| root.tools_outdated && !matches!(root.state.as_str(), "ended" | "failed"))
        .map(|_| OLDER_TOOLS)
}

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

    /// The page of a session being started, before the daemon answered: it stands in for it
    /// with `message`, follows nothing, and becomes the session's once it started
    /// ([`SessionPage::started`]). Its sections enter, as a page that shows up.
    #[allow(clippy::too_many_arguments)]
    pub fn starting(
        shell: WeakEntity<Shell>,
        opened: Opened,
        (message, pictures): (&str, Vec<Arc<gpui_kit::Image>>),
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
        let this = cx.entity().downgrade();
        page.starting = Some(cx.new(|_| SessionStarting::new(message, pictures, this)));
        page.arrived = true;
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
        let listed = cx.new(|_| DocumentList::new(page.clone()));
        rail.update(cx, |rail, cx| rail.set_documents(listed.clone(), cx));
        let documents = cx.new(|cx| {
            let on = (machine.clone(), asks.clone());
            DocumentPage::new(page.clone(), on, opened.id.clone(), listed, cx)
        });
        cx.subscribe(
            &documents,
            |this, _, _: &crate::document_page::Moved, cx| this.document_moved(cx),
        )
        .detach();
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
            narrow: layout == Layout::Narrow,
        };
        let talk = cx.new(|_| crate::ask_dock::Talk::new(this, ask_dock.clone(), says));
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
            documents,
            document_open: false,
            beside: true,
            untold: 0,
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
            quoted_wanted: None,
            quietly_sought: false,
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

    /// Shows the messages being sent where they are to be, each in the place it was sent to until
    /// the agent reads it (#2439): in the conversation, or under it with the waiting ones
    /// (`Pending::queued`). One under it that the daemon put in the queue is the waiting one now;
    /// one in the conversation stays there, whatever holds it.
    fn sync_pending(&mut self, cx: &mut Context<Self>) {
        let queued: Vec<String> = self
            .queued
            .read(cx)
            .messages()
            .iter()
            .map(|m| m.delivery.clone())
            .collect();
        let under: Vec<(u64, String)> = self
            .reply
            .read(cx)
            .pending()
            .iter()
            .filter(|p| p.queued && p.refused.is_none())
            .filter_map(|p| {
                let delivery = &p.accepted.as_ref()?.delivery;
                queued.contains(delivery).then(|| (p.key, delivery.clone()))
            })
            .collect();
        for (key, delivery) in under {
            self.queued
                .update(cx, |queued, cx| queued.alias(delivery, key, cx));
            self.reply.update(cx, |reply, cx| reply.resolve(key, cx));
        }
        let hidden = self.drawn_as_sent(&queued, cx);
        self.queued
            .update(cx, |queued, cx| queued.set_drawn_as_sent(hidden, cx));
        // What was sent is recorded after the last event the root's conversation shows now.
        if self.shown == self.opened.id {
            let last = self.conversation.read(cx).model.last_seq();
            self.reply.update(cx, |reply, _| reply.stamp(last));
        }
        let all = self.reply.read(cx).pending().to_vec();
        let (conversation, this) = (self.conversation.clone(), &*self);
        conversation.update(cx, |view, cx| view.sync_pending(&all, this, cx));
        let waiting: Vec<Pending> = self
            .reply
            .read(cx)
            .pending()
            .iter()
            .filter(|p| p.queued)
            .cloned()
            .collect();
        self.queued
            .update(cx, |queued, cx| queued.set_pending(waiting, cx));
        self.say_what_waits(cx);
        // A bot's face listens while what was sent waits to be read: busy, as in a turn, wherever it
        // is drawn. Only the face moves, its state stays the one the daemon gives.
        if self.bot.is_some() {
            crate::bots::say_listening(self.id(), self.bot_listening(cx), cx);
            cx.notify();
        }
    }

    /// Which of the messages the daemon lists as waiting (`queued`) are drawn already as the ones
    /// sent from here: those of the conversation, and those under it the daemon has not answered yet.
    fn drawn_as_sent(&self, queued: &[String], cx: &App) -> HashSet<String> {
        let root = self.shown == self.opened.id;
        self.reply
            .read(cx)
            .pending()
            .iter()
            // Another agent's conversation is shown: what waits for the root is said under it.
            .filter(|p| p.refused.is_none() && (root || p.queued))
            .flat_map(|p| {
                let accepted = p.accepted.as_ref().map(|a| a.delivery.clone());
                accepted.into_iter().chain([p.delivery.clone()])
            })
            .filter(|delivery| queued.contains(delivery))
            .collect()
    }

    /// What the root's events say of what waits: what it was given leaves the list over the composer
    /// as the conversation draws it, what a turn that failed gave back is there again.
    fn note_read(&mut self, event: &flottille_protocol::Event, cx: &mut Context<Self>) {
        let read = match event.name.as_str() {
            "agent.prompted" => true,
            "delivery.given_back" => false,
            _ => return,
        };
        let ids: Vec<String> = event.data["deliveries"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|id| id.as_str().map(str::to_owned))
            .collect();
        self.queued.update(cx, |queued, cx| match read {
            true => queued.read(ids, cx),
            false => queued.given_back(&ids, cx),
        });
        self.say_what_waits(cx);
    }

    /// Tells the composer whether something waits over it: what is sent next goes after it.
    fn say_what_waits(&self, cx: &mut Context<Self>) {
        let waits = self.queued.read(cx).holds_any();
        self.reply.update(cx, |reply, _| reply.waits = waits);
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

    /// What the root's events say of the messages being sent: one taken back leaves, one that
    /// will never be read (its agent ended) stays, refused with why.
    fn sending_left(&mut self, event: &flottille_protocol::Event, cx: &mut Context<Self>) {
        let data = &event.data;
        let reason = data["reason"].as_str().unwrap_or_default();
        let ids = || -> Vec<String> {
            data["deliveries"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|id| id.as_str().map(str::to_owned))
                .collect()
        };
        let reply = self.reply.clone();
        match event.name.as_str() {
            "agent.failed" => {
                let why = format!("{AGENT_FAILED}: {reason}");
                reply.update(cx, |reply, cx| reply.root_ended(&why, cx));
            }
            "agent.ended" => {
                let why = format!("{AGENT_ENDED}: {reason}");
                reply.update(cx, |reply, cx| reply.root_ended(&why, cx));
            }
            "delivery.withdrawn" => reply.update(cx, |reply, cx| {
                for id in ids() {
                    reply.delivery_left(&id, None, cx);
                }
            }),
            "delivery.superseded" => reply.update(cx, |reply, cx| {
                for id in ids() {
                    reply.delivery_left(&id, Some(NEVER_READ.to_owned()), cx);
                }
            }),
            _ => {}
        }
    }

    pub fn id(&self) -> &str {
        &self.opened.id
    }

    /// Whether a question of the bot whose page this is waits for the user.
    pub fn set_bot_waiting(&mut self, waiting: bool, cx: &mut Context<Self>) {
        if let Some(head) = &mut self.bot
            && head.waiting != waiting
        {
            head.waiting = waiting;
            cx.notify();
        }
    }

    /// What the bot whose page this is does now, and its ⋯ (built again when the count of its
    /// routines changed).
    pub fn set_bot_status(
        &mut self,
        status: crate::model::BotStatus,
        menu: Entity<gpui_design_system::Menu>,
        cx: &mut Context<Self>,
    ) {
        if let Some(head) = &mut self.bot
            && (head.status != status || head.menu != menu)
        {
            head.status = status;
            head.menu = menu;
            cx.notify();
        }
    }

    /// The machine the bot runs on, as the sidebar marks it now: its header's mark follows.
    pub fn set_bot_home(&mut self, home: Option<crate::model::Home>, cx: &mut Context<Self>) {
        if let Some(head) = &mut self.bot
            && head.home != home
        {
            head.home = home;
            cx.notify();
        }
    }

    /// The bot whose page this is, as its header draws it.
    pub fn set_bot(&mut self, head: Option<BotHead>, cx: &mut Context<Self>) {
        if head.is_some()
            && let Some(link) = &self.link
        {
            link.for_bot();
        }
        // Its sessions' links open on the machine the bot runs on.
        let machine = head.as_ref().and_then(|head| head.bot.machine.clone());
        self.bot_tasks
            .update(cx, |list, _| list.set_machine(machine.clone()));
        if let Some(head) = &head {
            self.bot_listens
                .update(cx, |list, cx| list.set_bot(&head.bot.name, machine, cx));
        }
        // Once, when it becomes a bot's page: its head is set again at each change of its state.
        if let Some(shown) = head.as_ref().map(|head| head.bot.show_work) {
            let first = self.bot.is_none();
            if let Some(head) = &head {
                self.documents.update(cx, |page, cx| {
                    page.set_bot(&head.bot, head.picture.clone(), cx)
                });
            }
            // Its rail is the session's, with its tasks and its agents (#2124).
            if first {
                let (tasks, listens) = (self.bot_tasks.clone(), self.bot_listens.clone());
                self.rail
                    .update(cx, |rail, cx| rail.set_bot(tasks, listens, cx));
            }
            self.conversation.update(cx, |view, cx| {
                if first {
                    view.model.set_bot();
                    view.work = Motion::settled(if shown { 1.0 } else { 0.0 });
                    // What was drawn before it was a bot's is as high as it is now.
                    view.measure_again(cx);
                    view.offer_work(0, cx);
                } else {
                    view.show_work(shown, cx);
                }
            });
        }
        let at_once = head.is_some();
        // Its page left, nothing says when what it sent is read: its face is its daemon's alone.
        if at_once && self.bot.is_none() {
            cx.on_release(|page, cx| crate::bots::say_listening(&page.opened.id, false, cx))
                .detach();
        }
        self.queued
            .update(cx, |queued, cx| queued.set_at_once(at_once, cx));
        self.bot = head;
        self.give_bot(cx);
        cx.notify();
    }

    /// The bot whose page it is, as a row of its conversation draws it.
    fn of_bot(&self) -> Option<Rc<OfBot>> {
        self.bot.as_ref().map(|head| {
            Rc::new(OfBot {
                id: self.id().to_owned(),
                name: head.bot.name.clone(),
                machine: head.bot.machine.clone(),
                show_work: head.bot.show_work,
                shell: self.shell.clone(),
            })
        })
    }

    /// Tells the rows of the conversation the bot whose page it is, as it is now.
    fn give_bot(&self, cx: &mut Context<Self>) {
        let bot = self.of_bot();
        self.conversation
            .update(cx, |view, cx| view.bot_changed(bot, cx));
    }

    /// A message the user sent the bot that it has not read yet: its face listens meanwhile, from
    /// the moment the message is sent (#2118).
    fn bot_listening(&self, cx: &App) -> bool {
        self.reply
            .read(cx)
            .pending()
            .iter()
            .any(|p| p.refused.is_none())
            || !self.queued.read(cx).messages().is_empty()
            || self.queued.read(cx).holds_any()
    }

    /// Shows the bot's work or folds it away, at once, before the daemon keeps the choice.
    pub fn show_bot_work(&mut self, shown: bool, cx: &mut Context<Self>) {
        if let Some(head) = &mut self.bot {
            head.bot.show_work = shown;
        }
        self.conversation
            .update(cx, |view, cx| view.show_work(shown, cx));
        self.give_bot(cx);
    }

    /// The bot's task `id` as its page last read it.
    pub fn bot_task(&self, id: u64, cx: &App) -> Option<crate::bot_tasks::Task> {
        self.bot_tasks.read(cx).tasks().find(id).cloned()
    }

    /// What the bot listens to, the last section of its rail.
    pub fn bot_listen_list(&self) -> &Entity<ListenList> {
        &self.bot_listens
    }

    /// The bot's open tasks, the Tasks section of its rail.
    pub fn bot_task_list(&self) -> &Entity<crate::bot_tasks::TaskList> {
        &self.bot_tasks
    }

    pub fn is_bot(&self) -> bool {
        self.bot.is_some()
    }

    /// The name of the bot whose page this is.
    pub fn bot_name(&self) -> Option<&str> {
        self.bot.as_ref().map(|head| head.bot.name.as_str())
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

    /// Reads what became of the notes the session's agents took: the entries filed from them and
    /// the notes still waiting (`docs/memory.md`, "In the window").
    pub fn read_memory(&mut self, _: &mut Context<Self>) {
        // A bot is of no project: its notes are its own memory's, which its page does not list.
        if self.opened.project.is_empty() {
            return;
        }
        self.memory_asked += 1;
        let asked = self.memory_asked;
        let (session, project) = (self.opened.id.clone(), self.opened.project.clone());
        let then = |then| {
            crate::extensions::Then::Memory(crate::memory::Then::Session(session.clone(), then))
        };
        self.asks.send(Command::Ask {
            method: "memory.list".to_owned(),
            params: serde_json::json!({"project": project, "session": session, "scope": "project",
                "state": "all", "limit": 200}),
            then: then(crate::memory::session::Then::Entries { asked }),
        });
        self.asks.send(Command::Ask {
            method: "memory.notes".to_owned(),
            params: serde_json::json!({"project": project}),
            then: then(crate::memory::session::Then::Notes { asked }),
        });
    }

    /// An event of the memory of the session's project: what became of its notes is read again.
    pub fn memory_event(&mut self, name: &str, data: &serde_json::Value, cx: &mut Context<Self>) {
        if data["project"].as_str() != Some(self.opened.project.as_str()) {
            return;
        }
        if name == "memory.filed"
            && let (Some(note), Some(why)) = (data["note"].as_str(), data["dropped"].as_str())
        {
            self.memory_ended.insert(
                note.to_owned(),
                crate::memory::session::NoteOutcome::Dropped(why.to_owned()),
            );
        }
        if matches!(
            name,
            "memory.noted" | "memory.filed" | "memory.changed" | "memory.writer_waiting"
        ) {
            self.read_memory(cx);
        }
    }

    /// The daemon's answer to a read of what became of the notes.
    pub fn memory_answered(
        &mut self,
        then: crate::memory::session::Then,
        answer: Result<serde_json::Value, String>,
        cx: &mut Context<Self>,
    ) {
        let Ok(answer) = answer else {
            return;
        };
        let changed = crate::memory::session::apply(
            &mut self.memory_notes,
            &mut self.memory_ended,
            &self.opened.id,
            then,
            self.memory_asked,
            &answer,
        );
        if changed {
            self.memory_drawn(cx);
        }
    }

    /// The rows that say a note, and the rail's line, are drawn again.
    fn memory_drawn(&mut self, cx: &mut Context<Self>) {
        let rows = self.conversation.read(cx).rows.clone();
        for row in rows {
            let notes = matches!(&*row.read(cx).block, Block::Steps { calls }
                if calls.iter().any(|call| matches!(call.memory, Some(MemoryCall::Note { .. }))));
            if notes {
                row.update(cx, |_, cx| cx.notify());
            }
        }
        self.rail.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    /// What became of the note `note`: waiting, filed in an entry, updated one, or dropped.
    pub fn memory_outcome(&self, note: &str) -> Option<&crate::memory::session::NoteOutcome> {
        self.memory_notes.get(note)
    }

    /// How many notes the session's agents took, as the rail says it.
    pub fn memory_noted(&self) -> usize {
        self.memory_notes.len()
    }

    pub fn title(&self) -> &str {
        &self.opened.title
    }

    pub fn place(&self) -> &Place {
        &self.opened.place
    }

    /// It stands in for a session the daemon has not started yet.
    pub fn is_starting(&self, cx: &gpui_kit::App) -> bool {
        self.starting.as_ref().is_some_and(|starting| {
            matches!(starting.read(cx).start(), Start::Asked | Start::Refused(_))
        })
    }

    /// Where the start it stands in for is, while it stands in for one.
    pub fn start(&self, cx: &gpui_kit::App) -> Option<Start> {
        self.starting
            .as_ref()
            .map(|starting| starting.read(cx).start().clone())
    }

    /// The session is asked again: it waits for the daemon's answer again.
    pub fn start_asked(&mut self, cx: &mut Context<Self>) {
        if let Some(starting) = &self.starting {
            starting.update(cx, |starting, cx| starting.set(Start::Asked, cx));
        }
    }

    /// The daemon did not start the session: the page says why, the message kept.
    pub fn not_started(&mut self, why: &str, cx: &mut Context<Self>) {
        if let Some(starting) = &self.starting {
            let why = why.to_owned();
            starting.update(cx, |starting, cx| starting.set(Start::Refused(why), cx));
        }
    }

    /// "Try again": the project's composer, which kept the message, sends it again.
    pub fn start_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let composer = self
            .shell
            .upgrade()
            .and_then(|shell| shell.read(cx).composer_of(&self.opened.project).cloned());
        if let Some(composer) = composer {
            // The composer asks the shell, which may hand this page the answer: not from here.
            window.defer(cx, move |window, cx| {
                composer.update(cx, |composer, cx| composer.send(window, cx));
            });
        }
    }

    /// "Edit message": the project's page, whose composer kept the message.
    pub fn edit_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (shell, project) = (self.shell.clone(), self.opened.project.clone());
        window.defer(cx, move |window, cx| {
            shell
                .update(cx, |shell, cx| {
                    shell.open(crate::shell::Selection::Project(project), window, cx)
                })
                .ok();
        });
    }

    /// The daemon started the session it stood in for: the page is that session's, the root
    /// `agent` written to by `reply`, its state `status`. What it shows stays until its
    /// conversation shows the message.
    pub fn started(
        &mut self,
        agent: &str,
        reply: Entity<Reply>,
        status: Entity<Status>,
        cx: &mut Context<Self>,
    ) {
        self.opened.id = agent.to_owned();
        self.shown = agent.to_owned();
        self.conversation
            .update(cx, |view, _| view.id = agent.to_owned());
        // The rail and its drawer stay, as they are: only what reads the root follows it.
        self.rail
            .update(cx, |rail, cx| rail.started(agent.to_owned(), cx));
        let asks = self.asks.clone();
        self.queued =
            cx.new(|_| QueuedMessages::new(self.shell.clone(), agent.to_owned()).asking(asks));
        self._reply = cx.observe(&reply, |this, _, cx| this.sync_pending(cx));
        self.reply = reply;
        self.set_status(status, cx);
        if let Some(starting) = &self.starting {
            starting.update(cx, |starting, cx| starting.set(Start::Started, cx));
        }
        self.relink();
        self.sync_pending(cx);
        cx.notify();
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

    /// A session started in place of its stand-in: once its conversation shows something (the
    /// message, or why it failed) or could not be read, what stood in fades out.
    fn shown_started(&mut self, read_failed: bool, cx: &mut Context<Self>) {
        let Some(starting) = &self.starting else {
            return;
        };
        if *starting.read(cx).start() != Start::Started {
            return;
        }
        if read_failed || !self.conversation.read(cx).rows.is_empty() {
            starting.update(cx, |starting, cx| starting.set(Start::Shown, cx));
        }
    }

    /// The rail's Run a task: the task starts as the user's in the session's place, and its row
    /// unfolds into the Runs once the daemon lists it.
    pub fn run_task(
        &mut self,
        task: &crate::tasks::TaskInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity().downgrade();
        let name = task.name.clone();
        let run = move |params: serde_json::Map<String, serde_json::Value>, cx: &mut App| {
            this.update(cx, |this, cx| this.run_task_with(&name, params, cx))
                .ok();
        };
        if !crate::run_params::RunParams::ask(&self.shell, task, run, window, cx) {
            self.run_task_with(&task.name, serde_json::Map::new(), cx);
        }
    }

    /// Starts the task in the session's place, with the values of its parameters.
    pub fn run_task_with(
        &mut self,
        name: &str,
        params: serde_json::Map<String, serde_json::Value>,
        cx: &mut Context<Self>,
    ) {
        self.perform(
            Command::RunTask {
                project: self.opened.project.clone(),
                name: name.to_owned(),
                from: RunFrom::Session {
                    workspace: self.opened.place.clone(),
                },
                params,
            },
            cx,
        );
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

    /// The launch of another machine the page shows, as its row names it.
    pub fn aside(&self) -> Option<&Launch> {
        self.aside.as_ref().map(|aside| &aside.launch)
    }

    pub fn renders(&self) -> usize {
        self.renders
    }

    /// How many times a conversation was read and its rows made again.
    pub fn histories(&self) -> usize {
        self.histories
    }

    /// The decision the page knows of a request.
    pub fn decision(&self, number: u64) -> Option<&str> {
        self.decision_of(&self.shown_key(number))
    }

    /// The key of a request the conversation shown names by its number: of the machine of the
    /// launch of another machine shown, else of the page's.
    fn shown_key(&self, number: u64) -> RequestKey {
        match &self.aside {
            Some(aside) => RequestKey {
                origin: Origin::Machine(aside.machine.clone()),
                number,
            },
            None => RequestKey::page(number),
        }
    }

    /// The watches of `machine`, whose numbers are that machine's.
    fn watches_of<'a>(
        &'a self,
        machine: &Option<String>,
    ) -> impl Iterator<Item = &'a Watch> + use<'a> {
        let machine = machine.clone();
        self.watches.values().filter(move |w| w.machine == machine)
    }

    /// The request `key`, as its machine said it.
    fn request(&self, key: &RequestKey) -> Option<&Request> {
        match &key.origin {
            Origin::Page => self.requests.get(&key.number),
            Origin::Machine(machine) => self
                .watches_of(machine)
                .find_map(|w| w.requests.get(&key.number)),
        }
    }

    /// The decision the page knows of the request `key`.
    fn decision_of(&self, key: &RequestKey) -> Option<&str> {
        // The decision known answered what it did before: its machine says that it waits again.
        if self.request(key).is_some_and(Request::waits_again) {
            return None;
        }
        let number = key.number;
        match &key.origin {
            Origin::Page => self
                .decisions
                .get(&number)
                .or_else(|| self.requests.get(&number)?.decision.as_ref()),
            Origin::Machine(machine) => self
                .aside
                .as_ref()
                .filter(|aside| &aside.machine == machine)
                .and_then(|aside| aside.decisions.get(&number))
                .or_else(|| {
                    self.watches_of(machine).find_map(|w| {
                        w.decisions
                            .get(&number)
                            .or_else(|| w.requests.get(&number)?.decision.as_ref())
                    })
                }),
        }
        .map(String::as_str)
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

    /// The drawer a run's detail slides in with.
    /// The name of a session a message was relayed from or to, as the sidebar says it: the
    /// daemon names a session that has no title of its own by its agent (`agent <id>`).
    fn peer_named(&self, peer: &str, cx: &App) -> String {
        peer.strip_prefix("agent ")
            .and_then(|id| {
                let shell = self.shell.upgrade()?;
                let row = shell.read(cx).session(id)?;
                Some(row.read(cx).title().to_owned())
            })
            .unwrap_or_else(|| peer.to_owned())
    }

    /// The session a report on a bot's page comes from, as the window lists it: on the machine
    /// the delivery names, else on the bot's own; another machine's by its id there
    /// (`model::elsewhere_id`), this one's by its own.
    fn reported_from(bot: &OfBot, opens: &crate::conversation::Opens, cx: &App) -> Option<String> {
        let shell = bot.shell.upgrade()?;
        let machine = opens.machine.clone().or_else(|| bot.machine.clone());
        let this = shell.read(cx).this_machine(cx);
        let id = match machine.filter(|machine| Some(machine) != this.as_ref()) {
            Some(machine) => crate::model::elsewhere_id(&machine, &opens.session),
            None => opens.session.clone(),
        };
        shell.read(cx).session(&id).map(|_| id)
    }

    /// The session a message was relayed from or to, when the window still lists it (an ended one
    /// is listed too): the one its name opens.
    fn peer_session(&self, agent: Option<&str>, cx: &App) -> Option<String> {
        let shell = self.shell.upgrade()?;
        let id = agent?;
        shell.read(cx).session(id).map(|_| id.to_owned())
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

    /// Whether the session can be ended: the daemon refuses a root in a final state.
    pub fn endable(&self) -> bool {
        self.root()
            .is_some_and(|a| !matches!(a.state.as_str(), "ended" | "failed"))
    }

    /// What the confirmation says while it is open: how many agents end.
    pub fn end_question(&self) -> Option<String> {
        if !self.ending {
            return None;
        }
        Some(end_sentence(self.end_count()))
    }

    /// Opens the confirmation of ending the session, from the root's menu.
    pub fn ask_end(&mut self, cx: &mut Context<Self>) {
        if self.endable() && !self.ending {
            self.ending = true;
            self.end_error = None;
            self.led.clear();
            let session = self.opened.id.clone();
            self.perform(Command::ReadEnding { session }, cx);
            cx.notify();
        }
    }

    /// Closes the confirmation: Cancel, Escape or a click outside it.
    pub fn cancel_end(&mut self, cx: &mut Context<Self>) {
        if self.ending {
            self.ending = false;
            cx.notify();
        }
    }

    /// Ends the session: the root agent and its tree stop, deepest first, as the daemon does.
    pub fn confirm_end(&mut self, cx: &mut Context<Self>) {
        self.ending = false;
        let session = self.opened.id.clone();
        self.perform(Command::Stop { session }, cx);
        cx.notify();
    }

    /// The led sessions the end would end, as the daemon read them: the confirmation lists them.
    pub fn led_read(&mut self, led: Vec<LedEnd>, cx: &mut Context<Self>) {
        if self.ending && self.led != led {
            self.led = led;
            cx.notify();
        }
    }

    /// What the daemon answered to an end: it says why when it refused.
    pub fn end_answered(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        self.end_error = refused.map(Into::into);
        cx.notify();
    }

    pub fn end_error(&self) -> Option<&str> {
        self.end_error.as_deref()
    }

    /// What the line in place of the composer says once the session ended, and whether it offers
    /// Resume: `None` while the root runs.
    pub fn ended_line(&self) -> Option<(String, bool)> {
        let root = self.root()?;
        let reason = root
            .state_reason
            .as_deref()
            .unwrap_or_default()
            .trim_end_matches('.');
        let why = match (root.state.as_str(), reason) {
            ("ended", "stopped by the user") => "stopped by you".to_owned(),
            ("ended", "") => "stopped".to_owned(),
            ("ended", reason) => reason.to_owned(),
            ("failed", "") => "failed".to_owned(),
            ("failed", reason) => format!("failed: {reason}"),
            _ => return None,
        };
        Some((format!("This session ended: {why}."), root.resumable))
    }

    /// Whether Resume is enabled: offered, not asked already, and the root's last process gone.
    pub fn can_resume(&self) -> bool {
        !self.resuming
            && !self.root().is_some_and(|root| root.stopping)
            && self.ended_line().is_some_and(|(_, resumable)| resumable)
    }

    /// Starts the ended session's root again on its own session, once its last process is gone.
    pub fn resume(&mut self, cx: &mut Context<Self>) {
        if !self.can_resume() {
            return;
        }
        self.resuming = true;
        self.resume_error = None;
        let session = self.opened.id.clone();
        self.perform(Command::Resume { session }, cx);
        cx.notify();
    }

    /// What the daemon answered to a resume: the composer comes back with the tree read again, or
    /// the line says why it was refused.
    pub fn resumed(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        // Taken: Resume stays disabled until the tree shows the root going again.
        self.resuming = refused.is_none() && self.ended_line().is_some();
        self.resume_error = refused.map(Into::into);
        cx.notify();
    }

    pub fn resume_error(&self) -> Option<&str> {
        self.resume_error.as_deref()
    }

    /// What the header of a bot's page says it does; `None` on a session's page.
    pub fn bot_status(&self) -> Option<&crate::model::BotStatus> {
        self.bot.as_ref().map(|head| &head.status)
    }

    /// What the page says of its follow that cannot start again, when it says it (#2143).
    pub fn behind(&self) -> Option<&str> {
        self.behind.as_deref()
    }

    /// Reloads the root's tools: its process restarts on its conversation, once the turn that
    /// runs ended. Nothing happens for a session that ended, nor while one is asked.
    pub fn reload_tools(&mut self, cx: &mut Context<Self>) {
        if !self.endable() || self.reloading {
            return;
        }
        self.reloading = true;
        let session = self.opened.id.clone();
        self.perform(Command::ReloadTools { session }, cx);
        cx.notify();
    }

    /// Compacts the root's conversation: the compactor summarises it and the root goes on in a
    /// new session, now or once the turn that runs ended. Nothing happens for a session that
    /// ended.
    pub fn compact(&mut self, cx: &mut Context<Self>) {
        if !self.endable() {
            return;
        }
        let session = self.opened.id.clone();
        self.perform(Command::Compact { session }, cx);
    }

    /// What the daemon answered to a compaction asked: a toast says when it happens, or why not.
    pub fn compacting(
        &mut self,
        after_turn: bool,
        refused: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let said = match refused {
            Some(why) => Toast::failure(NOT_COMPACTED).detail(why),
            None if after_turn => Toast::success("Compacts after this turn")
                .detail("The conversation shows a line when its new session is ready."),
            None => Toast::success("Compacting the conversation")
                .detail("The conversation shows a line when its new session is ready."),
        };
        toast(said, cx);
        cx.notify();
    }

    /// What the daemon answered to a reload: asked between turns (a toast), after the turn (the
    /// tree says it above the composer), or refused.
    pub fn tools_reloaded(
        &mut self,
        after_turn: bool,
        refused: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.reloading = false;
        match refused {
            Some(why) => toast(Toast::failure(NOT_RELOADED).detail(why), cx),
            None if after_turn => {}
            None => toast(
                Toast::success(RELOADED)
                    .detail("The session is given the new tools at its next message."),
                cx,
            ),
        }
        cx.notify();
    }

    /// Whether the root's tools reload once its turn ends, as the daemon says, whoever asked.
    pub fn reloads_after_turn(&self) -> bool {
        self.root()
            .is_some_and(|root| root.tools_reload && root.state == "working")
    }

    /// Whether it says these of who started and who leads the session already.
    pub fn says_by(&self, started_by: &Option<String>, led_by: &Option<String>) -> bool {
        &self.opened.started_by == started_by && &self.opened.led_by == led_by
    }

    /// Who started and who leads the session, as the daemon says now: the header's line folds
    /// away once the user detached it.
    pub fn set_by(
        &mut self,
        started_by: Option<String>,
        led_by: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if !self.says_by(&started_by, &led_by) {
            self.opened.started_by = started_by;
            self.opened.led_by = led_by;
            let by = self.opened.started_by.clone();
            self.rail
                .update(cx, |rail, cx| rail.set_detach(by.as_deref(), cx));
            cx.notify();
        }
    }

    /// "Stays open: never closed for inactivity" in the rail's menu: the same command as the
    /// sidebar row's, on the session's own machine.
    pub fn pin(&mut self, cx: &mut Context<Self>) {
        let Some(pinned) = self.root().map(|root| root.pinned) else {
            return;
        };
        let session = self.opened.id.clone();
        self.perform(
            Command::Pin {
                session,
                pinned: !pinned,
            },
            cx,
        );
    }

    /// "Detach from its lead" in the rail's menu: the same command as the sidebar row's.
    pub fn detach(&mut self, cx: &mut Context<Self>) {
        let Some(from) = self.opened.started_by.clone() else {
            return;
        };
        let session = self.opened.id.clone();
        self.perform(Command::Detach { session, from }, cx);
    }

    /// The sessions it leads, as it was last given them.
    pub fn led(&self) -> &[crate::leads::LedLine] {
        &self.led_lines
    }

    pub fn set_leads(&mut self, lines: Vec<crate::leads::LedLine>, cx: &mut Context<Self>) {
        if self.led_lines != lines {
            self.led_lines = lines.clone();
            self.rail.update(cx, |rail, cx| rail.set_led(lines, cx));
            cx.notify();
        }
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

    /// What it is about now, and what it was about last.
    fn about_now(&self) -> AboutNow {
        AboutNow {
            present: self.subject.as_ref().and_then(about_of).is_some(),
            about: self.about.clone(),
            held_present: self
                .subject
                .as_ref()
                .is_some_and(|subject| subject.kind == "free" && subject.last.is_some()),
            held: self.held.clone(),
        }
    }

    /// The wait it has now, and the last one it had.
    fn wait_now(&self) -> (Option<crate::model::Blocked>, Option<crate::model::Blocked>) {
        (self.blocked.clone(), self.blocked_last.clone())
    }

    pub fn blocked(&self) -> Option<&crate::model::Blocked> {
        self.blocked.as_ref()
    }

    pub fn subject(&self) -> Option<&crate::model::Subject> {
        self.subject.as_ref()
    }

    pub fn set_subject(&mut self, subject: Option<crate::model::Subject>, cx: &mut Context<Self>) {
        if self.subject != subject {
            if let Some(subject) = &subject {
                if let Some(about) = about_of(subject) {
                    self.about = Some(about);
                }
                if let Some(last) = &subject.last {
                    self.held = Some(last.clone());
                }
            }
            self.subject = subject;
            cx.notify();
        }
    }

    pub fn set_title(&mut self, title: &str, header: &str, cx: &mut Context<Self>) {
        if self.opened.title != title {
            self.opened.title = title.to_owned();
            self.ask_dock.update(cx, |dock, cx| dock.ask_again(cx));
            cx.notify();
        }
        if self.opened.header != header {
            self.opened.header = header.to_owned();
            cx.notify();
        }
    }

    /// What the header says.
    pub fn header(&self) -> &str {
        &self.opened.header
    }

    pub fn set_layout(&mut self, layout: Layout, cx: &mut Context<Self>) {
        if self.layout != layout {
            self.layout = layout;
            if self.rail_is_column() {
                self.drawer.update(cx, |drawer, cx| drawer.close(cx));
            }
            cx.notify();
        }
    }

    fn name(&self, id: &str) -> String {
        if let Some(aside) = self.aside.as_ref().filter(|aside| aside.launch.agent == id) {
            return aside.launch.title.clone();
        }
        if let Some(watch) = self.watches.values().find(|w| w.agent == id) {
            return watch.title.clone();
        }
        // A sub-agent of a launch of another machine, as that machine's tree names it.
        if let Some(agent) = self
            .watches
            .values()
            .find_map(|w| w.tree.iter().find(|a| a.id == id))
        {
            return name_of(agent);
        }
        self.tree
            .iter()
            .find(|a| a.id == id)
            .map(name_of)
            .unwrap_or_else(|| match id == self.opened.id {
                true => "lead".into(),
                false => format!("agent {id}"),
            })
    }

    /// How the screen names an agent: the root is the conversation.
    fn said_name(&self, id: &str) -> String {
        match id == self.opened.id {
            true => THE_CONVERSATION.into(),
            false => self.name(id),
        }
    }

    fn parent_of(&self, id: &str) -> Option<String> {
        self.tree
            .iter()
            .find(|a| a.id == id)
            .and_then(|a| a.parent.clone())
    }

    /// A new link for the shown agent: the old one stops, and what it sends late is dropped.
    fn relink(&mut self) {
        self.link = None;
        self.read = false;
        // What the link before said of its follow goes with it (#2143).
        self.behind = None;
        self.unread.remove(&Reader::Page);
        self.link = Some(session_link::spawn(
            self.follow.connect.clone(),
            self.follow.updates.clone(),
            self.opened.id.clone(),
            self.shown.clone(),
            Where {
                project: self.opened.project.clone(),
                workspace: self.opened.place.clone(),
            },
            self.pages,
            self.follow.ghost.clone(),
            self.follow.heard.clone(),
        ));
        if let Some(link) = &self.link {
            if self.bot.is_some() {
                link.for_bot();
            }
            link.watch(
                self.watching
                    .clone()
                    .filter(|_| self.watching_via.is_none()),
            );
        }
    }

    /// Opens a run's detail in its drawer, its output followed live.
    pub fn open_command(&mut self, run: &str, cx: &mut Context<Self>) {
        let via = self.via_of(run);
        self.watch_output(Some(run), via);
        let rows = self.commands(cx).read(cx).rows().to_vec();
        self.command_panel.update(cx, |panel, cx| {
            panel.open(run, cx);
            panel.set_rows(&rows, cx);
        });
        crate::timings::opened("panel", cx);
        self.run_drawer.update(cx, |drawer, cx| drawer.open(cx));
    }

    /// Closes the drawer: the output is read no more.
    pub fn close_command(&mut self, cx: &mut Context<Self>) {
        self.watch_output(None, None);
        self.command_panel.update(cx, |panel, cx| panel.close(cx));
        self.run_drawer.update(cx, |drawer, cx| drawer.close(cx));
    }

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
        if self.quote_document(window, cx) {
            return;
        }
        let found = self.conversation.read(cx).selected_passage(cx);
        self.quote_passage = None;
        self.quote_found(found, window, cx);
    }

    /// Quotes the passage selected in the document open into the composer, as one of the
    /// conversation is; whether there was one. A document over the conversation closes: the
    /// composer is under it.
    pub fn quote_document(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.ended_line().is_some() {
            return false;
        }
        let passage = self.documents.update(cx, |page, cx| page.take_passage(cx));
        let Some(text) = passage else {
            return false;
        };
        let quote = flottille_protocol::Quote {
            text,
            ..Default::default()
        };
        self.reply
            .update(cx, |reply, cx| reply.quote(quote, window, cx));
        if !self.beside {
            self.close_document(cx);
        }
        true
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
            self.quietly_sought = false;
            self.select(&from.agent, cx);
            return;
        }
        self.quoted_wanted = Some(from.clone());
        self.quietly_sought = false;
        self.seek_quoted(cx);
    }

    /// A passage quoted from a document was clicked: the document opens on it. It is found by its
    /// title, as it is now or as the card of the version quoted said it.
    pub fn show_quoted_document(&mut self, from: &FromDocument, cx: &mut Context<Self>) {
        let list = self.documents.read(cx).list().read(cx);
        let titled = list
            .documents()
            .iter()
            .filter(|one| one.title == from.title);
        // Two of one title: the one that has that version, the last changed first.
        let found = titled
            .max_by_key(|one| (one.version.number >= from.version, one.version.at))
            .map(|one| one.id.clone())
            .or_else(|| {
                let id = self.conversation.read(cx).document_handed(from)?;
                let known = list.documents().iter().any(|one| one.id == id);
                known.then_some(id)
            });
        let Some(id) = found else {
            let gone = Toast::failure("That document is no longer here").detail(from.title.clone());
            return toast(gone, cx);
        };
        self.drawer.update(cx, |drawer, cx| drawer.close(cx));
        let passage = from.passage.clone();
        self.documents
            .update(cx, |page, cx| page.open_at(&id, passage, cx));
    }

    /// Shows the message of event `seq` of the conversation shown, as a quote's source is shown:
    /// the list goes to it and lights it, the pages before read until it is in them. One that is
    /// no longer there leaves the list where it is, without a word (a bot's message the bell
    /// opened, #2109).
    pub fn show_event(&mut self, seq: u64, cx: &mut Context<Self>) {
        self.quoted_wanted = Some(QuoteSource {
            agent: self.shown.clone(),
            seq,
        });
        self.quietly_sought = true;
        self.seek_quoted(cx);
    }

    /// Goes on looking for the message a quote was written in, once the conversation it is in
    /// shows: it is shown when read, an earlier page is asked while there is one before it, and
    /// the search ends when it is gone from the conversation.
    fn seek_quoted(&mut self, cx: &mut Context<Self>) {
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
            self.quietly_sought = false;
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
                if !std::mem::take(&mut self.quietly_sought) {
                    toast(Toast::failure(QUOTED_GONE), cx);
                }
            }
        }
    }

    /// The agent that started a run, from its drawer: its conversation is shown.
    pub fn show_agent(&mut self, agent: &str, _: &mut Window, cx: &mut Context<Self>) {
        if self.tree.iter().any(|a| a.id == agent) {
            self.select(agent, cx);
        }
    }

    /// The user stops a command: its whole group, and the agent that started it is told.
    pub fn stop_command(&mut self, run: &str, cx: &mut Context<Self>) {
        let list = self.commands(cx);
        list.update(cx, |list, cx| list.failed(None, cx));
        self.perform_run(run, RunAct::Stop, false, cx);
    }

    /// The user runs a command again (`repeated`, by a double-click's second click), in the same place: the daemon stops it if it runs, and
    /// the panel shows the new run once it answers.
    pub fn restart_command(&mut self, run: &str, repeated: bool, cx: &mut Context<Self>) {
        let list = self.commands(cx);
        list.update(cx, |list, cx| list.failed(None, cx));
        self.perform_run(run, RunAct::Restart, repeated, cx);
    }

    /// `act` asked of the machine of `run`: the page's own, or that of the launch of the tree it
    /// is listed from (#1907).
    fn perform_run(&mut self, run: &str, act: RunAct, repeated: bool, cx: &mut Context<Self>) {
        let read = match act {
            RunAct::Restart => self
                .restart_read
                .take()
                .and_then(|kept| kept.quoted(run, repeated, cx.background_executor().now())),
            _ => None,
        };
        let command = Command::Run {
            session: self.opened.id.clone(),
            run: run.to_owned(),
            act,
            read,
        };
        match self.via_of(run).and_then(|key| self.watches.get(&key)) {
            Some(watch) => watch.asks.send(command),
            None => self.perform(command, cx),
        }
    }

    /// The launch of another machine of the tree whose runs list `run`, by its row's key; none
    /// for a run of the page's own machine.
    fn via_of(&self, run: &str) -> Option<String> {
        self.watches
            .iter()
            .find(|(_, watch)| watch.commands.iter().any(|row| row.run == run))
            .map(|(key, _)| key.clone())
    }

    /// Reads the output of `run` (none: no more) on the link of its machine, `via` the launch it
    /// is listed from, none for the page's own; every other link reads none.
    fn watch_output(&mut self, run: Option<&str>, via: Option<String>) {
        self.watching = run.map(str::to_owned);
        self.watching_via = via;
        if let Some(link) = &self.link {
            link.watch(
                self.watching
                    .clone()
                    .filter(|_| self.watching_via.is_none()),
            );
        }
        for (key, watch) in &self.watches {
            let read = self.watching_via.as_ref() == Some(key);
            watch.link.watch(self.watching.clone().filter(|_| read));
        }
    }

    /// The user shows a browser of the session's agents, or hides it: the daemon of its machine
    /// starts it again in that mode, and the card follows its event.
    pub fn show_browser(&mut self, card: &BrowserCard, shown: bool, cx: &mut Context<Self>) {
        let list = self.browsers(cx);
        list.update(cx, |list, cx| list.failed(None, cx));
        let command = Command::ShowBrowser {
            session: self.opened.id.clone(),
            name: card.name.clone(),
            browser: card.session.clone(),
            shown,
            tab: card.own_tab(),
        };
        self.perform_for(card, command, cx);
    }

    /// The daemon of its machine looks at a browser again: its view is open while it is shown, and
    /// it is no live one (agent-browser's).
    pub fn refresh_browser(&mut self, card: &BrowserCard, cx: &mut Context<Self>) {
        let command = Command::RefreshBrowser {
            name: card.name.clone(),
            browser: card.session.clone(),
        };
        self.perform_for(card, command, cx);
    }

    /// The way to the daemon of the machine of the browser of `card`, which its live view reads
    /// through (the page's own, or that of the launch of the tree it is read from), and where it
    /// tells the page what it heard.
    pub fn browser_reach(&self, card: &BrowserCard) -> (Connect, crate::live_view::Tell) {
        let connect = match card.via.as_ref().and_then(|key| self.watches.get(key)) {
            Some(watch) => watch.connect.clone(),
            None => self.follow.connect.clone(),
        };
        let tell = crate::live_view::Tell {
            updates: self.follow.updates.clone(),
            token: self.live_token,
        };
        (connect, tell)
    }

    /// `command` asked of the machine of the browser of `card`: the page's own, or that of the
    /// launch of the tree it is read from.
    fn perform_for(&self, card: &BrowserCard, command: Command, cx: &mut Context<Self>) {
        match card.via.as_ref().and_then(|key| self.watches.get(key)) {
            Some(watch) => watch.asks.send(command),
            None => self.perform(command, cx),
        }
    }

    /// What the daemon answered to Show or Hide: the section says why when it refused.
    pub fn browser_answered(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        let list = self.browsers(cx);
        list.update(cx, |list, cx| list.answered(refused, cx));
    }

    /// The user cancels a subscription: the daemon ends it, and the list follows its event.
    pub fn cancel_subscription(&mut self, subscription: &str, cx: &mut Context<Self>) {
        let list = self.subscriptions(cx);
        list.update(cx, |list, cx| list.failed(None, cx));
        self.perform(
            Command::CancelSubscription {
                session: self.opened.id.clone(),
                subscription: subscription.to_owned(),
            },
            cx,
        );
    }

    /// The user pauses, resumes or removes what the bot listens to, on the bot's machine: the list
    /// follows its event.
    pub fn act_on_listen(&mut self, listen: u64, act: ListenAct, cx: &mut Context<Self>) {
        self.perform(Command::Listen { listen, act }, cx);
    }

    /// The user withdraws a leave: the daemon takes it back, and the list follows its event.
    pub fn withdraw_leave(&mut self, writer: &str, session: &str, cx: &mut Context<Self>) {
        self.perform(
            Command::WithdrawLeave {
                session: self.opened.id.clone(),
                writer: writer.to_owned(),
                leave_session: session.to_owned(),
            },
            cx,
        );
    }

    /// The user withdraws an exception of the session's tree: the daemon takes it back from
    /// `agent`, and the list follows its event.
    pub fn withdraw_exception(&mut self, agent: &str, rule: &str, cx: &mut Context<Self>) {
        self.perform(
            Command::WithdrawException {
                session: self.opened.id.clone(),
                agent: agent.to_owned(),
                rule: rule.to_owned(),
            },
            cx,
        );
    }

    /// What the daemon answered to the withdrawal of an exception: why, in a toast, when it
    /// refused.
    pub fn exception_answered(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        if let Some(why) = refused {
            toast(
                Toast::failure("The exception was not withdrawn").detail(why),
                cx,
            );
        }
    }

    /// What the daemon answered to a withdrawal: why, in a toast, when it refused.
    pub fn leave_answered(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        if let Some(why) = refused {
            toast(
                Toast::failure("The write access was not withdrawn").detail(why),
                cx,
            );
        }
    }

    /// The user resumes a paused following, as a message of theirs would: the daemon resumes it,
    /// and the list follows its event.
    pub fn resume_following(&mut self, subscription: &str, cx: &mut Context<Self>) {
        let list = self.subscriptions(cx);
        list.update(cx, |list, cx| list.failed(None, cx));
        self.perform(
            Command::ResumeFollowing {
                session: self.opened.id.clone(),
                subscription: subscription.to_owned(),
            },
            cx,
        );
    }

    /// What the daemon answered to a cancellation or a resume: why, when it refused.
    pub fn subscription_answered(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        let list = self.subscriptions(cx);
        list.update(cx, |list, cx| list.failed(refused, cx));
    }

    /// What the daemon answered to a stop, a restart or a dismissal: why, when it refused, and the
    /// new run when it restarted one, which takes the open command's place. A refused restart is
    /// said by its toast alone.
    pub fn command_answered(&mut self, answer: RunAnswer, cx: &mut Context<Self>) {
        let refused = answer.refusal();
        let RunAnswer {
            act,
            run,
            restarted,
            notice,
            read,
            ..
        } = answer;
        if let Some(read) = read {
            self.restart_read = Some(crate::runs::ChangedRestart {
                run: run.clone(),
                read,
                at: cx.background_executor().now(),
            });
        }
        let mut listed = refused.clone();
        if let (RunAct::Restart, Some(why)) = (act, &refused) {
            toast(
                Toast::failure("The command was not restarted").detail(why.clone()),
                cx,
            );
            listed = None;
            self.command_panel
                .update(cx, |panel, cx| panel.restart_refused(&run, cx));
        }
        if let Some(run) = restarted {
            self.follow_command(&run, cx);
        }
        if let Some(notice) = notice {
            toast(
                Toast::success("The command is now yours").detail(notice),
                cx,
            );
        }
        let list = self.commands(cx);
        list.update(cx, |list, cx| list.failed(listed, cx));
    }

    /// The machine of the conversation shown, by its name; none for this one.
    pub(crate) fn machine_there(&self) -> Option<String> {
        match &self.aside {
            Some(aside) => aside.machine.clone(),
            None => self.machine.clone(),
        }
    }

    /// What the answers to what the conversation shown asks name: the page, or the launch of
    /// another machine it shows (`Shell`).
    pub(crate) fn answers_name(&self) -> String {
        match &self.aside {
            Some(aside) => aside.launch.agent.clone(),
            None => self.opened.id.clone(),
        }
    }

    /// The number of a question the block `piece` asks its machine: its answer finds it by it.
    pub(crate) fn ask_of(&mut self, piece: WeakEntity<MarkdownPiece>) -> u64 {
        self.lines_asked += 1;
        self.blocks_asking.insert(self.lines_asked, piece);
        self.lines_asked
    }

    /// What the machine asked says a block would run.
    pub(crate) fn line_checked(
        &mut self,
        ask: u64,
        read: Result<crate::run_line::LineRead, String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(piece) = self.blocks_asking.remove(&ask) {
            // Kept by the block: one that read the page to draw would be drawn again as it is.
            let machine = self.machine_there();
            piece
                .update(cx, |piece, cx| piece.run_checked(read, machine, cx))
                .ok();
        }
    }

    /// What the daemon answered to the click on a block: its run, whose row unfolds in the Runs
    /// and which the block follows, or why there is none, which the block says.
    pub fn line_started(
        &mut self,
        ask: u64,
        started: Result<String, crate::run_line::NotStarted>,
        cx: &mut Context<Self>,
    ) {
        let Some(piece) = self.blocks_asking.remove(&ask) else {
            return;
        };
        if let Ok(run) = &started {
            self.lines_started.insert(run.clone(), piece.clone());
        }
        piece
            .update(cx, |piece, cx| piece.run_started(started, cx))
            .ok();
        self.sync_run_blocks(cx);
        self.say_lines_ended(cx);
    }

    /// Brings the shell blocks of the conversation up to the runs listed: each follows its last.
    fn sync_run_blocks(&self, cx: &mut Context<Self>) {
        let rows: Vec<runs::CommandRow> = (self.commands(cx).read(cx).rows().iter())
            .filter(|row| row.by_user)
            .cloned()
            .collect();
        if rows.is_empty() {
            return;
        }
        let (_, agent) = self.shown_there();
        self.conversation
            .clone()
            .update(cx, |view, cx| view.runs_changed(&rows, &agent, cx));
    }

    /// The commands started from the page that ended since: a toast each, but for one the user
    /// stopped or whose block, which says it, is in sight.
    fn say_lines_ended(&mut self, cx: &mut Context<Self>) {
        if self.lines_started.is_empty() {
            return;
        }
        let ended: Vec<runs::CommandRow> = (self.commands(cx).read(cx).rows().iter())
            .filter(|row| !row.running() && self.lines_started.contains_key(&row.run))
            .cloned()
            .collect();
        for row in ended {
            let block = self.lines_started.remove(&row.run);
            let now = cx.background_executor().now();
            let in_sight = block
                .and_then(|block| block.upgrade())
                .is_some_and(|block| {
                    let block = block.read(cx).run_block();
                    block.is_some_and(|block| block.in_sight(now))
                });
            if in_sight {
                continue;
            }
            let ending = row.ending();
            let said = match ending {
                Ending::Exited(0) => Toast::success("The command ended"),
                Ending::Stopped(_) => continue,
                _ => Toast::failure(format!("The command failed: {}", ending.said())),
            };
            toast(said.detail(row.line), cx);
        }
    }

    /// The new run of a restart replaces the open command, its row and its output staying drawn
    /// until its own arrive.
    fn follow_command(&mut self, run: &str, cx: &mut Context<Self>) {
        // The new run is of the machine of the one restarted, before its list says it.
        let via = self.via_of(run).or_else(|| self.watching_via.clone());
        self.watch_output(Some(run), via);
        let rows = self.commands(cx).read(cx).rows().to_vec();
        self.command_panel.update(cx, |panel, cx| {
            panel.follow(run, cx);
            panel.set_rows(&rows, cx);
        });
        crate::timings::opened("panel", cx);
        self.run_drawer.update(cx, |drawer, cx| drawer.open(cx));
    }

    /// Reads one more page of the shown agent's conversation, before those shown: the button's
    /// and the scroll's. One page is asked at a time, and one that failed is asked again.
    pub fn show_earlier(&mut self, cx: &mut Context<Self>) {
        let Some(again) = self.conversation.update(cx, |view, cx| view.asking(cx)) else {
            return;
        };
        if !again {
            self.pages += 1;
        }
        // Only the page before the oldest event shown is read, beside the link.
        let view = self.conversation.read(cx);
        let (oldest, told_only) = (view.oldest(), view.hides_work());
        let link = match &self.aside {
            Some(aside) => Some(&aside.link),
            None => self.link.as_ref(),
        };
        match (link, oldest) {
            (Some(link), Some(before)) => link.earlier(before, told_only),
            _ => self.relink_shown(),
        }
        cx.notify();
    }

    /// The first page of the shown conversation, which could not be read, is asked again.
    pub fn read_again(&mut self, cx: &mut Context<Self>) {
        self.conversation.update(cx, |view, cx| view.read_again(cx));
        self.relink_shown();
        cx.notify();
    }

    /// How many pages of the shown conversation are asked for.
    pub fn pages(&self) -> usize {
        self.pages
    }

    /// The user chose an agent's conversation: the root's, with the composer, or a sub-agent's,
    /// read only. The window's history keeps the choice.
    pub fn select(&mut self, agent: &str, cx: &mut Context<Self>) {
        self.show(agent, cx);
        cx.emit(Chose(agent.to_owned()));
    }

    /// [`SessionPage::select`], for the window's history going back to a place: it does not
    /// record it again.
    /// Opened from the row of another machine's session: its header, its conversation and its
    /// composer enter staggered, as a page that shows up.
    pub fn arrive(&mut self, cx: &mut Context<Self>) {
        if !self.arrived {
            self.arrived = true;
            cx.notify();
        }
    }

    pub fn show(&mut self, agent: &str, cx: &mut Context<Self>) {
        self.drawer.update(cx, |drawer, cx| drawer.close(cx));
        let aside = self.aside.take().is_some();
        // An agent that left the tree has no conversation to show: the session's is. Before the
        // tree is read nothing is known, and `set_tree` looks again.
        let known = self.tree.is_empty() || self.tree.iter().any(|a| a.id == agent);
        let agent = match known {
            true => agent.to_owned(),
            false => self.opened.id.clone(),
        };
        self.unchecked = self.tree.is_empty() && agent != self.opened.id;
        if self.shown == agent && !aside {
            return;
        }
        let agent = agent.as_str();
        self.shown = agent.to_owned();
        self.pages = 1;
        let parent = self.parent_of(agent).map(|p| self.said_name(&p));
        let (page, name) = (cx.entity().downgrade(), self.said_name(agent));
        let shown = self.shown.clone();
        let project = self.opened.project.clone();
        self.conversation =
            cx.new(|cx| ConversationView::new(page, &shown, name, parent, project, cx));
        self.rail
            .update(cx, |rail, cx| rail.set_selected(agent.to_owned(), cx));
        self.sync_pending(cx);
        self.relink();
        self.refresh_conversation(cx);
        cx.notify();
    }

    /// Shows `launch`, an agent the session launched on another machine than the page's, as an
    /// agent of its own tree is shown (#1537): the panel stays, its conversation is read on its
    /// machine (`asks` and `follow` are that machine's), and Stop goes there.
    pub fn show_launch(
        &mut self,
        machine: Option<String>,
        launch: Launch,
        (asks, follow): (crate::actions::Actions, Follow),
        cx: &mut Context<Self>,
    ) {
        if self
            .aside
            .as_ref()
            .is_some_and(|aside| aside.launch == launch)
        {
            return;
        }
        self.launches
            .insert(launch.key.clone(), (machine.clone(), launch.clone()));
        self.drawer.update(cx, |drawer, cx| drawer.close(cx));
        self.unchecked = false;
        self.shown = launch.key.clone();
        self.pages = 1;
        self.read = false;
        let parent = Some(self.said_name(&launch.launcher));
        let page = cx.entity().downgrade();
        let (shown, name, project) = (
            launch.key.clone(),
            launch.title.clone(),
            self.opened.project.clone(),
        );
        self.conversation =
            cx.new(|cx| ConversationView::new(page, &shown, name, parent, project, cx));
        self.rail
            .update(cx, |rail, cx| rail.set_selected(shown.clone(), cx));
        // Its runs name it by its id on its machine, not by its row's key: they stay listed while
        // it is shown, as those of a session of this machine do.
        self.commands(cx)
            .update(cx, |list, cx| list.show_agent(&launch.agent, cx));
        let link = session_link::spawn_conversation(
            follow.connect.clone(),
            follow.updates.clone(),
            launch.agent.clone(),
            follow.ghost.clone(),
            follow.heard.clone(),
        );
        // What the link before said of its own follow is no longer what is shown.
        self.behind = None;
        self.unread.remove(&Reader::Aside);
        let key = launch.key.clone();
        self.aside = Some(Aside {
            launch,
            machine,
            asks,
            follow,
            link,
            agent: None,
            decisions: HashMap::new(),
        });
        self.refresh_conversation(cx);
        cx.emit(Chose(key));
        cx.notify();
    }

    /// The launch of another machine the page showed under `key`, and its machine: the window's
    /// history shows it again.
    pub fn launch_shown(&self, key: &str) -> Option<(Option<String>, Launch)> {
        self.launches.get(key).cloned()
    }

    /// Whether an answer of `machine` (`None`: this one) about `session` is for what the page
    /// shows in its place: the launch of another machine than its own it shows.
    pub fn shows_launch(&self, machine: Option<&str>, session: &str) -> bool {
        self.aside.as_ref().is_some_and(|aside| {
            aside.machine.as_deref() == machine && aside.launch.agent == session
        })
    }

    /// `machine` is no longer the user's: a launch of it shown gives its place to the root, and
    /// the history finds none of it.
    pub fn forget_launches_of(&mut self, machine: &str, cx: &mut Context<Self>) {
        self.launches
            .retain(|_, (of, _)| of.as_deref() != Some(machine));
        if self
            .aside
            .as_ref()
            .is_some_and(|aside| aside.machine.as_deref() == Some(machine))
        {
            let root = self.opened.id.clone();
            self.show(&root, cx);
        }
    }

    /// The actions that reach the agent shown, and its id there: those of its machine for a
    /// launch of another machine, the page's own otherwise.
    pub(crate) fn shown_there(&self) -> (&crate::actions::Actions, String) {
        match &self.aside {
            Some(aside) => (&aside.asks, aside.launch.agent.clone()),
            None => (&self.asks, self.shown.clone()),
        }
    }

    /// The decisions the conversation shown says.
    fn decisions_shown(&mut self) -> &mut HashMap<u64, String> {
        match &mut self.aside {
            Some(aside) => &mut aside.decisions,
            None => &mut self.decisions,
        }
    }

    /// What the machine of the agent shown answered to its Stop: a refusal is said.
    pub fn stop_answered(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        if let Some(why) = refused {
            toast(Toast::failure(NOT_STOPPED).detail(why), cx);
        }
    }

    /// A new link for the conversation shown: the page's own, or the one of the launch of another
    /// machine it shows.
    fn relink_shown(&mut self) {
        let Some(aside) = &mut self.aside else {
            self.relink();
            return;
        };
        self.read = false;
        aside.link = session_link::spawn_conversation(
            aside.follow.connect.clone(),
            aside.follow.updates.clone(),
            aside.launch.agent.clone(),
            aside.follow.ghost.clone(),
            aside.follow.heard.clone(),
        );
        self.behind = None;
        self.unread.remove(&Reader::Aside);
    }

    /// The line that says what of the page could not be read, and why; first, that a request
    /// waits for the user which the page could not show, and where it is answered.
    pub fn unread_line(&self) -> Option<SharedString> {
        // A link that is gone says nothing any more.
        let unread: Vec<(Option<&str>, &session_link::Unread)> = self
            .unread
            .iter()
            .filter_map(|(reader, unread)| {
                let machine = match reader {
                    Reader::Page => self.machine.as_deref(),
                    Reader::Aside => self.aside.as_ref()?.machine.as_deref(),
                    Reader::Launch(key) => self.watches.get(key)?.machine.as_deref(),
                };
                Some((machine, unread))
            })
            .collect();
        let mut said = Vec::new();
        for (machine, unread) in unread.iter().filter(|(_, unread)| unread.waiting > 0) {
            let waits = match unread.waiting {
                1 => "1 request waits for you and could not be shown".to_owned(),
                n => format!("{n} requests wait for you and could not be shown"),
            };
            let on = machine.map_or(String::new(), |machine| format!(" on {machine}"));
            said.push(format!("{waits}: answer with `flottille approvals`{on}."));
        }
        let parts: Vec<_> = unread.iter().flat_map(|(_, u)| &u.parts).collect();
        if let Some((_, why)) = parts.first() {
            let mut names: Vec<&str> = parts.iter().map(|(part, _)| *part).collect();
            names.dedup();
            said.push(format!("Not read here: {} ({why})", names.join(", ")));
        }
        (!said.is_empty()).then(|| said.join(" ").into())
    }

    /// What could not be read is asked again, that alone, by the link that asked it: the
    /// conversation stays as it is, and the line until it is read.
    pub fn read_parts_again(&self) {
        for reader in self.unread.keys() {
            let link = match reader {
                Reader::Page => self.link.as_ref(),
                Reader::Aside => self.aside.as_ref().map(|aside| &aside.link),
                Reader::Launch(key) => self.watches.get(key).map(|watch| &watch.link),
            };
            if let Some(link) = link {
                link.again();
            }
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

    /// What the daemon answered to a ticket linked from the rail: the rail says why when it was
    /// refused.
    pub fn ticket_linked(
        &mut self,
        project: &str,
        name: &str,
        refused: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.opened.project == project && self.opened.place.as_deref() == Some(name) {
            self.rail
                .update(cx, |rail, cx| rail.ticket_answered(refused, window, cx));
        }
    }

    /// The titles of the sessions that live in the place this one does and have not ended, this
    /// one included: its workspace is not removed while they work in it.
    fn living_here(&self, cx: &App) -> Vec<String> {
        let Some(shell) = self.shell.upgrade() else {
            return Vec::new();
        };
        shell
            .read(cx)
            .snapshot()
            .sessions_in(&self.opened.project, &self.opened.place)
            .filter(|session| !session.ended)
            .map(|session| session.title.clone())
            .collect()
    }

    /// What the daemon answered to a workspace's removal: the rail says it when the workspace is
    /// this session's.
    pub fn removal_answered(
        &mut self,
        project: &str,
        name: &str,
        refused: Option<&str>,
        done: Removed<'_>,
        cx: &mut Context<Self>,
    ) {
        if self.opened.project == project && self.opened.place.as_deref() == Some(name) {
            self.rail
                .update(cx, |rail, cx| rail.removal_answered(refused, done, cx));
        }
    }

    /// What the page's link read or saw; what an older link sends is not for it. The pieces of a
    /// reply or a thought, which come many times a second, wait for the window's next tick and are
    /// shown in its one frame; anything else is taken at once, after the pieces before it.
    pub fn apply(&mut self, token: u64, update: SessionUpdate, cx: &mut Context<Self>) {
        if let SessionUpdate::Live(event) = &update
            && matches!(event.name.as_str(), "agent.message" | "agent.thought")
        {
            self.pieces.push((token, update));
            if self.written.is_none() {
                let tick = clock::until_tick(cx);
                self.written = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(tick).await;
                    this.update(cx, |this, cx| this.take_pieces(cx)).ok();
                }));
            }
            return;
        }
        self.take_pieces(cx);
        self.take(token, update, cx);
    }

    /// The pieces that waited for the tick are taken, in their order.
    pub fn take_pieces(&mut self, cx: &mut Context<Self>) {
        // This may be that very task: detached, not dropped, which would cancel it as it runs.
        if let Some(written) = self.written.take() {
            written.detach();
        }
        if !self.pieces.is_empty() {
            crate::timings::ticked([WRITING], cx);
        }
        for (token, piece) in std::mem::take(&mut self.pieces) {
            self.take(token, piece, cx);
        }
    }

    fn take(&mut self, token: u64, update: SessionUpdate, cx: &mut Context<Self>) {
        if let SessionUpdate::BrowserLive(news) = update {
            if self.live_token == token {
                let list = self.browsers(cx);
                list.update(cx, |list, cx| list.heard(news, cx));
            }
            return;
        }
        if let Some(key) = self
            .watches
            .iter()
            .find(|(_, w)| w.link.token() == token)
            .map(|(key, _)| key.clone())
        {
            return self.apply_watch(&key, update, cx);
        }
        let aside = self
            .aside
            .as_ref()
            .is_some_and(|aside| aside.link.token() == token);
        if !aside && self.token() != Some(token) {
            return;
        }
        if let SessionUpdate::Unread(unread) = update {
            let reader = if aside { Reader::Aside } else { Reader::Page };
            self.unread.insert(reader, unread);
            cx.notify();
            return;
        }
        let conversation = matches!(
            update,
            SessionUpdate::History { .. }
                | SessionUpdate::Earlier { .. }
                | SessionUpdate::EarlierFailed(_)
                | SessionUpdate::HistoryFailed(_)
                | SessionUpdate::Behind(_)
                | SessionUpdate::Live(_)
        );
        // While a launch of another machine is shown, its link fills the conversation; it says
        // nothing else of the page but its state.
        if aside {
            match update {
                SessionUpdate::Ghost(updates) => {
                    for update in updates {
                        self.apply(token, update, cx);
                    }
                    return;
                }
                SessionUpdate::Tree(tree) => {
                    self.forget_answered_folds(&tree, cx);
                    let Some(aside) = &mut self.aside else {
                        return;
                    };
                    let agent = tree
                        .iter()
                        .find(|agent| agent.id == aside.launch.agent)
                        .or(tree.first())
                        .cloned();
                    if aside.agent != agent {
                        aside.agent = agent;
                        self.refresh_conversation(cx);
                        self.ask_dock.update(cx, |dock, cx| dock.ask_again(cx));
                        cx.notify();
                    }
                    return;
                }
                _ if !conversation => return,
                _ => {}
            }
        } else if conversation && self.aside.is_some() {
            return;
        }
        match update {
            SessionUpdate::Ghost(updates) => {
                for update in updates {
                    match update {
                        // What it last held may be of before a question: it forgets no fold.
                        SessionUpdate::Tree(tree) => self.set_tree(tree, cx),
                        update => self.apply(token, update, cx),
                    }
                }
            }
            // Taken above.
            SessionUpdate::BrowserLive(_) => {}
            SessionUpdate::Tree(tree) => {
                self.forget_answered_folds(&tree, cx);
                self.set_tree(tree, cx)
            }
            SessionUpdate::History { events, earlier } => {
                self.histories += 1;
                self.read = true;
                // The dock learns that what waits now waited at the opening.
                self.ask_dock.update(cx, |dock, cx| dock.ask_again(cx));
                for event in &events {
                    self.note_decision(event);
                }
                if self.shown == self.opened.id {
                    for event in &events {
                        self.note_read(event, cx);
                    }
                }
                // What the root's cache last said, in the latest events.
                for event in &events {
                    self.cache_news(event, cx);
                }
                self.fold(events, earlier, cx);
                self.shown_started(false, cx);
                self.seek_quoted(cx);
            }
            SessionUpdate::Earlier { events, earlier } => {
                // What newer events decided stands.
                let known = self.decisions_shown().clone();
                for event in &events {
                    self.note_decision(event);
                }
                self.decisions_shown().extend(known);
                let mut events = events;
                let shown = self.conversation.update(cx, |view, _| view.take_events());
                events.extend(shown);
                self.fold(events, earlier, cx);
                self.seek_quoted(cx);
            }
            SessionUpdate::EarlierFailed(why) => {
                self.conversation
                    .update(cx, |view, cx| view.load_failed(why, cx));
            }
            SessionUpdate::Behind(why) => {
                let why = why.map(|why| SharedString::from(format!("{BEHIND}: {why}")));
                if self.behind != why {
                    self.behind = why;
                    cx.notify();
                }
            }
            // Taken above.
            SessionUpdate::Unread(_) => {}
            SessionUpdate::HistoryFailed(why) => {
                self.shown_started(true, cx);
                // A page asked for says why at its line; the first read, in place of the rows.
                match self.pages > 1 {
                    true => self
                        .conversation
                        .update(cx, |view, cx| view.load_failed(why, cx)),
                    false => self
                        .conversation
                        .update(cx, |view, cx| view.unread(why, cx)),
                }
            }
            // One row added or drawn again: nothing else is looked at.
            SessionUpdate::Live(event) => {
                self.note_decision(&event);
                if self.shown == self.opened.id {
                    self.sending_left(&event, cx);
                    self.note_read(&event, cx);
                }
                self.cache_news(&event, cx);
                // What the agent says under a document that hides it.
                let said = match event.name.as_str() {
                    "agent.told" | "agent.asked" | "agent.document_handed" => true,
                    "agent.message" => self.bot.is_none(),
                    _ => false,
                };
                if said {
                    self.documents.update(cx, |page, cx| page.hear(cx));
                }
                let (conversation, this) = (self.conversation.clone(), &*self);
                conversation.update(cx, |view, cx| {
                    let new = event.seq > view.model.last_seq();
                    let changes = view.model.apply(&event);
                    if new {
                        view.events.push(view.model.kept(event.clone()));
                    }
                    view.changed(&changes, this, cx);
                });
                if event.name == "agent.tool_call" {
                    self.sync_command_cards(cx);
                }
                self.note_activity(cx);
                if matches!(
                    event.name.as_str(),
                    "agent.prompted" | "agent.tool_served" | "agent.tool_call"
                ) {
                    self.fetch_pictures(cx);
                }
                self.shown_started(false, cx);
            }
            SessionUpdate::Requests(requests) => {
                self.requests = requests.into_iter().map(|r| (r.number, r)).collect();
                // The rail's cards do not wait for the conversation to be read.
                self.refresh_conversation(cx);
                self.follow_removal(cx);
            }
            // Read after the requests.
            SessionUpdate::VaultAsks(asks) => {
                self.vault_asks = asks;
                self.refresh_conversation(cx);
                self.sight_asks(cx);
                // None waits any more: a later one is not what the user came for.
                self.seeking.set(false);
            }
            SessionUpdate::Decided { number, decision } => {
                self.decisions.insert(number, decision);
                self.refresh_conversation(cx);
            }
            SessionUpdate::Place(facts) => {
                self.rail
                    .update(cx, |rail, cx| rail.set_place(facts.map(|facts| *facts), cx));
            }
            SessionUpdate::PlaceForge(forge) => {
                self.rail.update(cx, |rail, cx| rail.set_forge(forge, cx));
            }
            SessionUpdate::PlaceTicket(ticket) => {
                self.rail.update(cx, |rail, cx| rail.set_ticket(ticket, cx));
            }
            SessionUpdate::Commands(rows) => {
                self.own_commands = rows;
                self.sync_commands(cx);
            }
            SessionUpdate::Subscriptions(rows) => {
                let list = self.subscriptions(cx);
                list.update(cx, |list, cx| list.set(rows, cx));
            }
            SessionUpdate::Browsers(cards) => {
                self.own_browsers = cards;
                self.sync_browsers(cx);
            }
            SessionUpdate::Leaves(rows) => {
                let list = self.leaves(cx);
                list.update(cx, |list, cx| list.set(rows, cx));
            }
            SessionUpdate::Exceptions(rows) => {
                let list = self.exceptions(cx);
                list.update(cx, |list, cx| list.set(rows, cx));
            }
            SessionUpdate::CommandOutput(output) => {
                self.command_panel
                    .update(cx, |panel, cx| panel.set(*output, cx));
            }
            SessionUpdate::OptionsRefused(reason) => {
                let options = self.reply.read(cx).options.clone();
                options.update(cx, |options, cx| options.refused(reason, cx));
            }
            SessionUpdate::Documents { documents, untold } => {
                self.untold = untold;
                self.documents
                    .update(cx, |page, cx| page.set(documents, cx));
                cx.notify();
            }
            SessionUpdate::DocumentCopies(copies) => {
                self.documents
                    .update(cx, |page, cx| page.set_copies(copies, cx));
            }
            SessionUpdate::BotListens(listens) => {
                self.bot_listens
                    .update(cx, |list, cx| list.set(listens, cx));
            }
            // The list at the top reads them, and each task's card in the conversation.
            SessionUpdate::BotTasks(tasks) => {
                let list = self.bot_tasks.clone();
                list.update(cx, |list, cx| list.set(tasks, cx));
                self.conversation
                    .update(cx, |conversation, cx| conversation.tasks_changed(&list, cx));
            }
        }
    }

    /// What the link of a launch of another machine of the tree read there: its tree and the
    /// requests it asked the user; its conversation is read where it is shown.
    fn apply_watch(&mut self, key: &str, update: SessionUpdate, cx: &mut Context<Self>) {
        let Some(watch) = self.watches.get_mut(key) else {
            return;
        };
        match update {
            SessionUpdate::Ghost(updates) => {
                for update in updates {
                    self.apply_watch(key, update, cx);
                }
                return;
            }
            SessionUpdate::Unread(unread) => {
                self.unread.insert(Reader::Launch(key.to_owned()), unread);
                cx.notify();
                return;
            }
            SessionUpdate::Tree(tree) => watch.tree = tree,
            SessionUpdate::Requests(requests) => {
                watch.requests = requests.into_iter().map(|r| (r.number, r)).collect();
            }
            SessionUpdate::VaultAsks(asks) => watch.vault_asks = asks,
            SessionUpdate::Browsers(cards) => {
                watch.browsers = cards;
                self.sync_browsers(cx);
                return;
            }
            // A task the user ran in its place there is no run of the page's tree: the page lists
            // the user's of its own place.
            SessionUpdate::Commands(rows) => {
                watch.commands = rows.into_iter().filter(|r| !r.agent.is_empty()).collect();
                self.sync_commands(cx);
                return;
            }
            SessionUpdate::CommandOutput(output) => {
                if self.watching_via.as_deref() == Some(key) {
                    self.command_panel
                        .update(cx, |panel, cx| panel.set(*output, cx));
                }
                return;
            }
            _ => return,
        }
        self.refresh_conversation(cx);
        self.sync_run_names(cx);
    }

    /// The rail's Runs and the drawer: the runs the page's own link read, then those of the
    /// launches of other machines of its tree, read there (#1907, "Machines are one").
    fn sync_commands(&mut self, cx: &mut Context<Self>) {
        let mut rows = self.own_commands.clone();
        let mut machines = runs::Machines::new();
        let mut watched: Vec<(&String, &Watch)> = self.watches.iter().collect();
        watched.sort_by_key(|(key, _)| key.as_str());
        for (_, watch) in watched {
            rows.extend(watch.commands.iter().cloned());
            // Its address is of its machine, not of the one the page shows.
            machines.extend(
                (watch.commands.iter()).map(|row| (row.run.clone(), watch.machine.clone())),
            );
        }
        self.command_panel.update(cx, |panel, cx| {
            panel.set_rows(&rows, cx);
            panel.set_machines(machines.clone(), cx);
        });
        let list = self.commands(cx);
        list.update(cx, |list, cx| {
            list.set(rows, cx);
            list.set_machines(machines, cx);
        });
        self.sync_command_cards(cx);
        self.sync_run_names(cx);
        self.say_lines_ended(cx);
    }

    /// How the runs and their drawer say who started each, and under whom each agent is, as the
    /// rail does: the root is the conversation, a launch of another machine of the tree is said
    /// by its title, its machine's state after it while that machine is off, and is under the
    /// agent of the tree that launched it (#1887, #1907). The runs of such a launch, while its
    /// machine is off, are held: no Stop or Restart reaches them (#1974).
    fn sync_run_names(&mut self, cx: &mut Context<Self>) {
        let mut said: HashMap<String, String> = self
            .tree
            .iter()
            .map(|a| match a.parent {
                None => (a.id.clone(), THE_CONVERSATION.to_owned()),
                Some(_) => (a.id.clone(), name_of(a)),
            })
            .collect();
        let mut parents: HashMap<String, String> = self
            .tree
            .iter()
            .filter_map(|a| Some((a.id.clone(), a.parent.clone()?)))
            .collect();
        let remote = self.remote(cx);
        // The runs of a launch whose machine is off are as it last said them: read-only.
        let mut held = HashSet::new();
        for (key, watch) in &self.watches {
            let off = remote
                .iter()
                .find(|remote| &remote.key == key && remote.offline)
                .map(|remote| format!(" · {} · {}", remote.machine, remote.state));
            if off.is_some() {
                held.extend(watch.commands.iter().map(|row| row.run.clone()));
            }
            let off = off.as_deref().unwrap_or_default();
            said.insert(watch.agent.clone(), format!("{}{off}", watch.title));
            parents.insert(watch.agent.clone(), watch.caller.clone());
            for agent in watch.tree.iter().filter(|a| a.id != watch.agent) {
                said.insert(agent.id.clone(), format!("{}{off}", name_of(agent)));
                if let Some(parent) = &agent.parent {
                    parents.insert(agent.id.clone(), parent.clone());
                }
            }
        }
        let list = self.commands(cx);
        list.update(cx, |list, cx| {
            list.set_names(said.clone(), cx);
            list.set_parents(parents, cx);
            list.set_held(held.clone(), cx);
        });
        let session = Some(self.opened.title.clone());
        self.command_panel.update(cx, |panel, cx| {
            panel.set_names(said, session, cx);
            panel.set_held(held, cx);
        });
    }

    /// The rail's Browser section: the browsers of the page's own machine, and those the children
    /// of its tree on other machines drive there, each marked with where it is asked (`via`).
    fn sync_browsers(&mut self, cx: &mut Context<Self>) {
        // A tab no agent of the root's own acted in is a child's, under its name (#1937).
        let root = self.opened.id.clone();
        let tree = self.tree.clone();
        let child_of = |agents: &[String]| -> Option<String> {
            if agents.is_empty() || agents.contains(&root) {
                return None;
            }
            let named = agents
                .iter()
                .find_map(|id| tree.iter().find(|agent| &agent.id == id));
            Some(match named {
                Some(agent) => name_of(agent),
                None => format!("agent {}", agents[0]),
            })
        };
        let mut cards: Vec<_> = self
            .own_browsers
            .iter()
            .cloned()
            .map(|mut card| {
                card.machine = self.machine.clone();
                card.grouped(child_of);
                card
            })
            .collect();
        let mut watched: Vec<(&String, &Watch)> =
            self.watches.iter().filter(|(_, w)| w.child).collect();
        watched.sort_by_key(|(key, _)| key.as_str());
        for (key, watch) in watched {
            // The child launched there, whose tree drives them: its heading.
            let title = match watch.title.trim() {
                "" => format!("agent {}", watch.agent),
                title => title.to_owned(),
            };
            cards.extend(watch.browsers.iter().cloned().map(|mut card| {
                card.via = Some(key.clone());
                card.machine = watch.machine.clone();
                card.grouped(|_| Some(title.clone()));
                card
            }));
        }
        let list = self.browsers(cx);
        list.update(cx, |list, cx| list.set(cards, cx));
    }

    /// Keeps a link to each launch of another machine of the tree while the page is open, and
    /// lets go of those that left: their requests wait in the rail as those of a launch of the
    /// page's own machine do (#1696, "Machines are one").
    fn sync_watches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = self.remote(cx);
        let before = self.watches.len();
        self.watches
            .retain(|key, _| wanted.iter().any(|remote| &remote.key == key));
        if self.watches.len() != before {
            self.refresh_conversation(cx);
            self.sync_browsers(cx);
            self.sync_commands(cx);
            // The drawer of a run of a launch that left has nothing to read any more.
            if self
                .watching_via
                .as_ref()
                .is_some_and(|key| !self.watches.contains_key(key))
            {
                self.close_command(cx);
            }
        }
        let missing: Vec<crate::model::RemoteAgent> = wanted
            .into_iter()
            .filter(|remote| {
                !self.watches.contains_key(&remote.key)
                    && !self.opening_watches.contains(&remote.key)
            })
            .collect();
        if missing.is_empty() {
            return;
        }
        self.opening_watches
            .extend(missing.iter().map(|remote| remote.key.clone()));
        let shell = self.shell.clone();
        cx.defer_in(window, move |this, _, cx| {
            let mut made = false;
            for remote in missing {
                this.opening_watches.remove(&remote.key);
                let machine = (!remote.here).then(|| remote.machine.clone());
                // Made once that machine can be reached: the page is drawn again then.
                let Ok(Some((asks, follow))) = shell.update(cx, |shell, cx| {
                    (shell.can_reach(machine.as_deref(), cx))
                        .then(|| shell.reach_of(machine.clone()))
                }) else {
                    continue;
                };
                let link = session_link::spawn_requests(
                    follow.connect.clone(),
                    follow.updates.clone(),
                    remote.agent.clone(),
                    follow.ghost.clone(),
                    follow.heard.clone(),
                );
                let watch = Watch {
                    connect: follow.connect.clone(),
                    machine,
                    agent: remote.agent.clone(),
                    title: remote.title.clone(),
                    asks,
                    link,
                    tree: Vec::new(),
                    requests: HashMap::new(),
                    vault_asks: Vec::new(),
                    decisions: HashMap::new(),
                    child: remote.kind == "child",
                    browsers: Vec::new(),
                    caller: remote.caller.clone(),
                    commands: Vec::new(),
                };
                this.watches.insert(remote.key.clone(), watch);
                made = true;
            }
            // None made, nothing to draw again: the shell draws the page once the key is read.
            if made {
                cx.notify();
            }
        });
    }

    /// Makes the shown conversation's rows from its events read, oldest first: what the page
    /// opened on, or an earlier page with the events shown after it.
    fn fold(
        &mut self,
        events: Vec<flottille_protocol::Event>,
        earlier: bool,
        cx: &mut Context<Self>,
    ) {
        // The requests another agent of the tree asked are not in this one's events:
        // each is placed at the time it was asked.
        let placed = self
            .placed_here()
            .into_iter()
            .filter_map(|number| self.request(&self.shown_key(number)))
            .map(|r| (r.created_at, r.number))
            .collect();
        let launched_before = earlier && self.has_children();
        let follow = self.pages == 1;
        let (conversation, this) = (self.conversation.clone(), &*self);
        conversation.update(cx, |view, cx| {
            let read = Read {
                events,
                earlier,
                placed,
                launched_before,
                follow,
            };
            view.rebuild(read, this, cx)
        });
        self.refresh_conversation(cx);
        self.sync_command_cards(cx);
        self.note_activity(cx);
        self.fetch_pictures(cx);
    }

    /// The user answers a request from its card in the rail: Allow or Deny. The daemon's answer
    /// comes back to [`SessionPage::answered`].
    /// `steps`: for a workspace's removal, the teardown steps the user left checked, and for its
    /// creation, the setup steps; those the request checked when none.
    pub fn answer(
        &mut self,
        key: RequestKey,
        answer: Answer,
        steps: Option<Vec<String>>,
        words: Option<String>,
        _: &mut Context<Self>,
    ) {
        let Some((asks, session)) = self.answering(&key) else {
            return;
        };
        asks.send(Command::Answer {
            session,
            number: key.number,
            answer,
            steps,
            words,
        });
    }

    /// Allow on a held launch that needs files: they are made and shared from `from_step` on,
    /// then the launch is allowed. Each step comes back to [`SessionPage::allowing`], the
    /// approval to [`SessionPage::answered`].
    pub fn allow_sharing(
        &mut self,
        key: RequestKey,
        needs: crate::waiting::Needs,
        from_step: usize,
        _: &mut Context<Self>,
    ) {
        let words = self.request(&key).and_then(|r| r.words.clone());
        let Some((asks, session)) = self.answering(&key) else {
            return;
        };
        asks.send(Command::AllowSharing {
            session,
            number: key.number,
            needs,
            from_step,
            words,
        });
    }

    /// Allow on an agent's change of About you for all machines: the device signs `about.share`
    /// with the card's `fields`, then the request is allowed. The answer comes back to
    /// [`SessionPage::answered`].
    pub fn allow_about(
        &mut self,
        key: RequestKey,
        fields: Vec<(String, String)>,
        _: &mut Context<Self>,
    ) {
        let words = self.request(&key).and_then(|r| r.words.clone());
        let Some((asks, session)) = self.answering(&key) else {
            return;
        };
        asks.send(Command::AllowAbout {
            session,
            number: key.number,
            fields,
            words,
            aimed: false,
        });
    }

    /// A step of an Allow that shares files, for its card.
    pub fn allowing(
        &mut self,
        key: RequestKey,
        at: Option<usize>,
        step: crate::waiting::Step,
        why: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let waiting = self.waiting(cx);
        waiting.update(cx, |waiting, cx| waiting.allowing(key, at, step, why, cx));
    }

    /// What the daemon answered to an answer given on a card.
    pub fn answered(
        &mut self,
        key: RequestKey,
        decision: Option<String>,
        refused: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let waiting = self.waiting(cx);
        if decision.as_deref() == Some("once")
            && let Some(files) = waiting.read(cx).shared(&key)
        {
            self.shared.insert(key.clone(), files);
        }
        // The decision is the request's of its own machine, whatever the page shows now.
        if let Some(decision) = decision {
            let number = key.number;
            match &key.origin {
                Origin::Page => {
                    self.decisions.insert(number, decision);
                }
                Origin::Machine(machine) => {
                    for watch in self.watches.values_mut() {
                        if &watch.machine == machine {
                            watch.decisions.insert(number, decision.clone());
                        }
                    }
                    if let Some(aside) = self.aside.as_mut().filter(|a| &a.machine == machine) {
                        aside.decisions.insert(number, decision);
                    }
                }
            }
        }
        waiting.update(cx, |waiting, cx| waiting.answered(key, refused, cx));
        self.refresh_conversation(cx);
    }

    /// Opens the dialog of an agent's request to write a connection.
    pub fn open_connection_request(&mut self, key: RequestKey, cx: &mut Context<Self>) {
        self.shell
            .update(cx, |shell, cx| match key.origin {
                Origin::Page => shell.open_connection_request(key.number, cx),
                // A launch of another machine's request is read and answered there.
                Origin::Machine(machine) => {
                    shell.open_connection_request_on(key.number, machine, cx)
                }
            })
            .ok();
    }

    /// The conversation's line about a request was clicked: the rail shows its card, at its top.
    pub fn reveal_waiting(&mut self, number: u64, cx: &mut Context<Self>) {
        self.open_rail(cx);
        let key = self.shown_key(number);
        self.rail.update(cx, |rail, cx| rail.reveal(key, cx));
    }

    /// Opens the rail for what waits in it: the drawer of a narrower window, or a bot's column,
    /// which the user may have closed (a session's never is).
    fn open_rail(&self, cx: &mut Context<Self>) {
        if !self.rail_is_column() {
            crate::timings::opened("panel", cx);
            self.drawer.update(cx, |drawer, cx| drawer.open(cx));
            return;
        }
        let Some(bot) = self.bot_id().map(str::to_owned) else {
            return;
        };
        // The shell keeps the choice for the bot, and may be what asks for this: once it is free.
        let (shell, page) = (self.shell.clone(), cx.entity().downgrade());
        cx.defer(move |cx| {
            shell
                .update(cx, |shell, cx| shell.set_bot_rail(&bot, true, cx))
                .ok();
            page.update(cx, |_, cx| cx.notify()).ok();
        });
    }

    /// Brings the first card that waits in sight, now or once it is read. A question docked above
    /// the composer is in sight already: with no card yet, it is what the user came for.
    pub fn seek_waiting(&self, cx: &mut Context<Self>) {
        self.seeking.set(true);
        self.sight_waiting(cx);
        self.sight_asks(cx);
        if self.ask_dock.read(cx).shown().is_some() {
            self.seeking.set(false);
        }
    }

    /// With no request held, a vault entry asked is what the user came for: the rail opens on it.
    fn sight_asks(&self, cx: &mut Context<Self>) {
        let waiting = self.waiting(cx);
        if self.seeking.get() && waiting.read(cx).asks().next().is_some() {
            self.seeking.set(false);
            self.open_rail(cx);
            waiting.update(cx, |waiting, cx| waiting.unfold(cx));
        }
    }

    fn sight_waiting(&self, cx: &mut Context<Self>) {
        if !self.seeking.get() {
            return;
        }
        let first = self.waiting(cx).read(cx).cards().first().cloned();
        if let Some(card) = first {
            self.seeking.set(false);
            self.open_rail(cx);
            self.rail.update(cx, |rail, cx| rail.reveal(card.key, cx));
        }
    }

    /// Show all on a card that is cut: the request is read whole on its machine.
    pub fn show_request(&mut self, key: RequestKey) {
        if let Some((asks, session)) = self.answering(&key) {
            asks.send(Command::ShowRequest {
                session,
                number: key.number,
            });
        }
    }

    /// "Remove…" on the card of a removal that would lose something: its confirmation opens on
    /// what the card says.
    pub fn ask_removal(&mut self, key: RequestKey, cx: &mut Context<Self>) {
        if let Some(card) = self.card(&key) {
            self.removal = Some(Removal {
                key,
                card,
                open: true,
            });
            cx.notify();
        }
    }

    /// The confirmation closes with its request, answered or gone.
    fn follow_removal(&mut self, cx: &mut Context<Self>) {
        let waits = self.removal.as_ref().is_some_and(|removal| {
            self.card(&removal.key)
                .is_some_and(|card| card.decision.is_none())
        });
        if let Some(removal) = self
            .removal
            .as_mut()
            .filter(|removal| removal.open && !waits)
        {
            removal.open = false;
            cx.notify();
        }
    }

    /// Why the confirmation's action waits: the card says something else since it opened, or the
    /// rest of its list was not opened yet.
    fn removal_held(&self, removal: &Removal) -> Option<&'static str> {
        let now = self.card(&removal.key).and_then(|card| card.words);
        if now != removal.card.words {
            return Some(REMOVAL_REWORDED);
        }
        if flottille_protocol::words::loss_groups(removal.card.losses()).is_empty() {
            return Some(REMOVAL_EMPTY);
        }
        let read = self.read_whole.get(&removal.key);
        (removal.card.cut && read.is_none_or(|read| Some(read) != removal.card.words.as_ref()))
            .then_some(REMOVAL_UNREAD)
    }

    /// The confirmation's "Remove and discard": an answer to the words it shows.
    fn confirm_removal(&mut self, cx: &mut Context<Self>) {
        let Some(removal) = self.removal.clone().filter(|removal| removal.open) else {
            return;
        };
        if self.removal_held(&removal).is_some() {
            return;
        }
        if let Some(removal) = &mut self.removal {
            removal.open = false;
        }
        let waiting = self.waiting(cx);
        // The card answers through the page, which is being updated now.
        cx.defer(move |cx| {
            waiting.update(cx, |waiting, cx| {
                waiting.discard(removal.key, removal.card.words, cx)
            });
        });
        cx.notify();
    }

    fn removal_dialog(&self, cx: &mut Context<Self>) -> Option<gpui_design_system::Confirm> {
        let removal = self.removal.clone()?;
        let p = palette(cx);
        let held = self.removal_held(&removal);
        let card = removal.card;
        let named = card
            .asked
            .clone()
            .unwrap_or_else(|| "Remove the workspace".to_owned());
        let groups = flottille_protocol::words::loss_groups(card.losses());
        // What its machine cut is all that is not here; the commits are named in the whole.
        let cut = self.request(&removal.key).map(|request| &request.cut);
        let more = cut
            .and_then(|cut| flottille_protocol::words::show_more(cut, 0))
            .unwrap_or_else(|| "Show all".to_owned());
        let (confirm, cancel, whole, again) = (
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
        );
        let key = removal.key;
        let shown = key.clone();
        Some(
            crate::dialogs::confirm("request-removal", format!("{named}?"), removal.open, cx)
                .action(flottille_protocol::words::DISCARD)
                .refused(held.map(SharedString::from))
                .child(
                    gpui_design_system::ScrollArea::new(
                        "request-removal-losses",
                        &self.removal_scroll,
                        px(320.),
                    )
                    .fading(p.card)
                    .child(crate::waiting::losses_block(
                        ElementId::Name("request-removal-lines".into()),
                        &groups,
                        p,
                    )),
                )
                .child(
                    div()
                        .flex()
                        .gap(space::SM)
                        .child(Button::quiet("request-removal-all", more).on_click(
                            move |_, _, cx| {
                                let key = key.clone();
                                whole.update(cx, |page, _| page.show_request(key)).ok();
                            },
                        ))
                        .child(presence(
                            "request-removal-again-block",
                            held == Some(REMOVAL_REWORDED),
                            Button::quiet("request-removal-again", "Show what it says now")
                                .on_click(move |_, _, cx| {
                                    let key = shown.clone();
                                    again.update(cx, |page, cx| page.ask_removal(key, cx)).ok();
                                }),
                        )),
                )
                .on_confirm(move |_, cx| {
                    confirm.update(cx, |page, cx| page.confirm_removal(cx)).ok();
                })
                .on_cancel(move |_, cx| {
                    cancel
                        .update(cx, |page, cx| {
                            if let Some(removal) = &mut page.removal {
                                removal.open = false;
                                cx.notify();
                            }
                        })
                        .ok();
                }),
        )
    }

    /// The request asked by [`SessionPage::show_request`]: shown whole, or why not on its card.
    pub fn request_shown(
        &mut self,
        key: RequestKey,
        text: Result<(String, Option<String>), String>,
        cx: &mut Context<Self>,
    ) {
        match text {
            Ok((text, words)) => {
                if let Some(words) = words {
                    self.read_whole.insert(key.clone(), words);
                    cx.notify();
                }
                let name = format!("Request #{}", key.number);
                self.text_viewer
                    .update(cx, |viewer, cx| viewer.show_fitting(&name, &text, cx));
            }
            Err(why) => {
                let waiting = self.waiting(cx);
                waiting.update(cx, |waiting, cx| waiting.unshown(key, why, cx));
            }
        }
    }

    /// The text a chip or a card opened, large.
    pub fn text_viewer(&self) -> &Entity<TextViewer> {
        &self.text_viewer
    }

    /// A decision on a request, read from the shown agent's events.
    fn note_decision(&mut self, event: &flottille_protocol::Event) {
        let decision = match event.name.as_str() {
            "approval.decided" => event.data["decision"].as_str(),
            "approval.cancelled" => Some("cancelled"),
            _ => None,
        };
        if let (Some(decision), Some(number)) = (decision, event.data["number"].as_u64()) {
            self.decisions_shown().insert(number, decision.to_owned());
        }
    }

    fn has_children(&self) -> bool {
        self.tree
            .iter()
            .any(|a| a.parent.as_deref() == Some(&self.shown))
    }

    /// Whether a message written to the bot now waits for it to have tidied its memory.
    fn holds_for_memory(&self) -> bool {
        self.tree
            .iter()
            .any(|agent| agent.parent.is_none() && agent.tidying == Some(true))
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

    /// Asks the daemon for the pictures the shown conversation names and has not read yet.
    fn fetch_pictures(&mut self, cx: &mut Context<Self>) {
        let wanted: Vec<String> = self
            .conversation
            .read(cx)
            .blocks()
            .iter()
            .filter_map(|block| match block {
                Block::Message { images, .. } => Some(images.clone()),
                // What a connection's result carried is kept as a message's pictures are.
                Block::Steps { calls } => Some(
                    calls
                        .iter()
                        .flat_map(|call| call.pictures.iter().cloned())
                        .collect(),
                ),
                _ => None,
            })
            .flatten()
            .collect();
        // The pictures of a message that waits are the root's, shown while the root is.
        let queued = self.queued.read(cx);
        let waiting: Vec<String> = match self.shown == queued.session() {
            true => queued
                .messages()
                .iter()
                .flat_map(|m| m.pictures.clone())
                .collect(),
            false => Vec::new(),
        };
        let wanted: Vec<String> = wanted
            .into_iter()
            .chain(waiting)
            .filter(|name| !self.asked_pictures.contains(name))
            .collect();
        for name in wanted {
            self.asked_pictures.insert(name.clone());
            let (asks, session) = self.shown_there();
            asks.send(Command::Image { session, name });
        }
    }

    /// The click on the chip of a sent message's pasted text: its file is read back once (the
    /// daemon gives it as it gives a picture), and opens read-only.
    pub fn open_text(&mut self, file: &str, cx: &mut Context<Self>) {
        if let Some(text) = self.texts.get(file).cloned() {
            self.text_viewer.update(cx, |viewer, cx| {
                viewer.show(flottille_core::pasted::NAME, &text, cx)
            });
            return;
        }
        self.text_wanted = Some(file.to_owned());
        let (asks, session) = self.shown_there();
        let name = file.to_owned();
        asks.send(Command::Image { session, name });
    }

    /// A picture read back from the daemon: the rows that show it draw it. A pasted text comes
    /// the same way, and opens if it is the one asked for.
    pub fn picture_read(&mut self, name: String, image: Option<Picture>, cx: &mut Context<Self>) {
        let wanted = self.text_wanted.as_deref() == Some(name.as_str());
        let Some(image) = image else {
            if wanted {
                self.text_wanted = None;
                toast(Toast::failure("The text could not be opened"), cx);
            }
            return;
        };
        if image.mime == "text/plain" {
            let text: Arc<str> = String::from_utf8_lossy(&image.bytes).into();
            self.texts.insert(name, text.clone());
            if wanted {
                self.text_wanted = None;
                self.text_viewer.update(cx, |viewer, cx| {
                    viewer.show(flottille_core::pasted::NAME, &text, cx)
                });
            }
            return;
        }
        let Some(format) = gpui_kit::ImageFormat::from_mime_type(&image.mime) else {
            return;
        };
        let picture = Arc::new(gpui_kit::Image::from_bytes(format, image.bytes));
        self.pictures.insert(name.clone(), picture.clone());
        self.queued
            .update(cx, |queued, cx| queued.picture_read(&name, picture, cx));
        let rows = self.conversation.read(cx).rows.clone();
        for row in rows {
            let shows = match &*row.read(cx).block {
                Block::Message { images, .. } => images.contains(&name),
                Block::Steps { calls } => calls.iter().any(|call| call.pictures.contains(&name)),
                _ => false,
            };
            if shows {
                row.update(cx, |_, cx| cx.notify());
            }
        }
    }

    /// How many pictures of the shown conversation are read.
    pub fn pictures_read(&self) -> usize {
        self.pictures.len()
    }

    fn set_tree(&mut self, tree: Vec<TreeAgent>, cx: &mut Context<Self>) {
        for agent in &tree {
            let state = self.state_shown(agent);
            match self.statuses.get(&agent.id) {
                Some(status) => {
                    if status.read(cx).state() != state {
                        status.update(cx, |status, cx| status.set(state, cx));
                    }
                }
                None => {
                    let status = cx.new(|_| Status::new(state));
                    self.statuses.insert(agent.id.clone(), status);
                }
            }
        }
        if let Some(root) = tree.iter().find(|a| a.parent.is_none()) {
            let runs = Runs {
                provider: root.provider.clone(),
                model: root.model.clone(),
                effort: root.effort.clone(),
                pending: root.pending.clone(),
                working: root.state == "working",
            };
            let options = self.reply.read(cx).options.clone();
            options.update(cx, |options, cx| options.set_runs(runs, cx));
            let mode = self.reply.read(cx).mode.clone();
            let gate_mode = root.gate_mode.clone();
            mode.update(cx, |mode, cx| mode.set_mode(gate_mode, cx));
            let pinned = root.pinned;
            self.rail.update(cx, |rail, cx| rail.set_pinned(pinned, cx));
            let running = root.state == "working";
            let images = root.images;
            let queued = root.queued.clone();
            self.queued.update(cx, |list, cx| list.set(queued, cx));
            let tidying = root.tidying;
            self.queued
                .update(cx, |list, cx| list.set_tidying(tidying == Some(true), cx));
            self.conversation
                .update(cx, |view, cx| view.set_tidying(tidying == Some(true), cx));
            let compacting = root.compacting;
            self.queued
                .update(cx, |list, cx| list.set_compacting(compacting, cx));
            self.sync_pending(cx);
            self.fetch_pictures(cx);
            // Between turns, why its last turn failed and its session stayed (`agent.released`,
            // reason `failed`): said once, in the state line.
            let stayed = (root.state == "idle")
                .then(|| root.state_reason.clone())
                .flatten();
            let quota = (state_of(root) == AgentState::Waiting)
                .then_some(root.quota)
                .flatten();
            self.reply.update(cx, |reply, cx| {
                reply.set_quota(quota, cx);
                reply.set_images(images);
                reply.set_stayed(stayed, cx);
                reply.set_tidying(tidying.is_some(), cx);
                reply.set_running(running, cx)
            });
        }
        let names: HashMap<String, String> =
            tree.iter().map(|a| (a.id.clone(), name_of(a))).collect();
        let rows: Vec<RailAgent> = tree
            .iter()
            .filter_map(|agent| {
                let status = self.statuses.get(&agent.id)?.clone();
                Some(RailAgent {
                    id: agent.id.clone(),
                    name: name_of(agent),
                    provider: agent.provider.clone(),
                    model: agent.model.clone(),
                    runs_on: match agent.depth {
                        // The root's row says what the session runs on, its account with it.
                        0 => root_runs_on(&self.providers, agent),
                        _ => runs_on(&self.providers, &agent.provider, agent.model.as_deref()),
                    },
                    model_effort: agent.runs_on.clone(),
                    depth: agent.depth,
                    parent: agent.parent.clone(),
                    ended: matches!(state_of(agent), AgentState::Completed | AgentState::Stopped),
                    context: agent.context,
                    context_tokens: agent.context_tokens,
                    doing: agent.doing.clone(),
                    waits_on_subscription: agent.waiting_on.as_deref() == Some("subscription"),
                    compacting: agent.compacting,
                    out_of_quota: (state_of(agent) == AgentState::Waiting)
                        .then_some(agent.quota)
                        .flatten()
                        .map(|quota| out_of_quota(quota.reset_at)),
                    status,
                    extensions: agent.extensions.clone(),
                    lasting: agent.lasting,
                    place: agent.workspace.clone(),
                    asks: agent.asks.clone(),
                    attention: agent.attention,
                })
            })
            .collect();
        self.rail.update(cx, |rail, cx| rail.set_agents(rows, cx));
        let changed = self.tree != tree;
        let ended = |tree: &[TreeAgent]| {
            tree.iter()
                .find(|a| a.parent.is_none())
                .map(|root| matches!(root.state.as_str(), "ended" | "failed"))
        };
        let (was_ended, now_ended) = (ended(&self.tree), ended(&tree));
        let root = |tree: &[TreeAgent]| older_tools(tree.iter().find(|a| a.parent.is_none()));
        let older_changed = root(&self.tree) != root(&tree);
        // The root's questions, and those each agent it launched asks its launcher.
        let questions = |tree: &[TreeAgent]| {
            tree.iter()
                .map(|a| (a.questions.clone(), a.launcher_questions.clone()))
                .collect::<Vec<_>>()
        };
        let asked_changed = questions(&self.tree) != questions(&tree);
        let was_waiting = self.reloads_after_turn();
        let names_changed = self.tree.iter().map(name_of).ne(tree.iter().map(name_of));
        self.tree = tree;
        self.sync_run_names(cx);
        // A child's tabs are under its name, which the tree gives (#1937).
        if names_changed && !self.own_browsers.is_empty() {
            self.sync_browsers(cx);
        }
        // The line of a reload that waits for the turn comes and goes with the daemon's word.
        if older_changed || was_waiting != self.reloads_after_turn() {
            cx.notify();
        }
        if let Some(now_ended) = now_ended.filter(|now| was_ended != Some(*now)) {
            if was_ended.is_some() {
                // Ended or resumed: what was said before it is over.
                self.resume_error = None;
            }
            if !now_ended {
                self.resuming = false;
            }
            cx.notify();
        }
        if std::mem::take(&mut self.unchecked) && !self.tree.iter().any(|a| a.id == self.shown) {
            let root = self.opened.id.clone();
            self.show(&root, cx);
        }
        if changed {
            let conversation = self.conversation.clone();
            conversation.update(cx, |view, _| view.model.set_names(names));
            self.refresh_conversation(cx);
        } else if asked_changed {
            self.refresh_conversation(cx);
        }
        if asked_changed {
            self.ask_dock.update(cx, |dock, cx| dock.ask_again(cx));
        }
    }

    /// The asks of the agent shown that wait for the user, oldest first, as the dock draws them:
    /// the root's to the user, or those an agent the session launched asked its launcher, which
    /// the user may answer too (#1537). Before its conversation is read, the page cannot say
    /// them: the dock keeps its cards, and drops those the tree says were answered.
    pub(crate) fn asks(&self, cx: &App) -> crate::ask_dock::Asks {
        // An agent the session launched that asks nothing leaves the root's cards as they are.
        let own = self.shown == self.opened.id
            || self
                .shown_questions()
                .is_some_and(|asked| !asked.is_empty());
        let waiting = (self.read && own).then(|| {
            let view = self.conversation.read(cx);
            let mut waiting = Vec::new();
            for &at in &view.specials {
                if let Block::Question {
                    seq,
                    questions,
                    answers,
                    ..
                } = &view.model.blocks()[at]
                    && (self.asking(*seq) || self.given_to(*seq).is_some())
                    // Taken once, then given back by a turn that failed: they are in the
                    // conversation already, and the agent reads them again.
                    && !(answers.is_some() && view.model.took_answers(*seq))
                {
                    waiting.push(crate::ask_dock::Waiting {
                        at,
                        seq: *seq,
                        questions: questions.clone(),
                        when: SharedString::from(view.model.at(at).map(clock).unwrap_or_default()),
                        answers: answers.clone(),
                        taken_back: crate::question_card::sent_as(&self.opened.id, *seq, cx)
                            .is_some_and(|sent| view.model.withdrew(&sent)),
                    });
                }
            }
            // A question an agent the session launched asks its launcher is a line of its
            // conversation, not a card: its card is the tree's, at that line.
            if self.shown != self.opened.id {
                let blocks = view.model.blocks();
                for asked in self.shown_questions().unwrap_or_default() {
                    if waiting.iter().any(|w| w.seq == asked.seq) || blocks.is_empty() {
                        continue;
                    }
                    let at = blocks
                        .iter()
                        .rposition(|block| {
                            matches!(block, Block::Asked { text, .. } if *text == asked.text)
                        })
                        .unwrap_or(blocks.len() - 1);
                    waiting.push(crate::ask_dock::Waiting {
                        at,
                        seq: asked.seq,
                        questions: asked.questions.clone(),
                        when: SharedString::from(view.model.at(at).map(clock).unwrap_or_default()),
                        answers: None,
                        taken_back: false,
                    });
                }
            }
            waiting.sort_by_key(|w| w.at);
            waiting
        });
        let asking = match own {
            true => self.shown_questions(),
            false => self
                .tree
                .iter()
                .find(|a| a.parent.is_none())
                .map(|root| root.questions.as_slice()),
        }
        .map(|questions| questions.iter().map(|q| q.seq).collect());
        let (_, asker) = self.shown_there();
        let folded = self.shell.upgrade();
        crate::ask_dock::Asks {
            waiting,
            asking,
            folded: folded.map_or_else(Vec::new, |shell| shell.read(cx).folded_asks_of(&asker)),
            asker,
            session: self.opened.id.clone(),
            title: self.opened.title.clone(),
            read: self.read,
        }
    }

    /// What stands over the composer, as the page has it now.
    fn says(&self) -> crate::ask_dock::Says {
        crate::ask_dock::Says {
            conversation: self.conversation.clone(),
            starting: self.starting.clone(),
            behind: self.behind.clone(),
            unread: self.unread_line(),
            checks: crate::extensions::review::waiting_for(&self.tree, &self.shown)
                .map(SharedString::from),
            narrow: self.layout == Layout::Narrow,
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

    /// The dock of the asks that wait.
    pub fn ask_dock(&self) -> &Entity<crate::ask_dock::AskDock> {
        &self.ask_dock
    }

    /// The line of an ask in the conversation: the focus goes to its card in the dock.
    pub fn summon_ask(&mut self, seq: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_dock
            .update(cx, |dock, cx| dock.summon(seq, window, cx));
    }

    /// The user answers the ask of `seq` from its card, one answer per question: the daemon
    /// sends the root one message quoting each (`agent.answer`).
    pub fn answer_question(
        &mut self,
        seq: u64,
        answers: Vec<flottille_core::question::Answer>,
        _: &mut Context<Self>,
    ) {
        let (asks, session) = self.shown_there();
        asks.send(Command::AnswerQuestion {
            session,
            seq,
            answers,
        });
    }

    /// What the daemon answered to the answer of the question of `seq`.
    pub fn question_answered(
        &mut self,
        seq: u64,
        refused: Option<String>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let answer = self.ask_dock.read(cx).card(seq, cx).cloned();
        if let Some(answer) = answer {
            answer.update(cx, |answer, cx| answer.answered(refused, cx));
        }
    }

    /// Whether the session waits for the answer of its pilot, as the daemon says it.
    fn waits_on_pilot(&self) -> bool {
        self.tree
            .iter()
            .find(|a| a.parent.is_none())
            .is_some_and(|root| root.waiting_on.as_deref() == Some("pilot"))
    }

    /// The questions `tree` says no longer wait: the window forgets the folds of their cards. Asked
    /// once this update is over, the shell may be the one updating.
    fn forget_answered_folds(&self, tree: &[TreeAgent], cx: &mut Context<Self>) {
        let waiting: Vec<(String, Vec<u64>)> = tree
            .iter()
            .map(|agent| {
                let asked = agent.questions.iter().chain(&agent.launcher_questions);
                (agent.id.clone(), asked.map(|q| q.seq).collect())
            })
            .collect();
        let shell = self.shell.clone();
        cx.defer(move |cx| {
            shell
                .update(cx, |shell, _| {
                    for (agent, waiting) in &waiting {
                        shell.forget_answered_folds(agent, waiting);
                    }
                })
                .ok();
        });
    }

    /// Whether the question of `seq` waits for the user's answer, as the daemon says it.
    fn asking(&self, seq: u64) -> bool {
        self.shown_questions()
            .is_some_and(|questions| questions.iter().any(|q| q.seq == seq))
    }

    /// The delivery that holds the answers the user gave to the ask of `seq`, while the agent has
    /// not taken them.
    fn given_to(&self, seq: u64) -> Option<&str> {
        let shown = self.tree.iter().find(|a| a.id == self.shown)?;
        let mut answering = shown.answering.iter();
        answering
            .find(|(asked, _)| *asked == seq)
            .map(|(_, delivery)| delivery.as_str())
    }

    /// The answers given from the cards of the dock that wait for the agent, as the messages of
    /// the user that wait show them.
    fn given_answers(
        &self,
        asks: &crate::ask_dock::Asks,
        cx: &App,
    ) -> Option<Vec<crate::queued::GivenAnswers>> {
        let given = asks.waiting.as_ref()?.iter().filter_map(|waiting| {
            let seq = waiting.seq;
            Some(crate::queued::GivenAnswers {
                seq,
                delivery: self
                    .given_to(seq)
                    .map(str::to_owned)
                    .or_else(|| crate::question_card::sent_as(&asks.session, seq, cx)),
                title: asks.title.clone(),
                when: waiting.when.clone(),
                questions: waiting.questions.clone(),
                answers: waiting.answers.clone()?,
                at_once: self.bot.is_some() && asks.asker == self.opened.id,
            })
        });
        Some(given.collect())
    }

    /// The questions of the agent shown the user may answer: the root's to the user, or those an
    /// agent the session launched asked its launcher.
    fn shown_questions(&self) -> Option<&[crate::model::OpenQuestion]> {
        if let Some(aside) = &self.aside {
            return aside
                .agent
                .as_ref()
                .map(|agent| agent.launcher_questions.as_slice());
        }
        let shown = self.tree.iter().find(|a| a.id == self.shown)?;
        Some(match shown.parent.is_none() {
            true => &shown.questions,
            false => &shown.launcher_questions,
        })
    }

    /// Brings the cards of running commands up to the rail's list, which is read each second while
    /// one runs: their time, the end of their output, and how a command that ended meanwhile did.
    fn sync_command_cards(&self, cx: &mut Context<Self>) {
        let rows = self.commands(cx).read(cx).rows().to_vec();
        let conversation = self.conversation.clone();
        conversation.update(cx, |view, cx| {
            let changes = view.model.update_commands(&rows, crate::shell::now_ms());
            view.changed(&changes, self, cx);
        });
        self.sync_run_blocks(cx);
    }

    /// Brings the rows that show the tree or the requests up to what the page knows: the
    /// sub-agents list, the requests' cards and their records. Only those rows are looked at.
    fn refresh_conversation(&self, cx: &mut Context<Self>) {
        self.sync_waiting(cx);
        if !self.read {
            return;
        }
        let conversation = self.conversation.clone();
        let has_children = self.has_children();
        let mut numbers = self.placed_here();
        numbers.sort();
        conversation.update(cx, |view, cx| {
            if has_children {
                let changes = view.model.add_sub_agents();
                view.changed(&changes, self, cx);
            }
            for number in numbers {
                if !view.model.has_approval(number) {
                    let changes = view.model.add_approval(number);
                    view.changed(&changes, self, cx);
                }
            }
            for at in view.specials.clone() {
                let row = view.rows[at].clone();
                view.touched += 1;
                if let Block::Question { seq, .. } = *row.read(cx).block {
                    let asking = self.asking(seq);
                    if row.read(cx).asking != asking {
                        row.update(cx, |row, cx| row.set_asking(asking, cx));
                        view.card_changed(at, cx);
                        self.ask_dock.update(cx, |dock, cx| dock.ask_again(cx));
                    }
                    continue;
                }
                if let Block::Asked { moved, .. } = *row.read(cx).block {
                    // The last question still waiting for the pilot is the one in sight.
                    let last = view
                        .model
                        .blocks()
                        .iter()
                        .rposition(|block| matches!(block, Block::Asked { .. }));
                    let asking = !moved && last == Some(at) && self.waits_on_pilot();
                    if row.read(cx).asking != asking {
                        row.update(cx, |row, cx| row.set_asking(asking, cx));
                        view.card_changed(at, cx);
                    }
                    continue;
                }
                let kind = match *row.read(cx).block {
                    Block::Approval { number } => Some(number),
                    _ => None,
                };
                match kind {
                    None => {
                        let lines = self.sub_agents(cx);
                        if row.read(cx).sub_agents != lines {
                            row.update(cx, |row, cx| {
                                row.sub_agents = lines;
                                cx.notify();
                            });
                        }
                    }
                    Some(number) => {
                        let card = self.card(&self.shown_key(number));
                        if row.read(cx).card != card {
                            row.update(cx, |row, cx| {
                                row.card = card;
                                cx.notify();
                            });
                            view.card_changed(at, cx);
                        }
                    }
                }
            }
        });
    }

    /// Brings the rail's "Waiting for you" up to the requests that wait for the user, in the order
    /// they were asked.
    fn sync_waiting(&self, cx: &mut Context<Self>) {
        // The tree's own, then those of each launch of another machine, as asked on each machine.
        let mut keys: Vec<(u64, RequestKey)> = self
            .requests
            .values()
            .map(|r| (r.created_at, RequestKey::page(r.number)))
            .collect();
        let mut seen = HashSet::new();
        for watch in self.watches.values() {
            for r in watch.requests.values() {
                let key = RequestKey {
                    origin: Origin::Machine(watch.machine.clone()),
                    number: r.number,
                };
                if seen.insert(key.clone()) {
                    keys.push((r.created_at, key));
                }
            }
        }
        keys.sort_by(|a, b| (a.0, &a.1.to_string()).cmp(&(b.0, &b.1.to_string())));
        let cards: Vec<ApprovalCard> = keys
            .into_iter()
            .filter_map(|(_, key)| self.card(&key))
            .filter(|card| card.decision.is_none())
            .collect();
        // The tree's own requests for a vault entry, then those of each launch of another machine.
        let mut asks: Vec<(RequestKey, VaultAsk, String)> = self
            .vault_asks
            .iter()
            .map(|ask| {
                let key = RequestKey::page(ask.seq);
                (key, ask.clone(), self.said_name(&ask.agent))
            })
            .collect();
        let mut seen = HashSet::new();
        for watch in self.watches.values() {
            for ask in &watch.vault_asks {
                let key = RequestKey {
                    origin: Origin::Machine(watch.machine.clone()),
                    number: ask.seq,
                };
                if seen.insert(key.clone()) {
                    asks.push((key, ask.clone(), self.said_name(&ask.agent)));
                }
            }
        }
        let waiting = self.waiting(cx);
        waiting.update(cx, |waiting, cx| {
            waiting.set(cards, cx);
            waiting.set_asks(asks, cx);
        });
        self.sight_waiting(cx);
    }

    /// The sessions and the children this tree started on other machines, those of an agent of
    /// the tree: the rail lists them beside its agents.
    fn remote(&self, cx: &App) -> Vec<crate::model::RemoteAgent> {
        let launched = cx
            .try_global::<crate::model::RemoteAgents>()
            .map(|launched| launched.0.clone())
            .unwrap_or_default();
        launched
            .into_iter()
            .filter(|remote| {
                remote.from.as_deref() == self.machine.as_deref()
                    && self.tree.iter().any(|agent| agent.id == remote.caller)
            })
            .collect()
    }

    /// The state of a remote agent's row, made when it first comes and moved as it changes.
    fn remote_status(&self, remote: &crate::model::RemoteAgent, cx: &mut App) -> Entity<Status> {
        let status = self
            .remote_statuses
            .borrow_mut()
            .entry(remote.key.clone())
            .or_insert_with(|| cx.new(|_| Status::new(remote.mark)))
            .clone();
        status.update(cx, |status, cx| status.set(remote.mark, cx));
        status
    }

    /// The children of the shown agent, as its sub-agents list shows them: its own, then those
    /// it started on other machines.
    fn sub_agents(&self, cx: &mut App) -> Vec<SubAgent> {
        let remote: Vec<SubAgent> = self
            .remote(cx)
            .into_iter()
            .filter(|remote| remote.kind == "child" && remote.caller == self.shown)
            .map(|remote| SubAgent {
                id: remote.key.clone(),
                name: remote.title.clone(),
                provider: String::new(),
                model: None,
                runs_on: format!("on {}", remote.machine),
                doing: remote.state.clone(),
                status: self.remote_status(&remote, cx),
                asks: false,
                machine: Some(RemoteMark {
                    machine: remote.machine.clone(),
                    agent: remote.agent.clone(),
                    icon: remote.icon.clone(),
                    colour: remote.colour.clone(),
                }),
            })
            .collect();
        self.tree
            .iter()
            .filter(|a| a.parent.as_deref() == Some(&self.shown))
            .filter_map(|agent| {
                Some(SubAgent {
                    id: agent.id.clone(),
                    name: name_of(agent),
                    provider: agent.provider.clone(),
                    model: agent.model.clone(),
                    runs_on: runs_on(&self.providers, &agent.provider, agent.model.as_deref()),
                    doing: agent.doing.clone(),
                    status: self.statuses.get(&agent.id)?.clone(),
                    asks: self.requests.values().any(|r| {
                        r.agent == agent.id
                            && self.decision_of(&RequestKey::page(r.number)).is_none()
                    }),
                    machine: None,
                })
            })
            .chain(remote)
            .collect()
    }

    /// The requests whose lines the conversation shown holds: those of its session's agents,
    /// for the root and for a session launched to last, on any machine; a child's are its root's.
    fn placed_here(&self) -> Vec<u64> {
        let (tree, root, requests) = match &self.aside {
            Some(aside) => match self.watches.get(&aside.launch.key) {
                Some(watch) => (&watch.tree, watch.agent.as_str(), &watch.requests),
                None => return Vec::new(),
            },
            None => (&self.tree, self.opened.id.as_str(), &self.requests),
        };
        let shown = match &self.aside {
            Some(aside) => aside.launch.agent.as_str(),
            None => self.shown.as_str(),
        };
        if shown != root && session_of(tree, root, shown) != shown {
            return Vec::new();
        }
        requests
            .values()
            .filter(|r| session_of(tree, root, &r.agent) == shown)
            .map(|r| r.number)
            .collect()
    }

    /// The actions an answer to the request `key` goes by, and the session the answer names: its
    /// machine's, the page's own for one of the page's machine.
    fn answering(&self, key: &RequestKey) -> Option<(crate::actions::Actions, String)> {
        match &key.origin {
            Origin::Page => Some((self.asks.clone(), self.opened.id.clone())),
            Origin::Machine(machine) => self
                .watches_of(machine)
                .find(|w| w.requests.contains_key(&key.number))
                .map(|w| (w.asks.clone(), w.agent.clone())),
        }
    }

    /// Whether a launch of `machine` whose id there is `session` is one whose requests the page
    /// holds: what its machine answers to them comes to the page.
    pub fn watches_launch(&self, machine: Option<&str>, session: &str) -> bool {
        self.watches
            .values()
            .any(|w| w.machine.as_deref() == machine && w.agent == session)
    }

    /// The card of the request `number` of the conversation shown.
    pub fn shown_card(&self, number: u64) -> Option<ApprovalCard> {
        self.card(&self.shown_key(number))
    }

    fn card(&self, key: &RequestKey) -> Option<ApprovalCard> {
        let number = key.number;
        let request = self.request(key);
        let decision = self.decision_of(key).map(str::to_owned);
        if request.is_none() && decision.is_none() {
            return None;
        }
        Some(ApprovalCard {
            key: key.clone(),
            number,
            tool: request.map(|r| r.tool.clone()).unwrap_or_default(),
            base: request.is_some_and(|r| r.base),
            judgement: request
                .and_then(|r| r.judgement.as_ref())
                .map(|(by, verdict, reason)| judged(by, verdict, reason)),
            kind: request.map_or_else(|| "call".to_owned(), |r| r.kind.clone()),
            says: request.map(|r| r.says.clone()).unwrap_or_default(),
            asked: request.map(Request::asked),
            call: request.map(Request::call_line),
            why: request.map(|r| {
                let forwards: Vec<String> = r
                    .forwards
                    .iter()
                    .map(|(by, said)| forwarded(&self.said_name(by), said))
                    .collect();
                sentences(
                    r.reasons
                        .iter()
                        .map(String::as_str)
                        .chain(forwards.iter().map(String::as_str)),
                )
            }),
            source: request.map(|r| {
                let forwarders: Vec<String> = r
                    .forwards
                    .iter()
                    .map(|(by, _)| self.said_name(by))
                    .collect();
                source_line(
                    number,
                    &self.said_name(&r.agent),
                    forwarders.iter().map(String::as_str),
                )
            }),
            asker: request.map(|r| self.said_name(&r.agent)),
            needs: request.and_then(|r| r.needs.clone()),
            shares_about: request.and_then(|r| r.shares_about.clone()),
            missing: request.and_then(|r| {
                let hidden = match r.tool == "workspace" {
                    true => {
                        let lines = flottille_protocol::words::losses(&r.says);
                        let groups = flottille_protocol::words::loss_groups(lines);
                        flottille_protocol::words::first_losses(&groups).1
                    }
                    false => 0,
                };
                flottille_protocol::words::show_more(&r.cut, hidden)
            }),
            cut: request.is_some_and(|r| !r.cut.is_null()),
            words: request.and_then(|r| r.words.clone()),
            shared: self.shared.get(key).copied(),
            decision,
        })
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
        // Narrower than the composer by a step on each side: it stands on it, apart.
        let beside = if narrow { space::XL } else { space::XXXL };
        self.ask_dock
            .update(cx, |dock, cx| dock.sync(asks, beside, window, cx));
        let says = self.says();
        if *self.talk.read(cx).says() != says {
            self.talk.update(cx, |talk, cx| talk.set(says, cx));
        }
        let wide = self.rail_is_column();
        // The room of the page, and what an open document takes of it: beside the conversation,
        // or over it.
        let window_width = f32::from(window.viewport_size().width);
        let room = window_width - crate::shell::sidebar_width(self.layout);
        self.beside = window_width >= crate::document_page::BESIDE;
        let beside_talk = self.beside;
        let document_width = crate::document_page::width_in(room, beside_talk);
        self.documents.update(cx, |page, cx| {
            page.set_room(document_width, beside_talk, cx)
        });
        let document = fade("document-open", self.document_open, PANEL, window, cx);
        // The rail gives its column to the document.
        let column_shown = fade("rail-column", !self.document_open, PANEL, window, cx);
        let drawer = self.drawer.clone();
        let place = self.opened.place.clone();
        // The machine the session runs on, when the user has several: `[icon] server / main`.
        let machine = self.shell.upgrade().and_then(|shell| {
            let shown = crate::machines::shown_machine(cx);
            shell
                .read(cx)
                .machines()
                .read(cx)
                .machines()
                .and_then(|read| crate::machines::front_choice(read, shown.as_deref()))
        });
        let header = div()
            .id("session-header")
            .flex_none()
            .h(px(44.))
            .pl(if narrow { space::MD } else { space::XL })
            .pr(space::MD)
            .flex()
            .items_center()
            .gap(space::MD)
            .border_b_1()
            .border_color(p.line)
            .child(tipped_when_cut(
                div()
                    .id("session-title")
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(14.))
                    .semibold()
                    // The row's words, which fade in over the ones before: another session's,
                    // a rename, a new ticket.
                    .opacity(gpui_design_system::changed(
                        &"session-title".into(),
                        &SharedString::from(self.opened.header.clone()),
                        window,
                        cx,
                    ))
                    .reads(SharedString::from(self.opened.header.clone()))
                    .child(SharedString::from(self.opened.header.clone())),
                SharedString::from(self.opened.header.clone()),
                window,
                cx,
            ))
            .child({
                // Another machine's session is known in the window by its row.
                let id = match &self.machine {
                    Some(machine) => crate::model::elsewhere_id(machine, &self.opened.id),
                    None => self.opened.id.clone(),
                };
                let shell = self.shell.clone();
                Button::icon("session-rename", Icon::Edit, "Rename the session").on_click(
                    move |_, window, cx| {
                        shell
                            .update(cx, |shell, cx| shell.rename_of(&id, window, cx))
                            .ok();
                    },
                )
            })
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
                                .mono(12.)
                                .text_color(p.mute)
                                .child(SharedString::from(machine.title)),
                        )
                        .child(div().mono(12.).child("/"))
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
                            .mono(12.)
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
                    .text_size(px(12.5))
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
            .test_support();
        // A bot's rail opens and closes as a column, remembered for the bot, and is the drawer of
        // a narrower window (#2124).
        // Until the window read what the daemon keeps, the column is not drawn: its first value
        // is then the one kept, with nothing that closes before the user's eyes.
        let rail_known = self.bot_rail_open(cx);
        let rail_open = rail_known.unwrap_or(false);
        let rail_shown = match rail_known {
            Some(open) => fade("bot-rail-open", open, PANEL, window, cx),
            None => 0.,
        };
        // The column as it is drawn, whoever closes it.
        let rail_column = self.layout == Layout::Wide;
        let rail_drawn = rail_shown * column_shown;
        let rail_toggle = self
            .bot
            .as_ref()
            .map(|head| self.rail_toggle(&head.bot.id, rail_open, rail_shown, window, cx));
        // A bot's page says its name and its avatar, its rail's toggle, Settings and its ⋯:
        // nothing more.
        let header = match self.bot.clone() {
            // It grows to hold the bot's avatar at 40 px.
            Some(head) => div()
                .id("session-header")
                .flex_none()
                .py(space::SM)
                .pl(if narrow { space::MD } else { space::XL })
                .pr(space::MD)
                .flex()
                .items_center()
                .border_b_1()
                .border_color(p.line)
                .child(crate::bots::header(
                    self.shell.clone(),
                    &head.bot,
                    head.picture,
                    head.waiting,
                    head.home.as_ref(),
                    Some(head.menu),
                    rail_toggle,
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
        let dock = div()
            .flex_none()
            .w_full()
            .max_w(px(780.))
            .mx_auto()
            .px(if narrow { space::MD } else { space::XXL })
            .pb(if narrow { space::MD } else { space::XL })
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
                                .text_size(px(12.5))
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
                        .text_size(px(12.5))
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
                    (head.bot.state == "offline")
                        .then(|| SharedString::from(bot_off(&head.bot.name, machine)))
                }),
                move |said| {
                    div()
                        .id("bot-off")
                        .flex()
                        .items_center()
                        .gap(space::SM)
                        .pb(space::SM)
                        .mono(12.)
                        .text_color(p.faint)
                        .reads(said.clone())
                        .child(crate::bots::off_mark(p.faint))
                        .child(div().min_w_0().child(said))
                        .test_support()
                        .into_any_element()
                },
            ))
            // What the user corrected in a document reaches the agent beside their next message.
            .child(presence_of(
                "session-corrections-line",
                (root && self.untold > 0).then(|| corrections_read(self.bot_name(), self.untold)),
                move |said| {
                    div()
                        .id("session-corrections")
                        .px(space::LG)
                        .pb(space::SM)
                        .text_size(px(12.5))
                        .text_color(p.faint)
                        .reads(said.clone())
                        .child(said)
                        .test_support()
                        .into_any_element()
                },
            ))
            // While a reload waits for the turn to end; it folds away once it ended.
            .child(presence_of(
                "session-reload-after-turn-line",
                after_turn,
                move |said| {
                    div()
                        .id("session-reload-after-turn")
                        .pb(space::SM)
                        .text_size(px(12.5))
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
        // A document over it hides the conversation, which slides aside as it goes.
        let hidden = match beside_talk {
            true => 0.,
            false => document,
        };
        let column = div()
            .id("session-column")
            .flex_1()
            .min_w_0()
            .h_full()
            .relative()
            .when(hidden > 0., |d| {
                d.left(px(-24. * hidden)).opacity(1. - hidden)
            })
            .when(hidden >= 1., |d| d.invisible())
            .flex()
            .flex_col()
            .child(self.section(0, header))
            .child(div().flex_1().min_h_0().child(self.talk.clone()))
            .child(self.section(1, dock))
            .test_support();
        div()
            .id("session-page")
            .size_full()
            .relative()
            .child(
                div()
                    .size_full()
                    .flex()
                    .child(column)
                    // Its width eases to nothing as it closes (a bot's, or a document that takes
                    // its room), what it holds sliding and fading out at its own width, and back
                    // as it opens.
                    .when(rail_column, |d| {
                        d.child(
                            div()
                                .id("session-rail")
                                .flex_none()
                                .w(px(RAIL * rail_drawn))
                                .h_full()
                                .overflow_hidden()
                                .bg(p.side)
                                .when(rail_drawn > 0., |d| d.border_l_1())
                                .border_color(p.line.opacity(rail_drawn))
                                // Closed, it is not drawn: nothing of it asks for a frame.
                                .when(rail_drawn > 0., |d| {
                                    d.child(
                                        div()
                                            .w(px(RAIL))
                                            .h_full()
                                            .ml(px(16. * (1. - rail_drawn)))
                                            .opacity(rail_drawn)
                                            .child(self.rail.clone()),
                                    )
                                })
                                .test_support(),
                        )
                    })
                    .when(beside_talk && document > 0., |d| {
                        d.child(self.document_pane(document_width, document, cx))
                    }),
            )
            .when(!beside_talk && document > 0., |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .occlude()
                        .child(self.document_pane(document_width, document, cx)),
                )
            })
            .when(!wide, |d| d.child(self.drawer.clone()))
            .child(self.run_drawer.clone())
            .child(self.end_modal(cx))
            // Under the viewer Show all opens.
            .children(self.removal_dialog(cx))
            .child(self.viewer.clone())
            .child(self.text_viewer.clone())
    }
}

impl SessionPage {
    /// The document as it opens (`shown`, 0 to 1): its room eases to `width`, what it holds
    /// sliding and fading in at its own width.
    fn document_pane(&self, width: f32, shown: f32, cx: &App) -> AnyElement {
        let p = palette(cx);
        let room = if self.beside { width * shown } else { width };
        div()
            .id("document-pane")
            .flex_none()
            .w(px(room))
            .h_full()
            .overflow_hidden()
            .when(self.beside, |d| {
                d.border_l_1().border_color(p.line.opacity(shown))
            })
            .child(
                div()
                    .w(px(width))
                    .h_full()
                    .ml(px(crate::document_page::SLIDE * (1. - shown)))
                    .opacity(shown)
                    .child(self.documents.clone()),
            )
            .test_support()
            .into_any_element()
    }

    /// Whether the bot's rail is open, as the user left it for the bot (a session's is); `None`
    /// until the window read what the daemon keeps.
    fn bot_rail_open(&self, cx: &App) -> Option<bool> {
        match (&self.bot, self.shell.upgrade()) {
            (Some(head), Some(shell)) => shell.read(cx).bot_rail_open(&head.bot.id),
            _ => Some(true),
        }
    }

    /// The toggle of a bot's rail in its header: it closes and opens the column, or opens the
    /// drawer of a narrower window; while the column is closed, what it holds is said beside it.
    fn rail_toggle(
        &self,
        bot: &str,
        open: bool,
        shown: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let wide = self.rail_is_column();
        // A drawer opens over the page: its toggle only opens it.
        let open = open && wide;
        let tip = if open {
            "Hide the rail"
        } else {
            "Show the rail"
        };
        let (page, id) = (cx.entity().downgrade(), bot.to_owned());
        let counts = SharedString::from(flottille_protocol::words::rail_counts(
            self.bot_tasks.read(cx).tasks().open.len(),
            self.rail.read(cx).bot_agents(cx).len(),
        ));
        // The counts unfold sideways and fade in, inside the toggle, as the column closes; in a
        // narrower window, while its drawer is closed. A click on them opens the rail.
        let drawer_open = self.drawer.read(cx).is_open();
        let closed = match wide {
            true => 1. - shown,
            false => fade("bot-rail-drawer-closed", !drawer_open, PANEL, window, cx),
        };
        // While it is closed, the mark of a session's button says that something waits in it.
        let waits = closed * fade("bot-rail-waits", self.rail_waits, PANEL, window, cx);
        // The prototype's toggle: filled while the rail is open, its counts inside it.
        let toggle = div()
            .id(crate::bots::rail_toggle_id())
            .flex()
            .flex_none()
            .items_center()
            .h(px(28.))
            .px(space::SM)
            .rounded(px(7.))
            .cursor_pointer()
            .aria_label(tip)
            .aria_expanded(open)
            .child(
                div()
                    .relative()
                    .flex_none()
                    .child(icon(Icon::PanelRight).size(px(15.)).text_color(p.mute))
                    // Where the kit's icon button has its badge, from its icon.
                    .when(waits > 0., |d| {
                        d.child(
                            div()
                                .id(crate::bots::rail_toggle_waiting_id())
                                .absolute()
                                .top(px(-5.5))
                                .right(px(-6.5))
                                .opacity(waits)
                                .reads("Waiting for you")
                                .child(Badge::alert())
                                .test_support(),
                        )
                    }),
            )
            .child(
                div()
                    .id(crate::bots::rail_toggle_counts_id())
                    .max_w(px(180. * closed))
                    .ml(space::SM * closed)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .opacity(closed)
                    .mono(12.)
                    .reads(counts.clone())
                    .child(counts)
                    .test_support(),
            )
            .presses(move |_, _, cx| {
                page.update(cx, |page, cx| page.toggle_rail(&id, cx)).ok();
            });
        let toggle = selectable(toggle, open, move |d, hover, chosen| {
            d.bg(mix(p.hover.opacity(hover), p.sel, chosen))
                .text_color(mix(mix(p.mute, p.text, hover), p.text, chosen))
        });
        // Its tooltip says what a click does, as the kit's icon buttons' do.
        tipped(
            div().id("bot-rail-toggle-tip").flex_none().child(toggle),
            tip,
            28.,
            window,
            cx,
        )
        .into_any_element()
    }

    /// A task's card was clicked: the rail opens (the column, or the drawer of a narrower
    /// window) and its Tasks unfold, both by the shell, which keeps them for the bot, and the task
    /// unfolds and rings there.
    pub fn reveal_task(&mut self, task: u64, cx: &mut Context<Self>) {
        if self.bot.is_none() {
            return;
        }
        // The column is opened by the shell, which keeps it for the bot; a narrower window's
        // drawer opens here.
        if !self.rail_is_column() {
            self.drawer.update(cx, |drawer, cx| drawer.open(cx));
        }
        self.bot_tasks
            .update(cx, |tasks, cx| tasks.reveal(task, cx));
        cx.notify();
    }

    /// The bot whose page this is.
    pub fn bot_id(&self) -> Option<&str> {
        self.bot.as_ref().map(|head| head.bot.id.as_str())
    }

    /// Whether the section `section` of the bot's rail is unfolded, as the user left it for the
    /// bot; `None` until the window read what the daemon keeps.
    fn bot_section_open(&self, section: &str, cx: &App) -> Option<bool> {
        match (self.bot_id(), self.shell.upgrade()) {
            (Some(bot), Some(shell)) => shell.read(cx).bot_section_open(bot, section),
            _ => Some(true),
        }
    }

    /// The heading of the section `section` of the bot's rail was clicked: kept for the bot.
    fn set_bot_section(&self, section: &str, open: bool, cx: &mut App) {
        if let (Some(bot), Some(shell)) = (self.bot_id(), self.shell.upgrade()) {
            shell.update(cx, |shell, cx| {
                shell.set_bot_section(bot, section, open, cx)
            });
        }
    }

    /// The rail is a column of the page: a wide window, whose room no document takes. It is a
    /// drawer otherwise.
    fn rail_is_column(&self) -> bool {
        self.layout == Layout::Wide && !self.document_open
    }

    /// The document open beside the conversation, and those the session handed.
    pub fn documents(&self) -> &Entity<DocumentPage> {
        &self.documents
    }

    /// Opens a document beside the conversation, or over it in a narrow window.
    pub fn open_document(&mut self, id: &str, showing: Showing, cx: &mut Context<Self>) {
        self.drawer.update(cx, |drawer, cx| drawer.close(cx));
        self.documents
            .update(cx, |page, cx| page.open(id, showing, cx));
    }

    /// Asks before a document the session handed is removed.
    pub(crate) fn ask_document_removal(&self, id: &str, cx: &mut Context<Self>) {
        let list = self.documents.read(cx).list().read(cx);
        let found = list.documents().iter().find(|listed| listed.id == id);
        let (Some(mut document), Some(shell)) = (found.cloned(), self.shell.upgrade()) else {
            return;
        };
        document.machine = self.machine().map(str::to_owned);
        shell.update(cx, |shell, cx| shell.ask_document_removal(document, cx));
    }

    pub fn close_document(&mut self, cx: &mut Context<Self>) {
        self.documents.update(cx, |page, cx| page.close(cx));
    }

    /// A document opened or closed: the page makes room, and its card says which it is.
    fn document_moved(&mut self, cx: &mut Context<Self>) {
        let open = self.documents.read(cx).open_id().map(str::to_owned);
        self.document_open = open.is_some();
        if self.rail_is_column() {
            self.drawer.update(cx, |drawer, cx| drawer.close(cx));
        }
        self.conversation
            .update(cx, |view, cx| view.document_opened(open, cx));
        cx.notify();
    }

    /// The times ago the page says are looked at.
    pub fn tick(&mut self, now: u64, cx: &mut Context<Self>) {
        let list = self.documents.read(cx).list().clone();
        list.update(cx, |list, cx| list.tick(now, cx));
        self.documents
            .update(cx, |documents, cx| documents.tick(now, cx));
    }

    /// The bot whose page this is, when its rail is a column (a wide window), not a drawer.
    pub fn rail_column_of_bot(&self) -> Option<&str> {
        self.rail_is_column()
            .then_some(())
            .and(self.bot.as_ref())
            .map(|head| head.bot.id.as_str())
    }

    /// The bot's rail toggled from its header: the column closes or opens, kept for the bot; a
    /// narrower window's drawer opens.
    fn toggle_rail(&mut self, bot: &str, cx: &mut Context<Self>) {
        if !self.rail_is_column() {
            crate::timings::opened("panel", cx);
            self.drawer.update(cx, |drawer, cx| drawer.open(cx));
            return;
        }
        let open = !self.bot_rail_open(cx).unwrap_or(true);
        if let Some(shell) = self.shell.upgrade() {
            shell.update(cx, |shell, cx| shell.set_bot_rail(bot, open, cx));
        }
        cx.notify();
    }

    /// The section `index` of the page: it enters, after those before it, once the page arrived
    /// by a switch to its machine (the conversation's rows enter as their own).
    fn section(&self, index: usize, section: impl IntoElement) -> AnyElement {
        match self.arrived {
            true => enter(
                ElementId::Name(format!("session-section-{}-{index}", self.key).into()),
                index,
                section,
            )
            .into_any_element(),
            false => section.into_any_element(),
        }
    }

    /// The confirmation of ending the session: it names how many agents end.
    fn end_modal(&self, cx: &mut Context<Self>) -> Modal {
        let p = palette(cx);
        let count = self.end_count();
        let this = cx.entity().downgrade();
        crate::dialogs::modal("session-end-modal", "End the session?", self.ending, cx)
            .on_close(move |_, cx| {
                this.update(cx, |this, cx| this.cancel_end(cx)).ok();
            })
            .child(
                div()
                    .id("session-end-question")
                    .text_size(px(12.5))
                    .text_color(p.mute)
                    .child(SharedString::from(
                        self.end_question()
                            .unwrap_or_else(|| format!("{count} to end")),
                    ))
                    .test_support(),
            )
            .child(end_led::block("session-end", &self.led, cx))
            .action(
                Button::danger("session-end-confirm", end_led::end_label(count, &self.led))
                    .on_click(cx.listener(|this, _, _, cx| this.confirm_end(cx))),
            )
    }

    /// In place of the composer once the session ended: why, and Resume when the daemon can
    /// start the root again on its own session.
    fn ended_bar(&self, (said, resumable): (String, bool), cx: &mut Context<Self>) -> Div {
        let p = palette(cx);
        div()
            .flex()
            .flex_col()
            .gap(space::SM)
            .child(
                div()
                    .id("session-ended")
                    .flex()
                    .items_center()
                    .gap(space::MD)
                    .border_1()
                    .border_dashed()
                    .border_color(p.line2)
                    .rounded(px(12.))
                    .pl(space::LG)
                    .pr(space::MD)
                    .py(space::MD)
                    .text_size(px(13.))
                    .text_color(p.mute)
                    .reads(said.clone())
                    .child(div().flex_1().min_w_0().child(SharedString::from(said)))
                    .when(resumable, |d| {
                        d.child(
                            Button::quiet("session-resume", "Resume")
                                .disabled(!self.can_resume())
                                .on_click(cx.listener(|this, _, _, cx| this.resume(cx))),
                        )
                    })
                    .test_support(),
            )
            .children(self.resume_error.clone().map(|error| {
                div()
                    .id("session-resume-error")
                    .px(space::MD)
                    .text_size(px(12.5))
                    .text_color(p.fail)
                    .child(error)
                    .test_support()
            }))
    }

    /// What the bar in place of the composer says while an agent the session launched is read,
    /// and its button back: `None` while the root is shown (#1537).
    pub fn read_only_text(&self) -> Option<(String, String)> {
        if self.shown == self.opened.id {
            return self.child_text().map(|said| (said, String::new()));
        }
        let mut said = match self.lasting_shown().is_some() {
            true => format!(
                "Launched by {}, which talks to it. You can write to it, answer its questions or \
                 stop it.",
                self.launcher_name()
            ),
            false => format!(
                "Launched by {}, which talks to it. You can answer its questions or stop it.",
                self.launcher_name()
            ),
        };
        if self
            .shown_questions()
            .is_some_and(|asked| !asked.is_empty())
        {
            said.push(' ');
            said.push_str(LAUNCHER_ANSWERS);
        }
        Some((said, "Back".to_owned()))
    }

    /// The session launched to last shown in the page, which the user writes to (#1696): the row
    /// its composer is kept under, its id on its machine and that machine. `None` for the root
    /// and a child.
    fn lasting_shown(&self) -> Option<(String, String, Option<String>)> {
        self.lasting_launch()
            .map(|(row, agent, machine, _)| (row, agent, machine))
    }

    /// [`SessionPage::lasting_shown`], with its project as its tree says it (empty before its tree
    /// is read).
    fn lasting_launch(&self) -> Option<(String, String, Option<String>, String)> {
        let (agent, machine, project) = match &self.aside {
            Some(aside) => {
                if !aside.launch.lasting {
                    return None;
                }
                let project = aside
                    .agent
                    .as_ref()
                    .map(|agent| agent.project.clone())
                    .unwrap_or_default();
                (aside.launch.agent.clone(), aside.machine.clone(), project)
            }
            None => {
                let found = self
                    .tree
                    .iter()
                    .find(|a| a.id == self.shown && a.lasting)
                    .filter(|_| self.shown != self.opened.id)?;
                (
                    self.shown.clone(),
                    self.machine.clone(),
                    found.project.clone(),
                )
            }
        };
        let row = match &machine {
            Some(machine) => crate::model::elsewhere_id(machine, &agent),
            None => agent.clone(),
        };
        Some((row, agent, machine, project))
    }

    /// The composer of the session launched to last shown, asked of the shell once it shows.
    fn ask_launched_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((row, agent, machine, project)) = self.lasting_launch() else {
            return;
        };
        let made = self
            .launched_reply
            .as_ref()
            .is_some_and(|reply| reply.read(cx).session() == agent);
        if made || self.asking_reply {
            return;
        }
        self.asking_reply = true;
        let shell = self.shell.clone();
        cx.defer_in(window, move |this, window, cx| {
            this.asking_reply = false;
            let Ok(reply) = shell.update(cx, |shell, cx| {
                shell.launched_reply(&row, &agent, &project, machine, window, cx)
            }) else {
                return;
            };
            this._launched_reply = Some(cx.observe(&reply, |this, _, cx| {
                this.launched_sent(cx);
            }));
            this.launched_reply = Some(reply);
            cx.notify();
        });
    }

    /// A message sent from the composer of a launched session leaves it once the daemon took it:
    /// the conversation shows it when it is recorded. One refused says why.
    fn launched_sent(&mut self, cx: &mut Context<Self>) {
        let Some(reply) = self.launched_reply.clone() else {
            return;
        };
        let answered: Vec<(u64, Option<String>)> = reply
            .read(cx)
            .pending()
            .iter()
            .filter(|p| p.accepted.is_some() || p.refused.is_some())
            .map(|p| (p.key, p.refused.clone()))
            .collect();
        for (key, refused) in answered {
            reply.update(cx, |reply, cx| reply.resolve(key, cx));
            if let Some(why) = refused {
                toast(Toast::failure(NOT_SENT).detail(why), cx);
            }
        }
    }

    /// The agent that launched the agent shown, by the name the page gives it: `None` while the
    /// root is shown.
    pub fn launcher(&self) -> Option<String> {
        if let Some(aside) = &self.aside {
            return Some(aside.launch.launcher.clone());
        }
        (self.shown != self.opened.id)
            .then(|| self.parent_of(&self.shown))
            .flatten()
    }

    fn launcher_name(&self) -> String {
        self.launcher()
            .map(|id| self.said_name(&id))
            .unwrap_or_else(|| THE_CONVERSATION.to_owned())
    }

    /// Why Stop is not offered for the agent shown, `None` while it runs and can be stopped.
    pub fn stop_refusal(&self) -> Option<&'static str> {
        let state = match &self.aside {
            Some(aside) => aside.agent.as_ref()?.state.as_str(),
            None => self
                .tree
                .iter()
                .find(|a| a.id == self.shown)?
                .state
                .as_str(),
        };
        matches!(state, "ended" | "failed").then_some("It has ended.")
    }

    /// Stop in the bar of an agent the session launched: it is stopped, with what it launched,
    /// on its own machine, and its launcher is told.
    /// One of a bot's agents stopped from its "⋯" in the rail.
    pub fn stop_agent(&mut self, agent: &str, _: &mut Context<Self>) {
        self.asks.send(Command::Stop {
            session: agent.to_owned(),
        });
    }

    pub fn stop_shown(&mut self, _: &mut Context<Self>) {
        if self.shown == self.opened.id || self.stop_refusal().is_some() {
            return;
        }
        // A launch of another machine is stopped there, as one of the page's own machine is
        // here.
        let (asks, session) = self.shown_there();
        asks.send(Command::Stop { session });
    }

    /// "launched by <launcher>" in the header while an agent the session launched is shown: a
    /// link that opens its launcher. It unfolds and fades in, and folds away with the agent.
    fn launched_by(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let launcher = self.launcher();
        let link = launcher.map(|id| {
            let said = SharedString::from(self.said_name(&id));
            let label = SharedString::from(format!("launched by {said}"));
            let link = div()
                .id("session-launched-by-link")
                .flex()
                .gap(space::XS)
                .mono(12.)
                .cursor_pointer()
                .aria_label(SharedString::from(format!("launched by {said}")))
                .child(div().text_color(p.faint).child("launched by"))
                .child(
                    div()
                        .id("session-launched-by-name")
                        .text_ellipsis()
                        .overflow_hidden()
                        .child(said),
                )
                .presses(cx.listener(move |this, _, _, cx| this.select(&id, cx)));
            div()
                .id(LAUNCHED_BY)
                .noted(label)
                .child(hoverable(link, move |d, t| {
                    d.text_color(mix(p.mute, p.text, t))
                }))
                .test_support()
        });
        let shown = link.is_some();
        presence(
            "session-launched-by-block",
            shown,
            div().min_w_0().children(link),
        )
        .into_any_element()
    }

    /// What the bar in place of the composer says of a root that is a child of an agent of
    /// another machine: `None` for a session of the user's.
    pub fn child_text(&self) -> Option<String> {
        self.opened.child_of.as_ref().map(|parent| {
            format!(
                "This conversation is a child of {parent}, which launched it from there: only \
                 its parent writes to it."
            )
        })
    }

    /// In place of the composer while a sub-agent is read: it belongs to the conversation. And
    /// while the conversation is a child of an agent of another machine: it belongs to that agent,
    /// and there is nothing here to go back to.
    fn read_only(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let (said, back) = self.read_only_text().unwrap_or_default();
        let root = self.opened.id.clone();
        div()
            .id("read-only")
            .flex()
            .items_center()
            .gap(space::MD)
            .border_1()
            .border_dashed()
            .border_color(p.line2)
            .rounded(px(12.))
            .pl(space::LG)
            .pr(space::MD)
            .py(space::MD)
            .text_size(px(13.))
            .text_color(p.mute)
            .reads(said.clone())
            .child(div().flex_1().min_w_0().child(SharedString::from(said)))
            .when(!back.is_empty(), |d| {
                // Stop, secondary, says why it is not offered when the agent does not run.
                let mut stop = Button::secondary(STOP_SHOWN, "Stop")
                    .on_click(cx.listener(|this, _, _, cx| this.stop_shown(cx)));
                if let Some(why) = self.stop_refusal() {
                    stop = stop.disabled(true).tooltip(why);
                }
                d.child(stop)
                    .child(Button::quiet("back-to-root", back).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.select(&root, cx);
                        },
                    )))
            })
            .test_support()
    }
}

/// The session of `tree`, whose root is `root`, an agent works in: the nearest session launched
/// to last at or above it, else the root's.
fn session_of<'a>(tree: &'a [TreeAgent], root: &'a str, mut agent: &'a str) -> &'a str {
    for _ in 0..=tree.len() {
        if agent == root {
            break;
        }
        let Some(found) = tree.iter().find(|a| a.id == agent) else {
            break;
        };
        if found.lasting {
            return agent;
        }
        let Some(parent) = found.parent.as_deref() else {
            break;
        };
        agent = parent;
    }
    root
}

/// What a link read of the shown agent's conversation, to make its rows again.
struct Read {
    events: Vec<flottille_protocol::Event>,
    /// Older events were left out.
    earlier: bool,
    /// The requests that reached the user, each `(when it was asked, its number)`.
    placed: Vec<(u64, u64)>,
    /// The shown agent has children, launched before the events read.
    launched_before: bool,
    /// Its end is shown.
    follow: bool,
}

/// The conversation: one row view per block, in a list that lays out and draws only the items in
/// view, and follows its end unless the user scrolled up to read. What the agent said, the
/// messages it was sent and the children it launched are items of their own; everything between
/// two of them is one group, folded to a line by default: the line is one item, and each of its
/// rows is one more while it is unfolded, so that a long group draws only the rows in view.
pub struct ConversationView {
    page: WeakEntity<SessionPage>,
    id: String,
    model: Conversation,
    /// The events folded into the model, oldest first, as [`Conversation::kept`] keeps them: a
    /// page of earlier events is folded with them, none read again.
    events: Vec<flottille_protocol::Event>,
    rows: Vec<Entity<Row>>,
    /// The rows that show what the tree or the requests say (the sub-agents list, the requests),
    /// brought up to date when those change.
    specials: Vec<usize>,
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
    touched: usize,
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
    /// The pictures written in its replies, read from the machine of the session.
    pictures: Pictures,
    /// The paths of files written in its replies that the daemon said: drawn as links.
    paths: crate::inline_paths::Paths,
    /// The scroll to a row shown from a quote, while it moves the list: how far it is, the
    /// distance it covers, what it scrolled so far, and the task that moves it each frame.
    glide: Option<(Motion, f32, f32, Task<()>)>,
    /// A bot's work in sight (1) or folded away (0), as its "Show its work" says: its rows fold
    /// and unfold together over [`PANEL`].
    work: Motion,
    /// The height of each item of its work as it was last drawn, by what the item is
    /// ([`work_key`](Self::work_key)), for its fold: a position in the list moves as rows come.
    work_heights: RefCell<HashMap<String, Rc<Cell<Pixels>>>>,
    /// The message this frame told an accessibility client last: see [`article`].
    told: LastTold,
    /// The work that led to a message a bot told, unfolded from that message while the rest is
    /// folded away, by the message's event: its own fold, apart from Show its work's (#2325).
    stretches: HashMap<u64, Motion>,
    /// The document open beside it.
    document: Option<String>,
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
fn row_gap() -> Pixels {
    px(18.)
}

/// How high the time over a message a bot told is.
const TIME_LINE: f32 = 17.;

/// The conversation's column, which its items are centred in.
fn column(window: &Window) -> Div {
    let narrow = window.viewport_size().width < px(crate::shell::NARROW);
    div()
        .max_w(px(780.))
        .w_full()
        .mx_auto()
        .px(if narrow { space::LG } else { space::XXL })
}

/// The groups the user unfolded, by agent: kept while the window is open, never stored.
#[derive(Default)]
struct Unfolded(HashMap<String, HashSet<Key>>);

impl gpui_kit::Global for Unfolded {}

impl ConversationView {
    fn new(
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
            sweep: None,
            pending: Vec::new(),
            in_place: HashMap::new(),
            held: HashSet::new(),
            writing: None,
            loading,
            pictures: Pictures::default(),
            paths: crate::inline_paths::Paths::default(),
            glide: None,
            work: Motion::settled(1.0),
            work_heights: RefCell::default(),
            told: Default::default(),
            stretches: HashMap::new(),
            document: None,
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
    fn set_tidying(&mut self, tidying: bool, cx: &mut Context<Self>) {
        for shown in &self.pending {
            shown.row.update(cx, |row, cx| row.set_tidying(tidying, cx));
        }
    }

    /// Follows the messages being sent: the ones drawn in the conversation (not `queued`) enter
    /// at the end, fold away when gone, say a refusal on their own. One whose record is here
    /// already is that record: in its place when the record was held for it.
    fn sync_pending(&mut self, all: &[Pending], page: &SessionPage, cx: &mut Context<Self>) {
        let root = self.id == page.id();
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
    fn hides_work(&self) -> bool {
        self.model.is_bot() && !self.work_shown()
    }

    /// Every item is measured again as it is drawn.
    fn measure_again(&mut self, cx: &mut Context<Self>) {
        let items = self.list.item_count();
        self.list.remeasure_items(0..items);
        cx.notify();
    }

    /// Measures every item again once the fold that begins has ended: an item out of sight keeps
    /// the height it had in the middle of it.
    fn refit(&mut self, cx: &mut Context<Self>) {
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
    fn measured(&mut self, cx: &mut Context<Self>) {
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
    fn item_of(&self, segment: usize) -> usize {
        self.head()
            + self.segments[..segment.min(self.segments.len())]
                .iter()
                .map(|s| self.items_of(s))
                .sum::<usize>()
    }

    /// The list's first item of a row: its own, or its group's line while it is folded in.
    fn item(&self, at: usize) -> usize {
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
    fn segment_at(&self, ix: usize) -> Option<(usize, usize)> {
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
    fn fit(&mut self, at: usize, cx: &gpui_kit::App) {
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
    fn place(&mut self, at: usize) -> bool {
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
    fn summarise(&mut self, segment: usize) -> bool {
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
    fn find_needs(&mut self, segment: usize, cx: &gpui_kit::App) -> bool {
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
    fn wanted(&self, group: &Group) -> Vec<usize> {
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
    fn reconcile(&mut self, segment: usize, cx: &mut Context<Self>) {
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
    fn swept(&mut self, cx: &mut Context<Self>) {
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
    fn quote_at(&self, at: gpui_kit::Point<Pixels>, cx: &App) -> Option<QuoteAt> {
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
    fn keep_drawn(&self, quote: &QuoteAt, cx: &App) {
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
    fn quote(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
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

    /// The document whose card, among those read, says the title and the version of `from`.
    fn document_handed(&self, from: &FromDocument) -> Option<String> {
        self.model.blocks().iter().find_map(|block| match block {
            Block::Document(handed) => (handed.title == from.title
                && handed.version == from.version)
                .then(|| handed.document.clone()),
            _ => None,
        })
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
    fn take_events(&mut self) -> Vec<flottille_protocol::Event> {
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
    fn sweep_head(&mut self, cx: &mut Context<Self>) {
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
    fn anchor(&self) -> Option<Anchor> {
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
    fn restore(&self, anchor: &Anchor) {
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
    fn rebuild(&mut self, read: Read, page: &SessionPage, cx: &mut Context<Self>) {
        // At the end of a page that fills by itself, the end stays.
        let at_end =
            self.list.is_following_tail() && (self.room.is_some() || self.filling.is_some());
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
                    None if at_end => self.list.scroll_to_end(),
                    None => {}
                }
            }
        }
        self.offer_work(0, cx);
        self.read_pictures(page, cx);
        cx.notify();
    }

    /// The bot whose page it is, for the rows that say something of it.
    fn bot_changed(&mut self, bot: Option<Rc<OfBot>>, cx: &mut Context<Self>) {
        for row in &self.rows {
            if row.read(cx).bot != bot {
                row.update(cx, |row, cx| row.set_bot(bot.clone(), cx));
            }
        }
    }

    /// Tells each message a bot told, from the row `from` on, whether it offers the work that led
    /// to it ([`work_told`](Self::work_told)): a row never reads the page to know it.
    fn offer_work(&mut self, from: usize, cx: &mut Context<Self>) {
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
            Block::TaskCard { task, .. } => page.bot_task(task, cx),
            _ => None,
        };
        let bot = page.of_bot();
        let open = match &self.model.blocks()[at] {
            Block::Document(handed) => self.document.as_ref() == Some(&handed.document),
            _ => false,
        };
        row.update(cx, |row, _| {
            row.opens = opens;
            row.task = task;
            row.bot = bot;
            row.document_open = open;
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
    fn changed(&mut self, changes: &[Change], page: &SessionPage, cx: &mut Context<Self>) {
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
        let connect = crate::shown_files::connect(cx);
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
    fn runs_changed(&self, runs: &[runs::CommandRow], agent: &str, cx: &mut Context<Self>) {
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
    fn tasks_changed(&mut self, list: &Entity<crate::bot_tasks::TaskList>, cx: &mut Context<Self>) {
        for at in 0..self.rows.len() {
            let Some(Block::TaskCard { task, .. }) = self.model.blocks().get(at) else {
                continue;
            };
            let task = list.read(cx).tasks().find(*task).cloned();
            if self.rows[at].read(cx).task != task {
                self.rows[at].update(cx, |row, cx| {
                    row.task = task;
                    cx.notify();
                });
                self.card_changed(at, cx);
            }
        }
    }

    /// Whether the card of a document is the next thing in sight under the row `at`: work folded
    /// away stands between nothing.
    fn over_card(&self, at: usize) -> bool {
        let shown = self.work.target() == 1.0;
        let blocks = self.model.blocks();
        (at + 1..blocks.len())
            .find(|&next| !is_hidden(&blocks[next]) && (shown || !self.model.is_work(next)))
            .is_some_and(|next| matches!(blocks[next], Block::Document(_)))
    }

    /// The document `open` is the one beside, or none is: its cards say so.
    fn document_opened(&mut self, open: Option<String>, cx: &mut Context<Self>) {
        self.document = open;
        for (at, row) in self.rows.iter().enumerate() {
            let Some(Block::Document(handed)) = self.model.blocks().get(at) else {
                continue;
            };
            let open = self.document.as_ref() == Some(&handed.document);
            row.update(cx, |row, cx| {
                if row.document_open != open {
                    row.document_open = open;
                    cx.notify();
                }
            });
        }
    }

    /// A row's card was brought up to date: a request answered folds into its group.
    fn card_changed(&mut self, at: usize, cx: &mut Context<Self>) {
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
            if failed.is_some() { p.fail } else { p.faint },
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
                let counted = [
                    (&failed, "-failed", p.fail),
                    (&retried, "-retried", p.faint),
                ]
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
        hoverable(
            div()
                .id(id(""))
                .flex()
                .items_center()
                .gap(space::SM)
                .py(space::XS)
                .cursor_pointer()
                .mono(12.)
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
            move |d, t| d.text_color(mix(p.faint, p.mute, t)),
        )
        .into_any_element()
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
    fn toggle_work_told(&mut self, at: usize, cx: &mut Context<Self>) {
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
            .line_height(px(TIME_LINE))
            .mono(12.)
            .text_color(palette(cx).faint)
            .reads(said.clone())
            .child(changing(text, said, |said| {
                div().child(said).into_any_element()
            }));
        // As wide as its words: its tooltip is centred under them.
        let line = column(window).flex().pb(space::XS).child(tipped(
            line,
            said_at(when),
            TIME_LINE,
            window,
            cx,
        ));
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
        let time = presence_of(fold, said.map(SharedString::from), move |said| {
            let line = div().w_full().flex().justify_center().pb(row_gap()).child(
                div()
                    .id(id)
                    .mono(11.)
                    .text_color(p.faint)
                    .reads(said.clone())
                    .child(said)
                    .test_support(),
            );
            match enters {
                true => enter(entrance, 0, line).into_any_element(),
                false => line.into_any_element(),
            }
        });
        // A list's item is not stretched to its width: the time is centred in a full one.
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
    fn render_item(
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
        let base = column(window);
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
        // A list's item is not stretched to its width: the column is centred in a full one.
        let centred = |column: Div| div().w_full().child(column).into_any_element();
        if self.head() == 1 && ix == 0 {
            let head = self.render_head(cx);
            self.room_drawn = self.room.unwrap_or_default();
            return div()
                .w_full()
                .children(self.room.map(|room| div().h(room)))
                .child(column(gap).child(head))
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
            Some(Segment::Group(_)) if piece == 0 => {
                let line = self.render_group_line(segment, window, cx);
                centred(column(gap).child(line))
            }
            Some(Segment::Group(group)) => {
                let Some(shown) = group.items.get(piece - 1) else {
                    return div().into_any_element();
                };
                let (at, motion, height) = (shown.at, shown.motion, shown.height.clone());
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
                let over_card = self.over_card(at);
                if self.rows[at].read(cx).over_card != over_card {
                    self.rows[at].update(cx, |row, cx| {
                        row.over_card = over_card;
                        cx.notify();
                    });
                }
                // The unseen line under a bot's message gives its height back over a card: the gap
                // of any two things takes its place.
                let tight = tight_line(at, over_card, window, cx);
                let gap = match message {
                    true => gap * (1. - tight) + row_gap() * tight,
                    false => gap,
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
                    let row = self.rows[at].read(cx);
                    let said = row.said_text(div().children(shown), work, tight, p);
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
const FRAME: Duration = Duration::from_millis(16);

/// Whether a notice is a delivery the agent was sent, folded to one line, rather than the
/// agent's own end or resumption, or a session it started, said whole.
fn is_delivery(kind: &str) -> bool {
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
/// earlier page), their kinds, how many failed, how long it took or the step running now.
pub fn group_line(summary: &Summary, cut: bool) -> Vec<String> {
    let mut pieces = vec![format!(
        "{} {}{}",
        summary.steps,
        if summary.steps == 1 { "step" } else { "steps" },
        if cut { " loaded" } else { "" }
    )];
    if !summary.kinds.is_empty() {
        pieces.push(summary.kinds.join(", "));
    }
    if summary.failed > 0 {
        pieces.push(format!("{} failed", summary.failed));
    }
    if summary.retried > 0 {
        pieces.push(format!("{} retried", summary.retried));
    }
    if summary.unknown > 0 {
        pieces.push(format!("{} unknown", summary.unknown));
    }
    pieces.extend(summary.running.clone());
    pieces.extend(summary.ms.map(seconds));
    pieces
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
                            .px(if narrow { space::LG } else { space::XXL })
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
                div()
                    .max_w(px(780.))
                    .w_full()
                    .mx_auto()
                    .px(if narrow { space::LG } else { space::XXL })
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
            ))
            .child(div().flex_1().min_h_0().child(conversation))
            .into_any_element()
    }
}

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
    /// The call itself, on one line: a command's line, else the tool and its arguments.
    pub call: Option<String>,
    pub why: Option<String>,
    pub source: Option<String>,
    pub asker: Option<String>,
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
                .rounded(px(9.))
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
                            .rounded(px(9.))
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
    block: Rc<Block>,
    /// When its block came.
    when: Option<u64>,
    /// A thought, a report or an edit's diff unfolded.
    open: bool,
    /// The reply or the thought as Markdown, in the pieces [`markdown_pieces`] cuts: a piece
    /// streamed parses the last one again, never the whole reply.
    markdown: Vec<Entity<MarkdownPiece>>,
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
    sub_agents: Vec<SubAgent>,
    /// The children of other machines, which fold away when they go.
    remote_rows: Listing<SubAgent>,
    /// A task's card: its sessions, as they come, and their marks.
    task_card: crate::bot_tasks::CardParts,
    card: Option<ApprovalCard>,
    icons: HashMap<String, Entity<StateIcon>>,
    pills: HashMap<String, Entity<Pill>>,
    /// Its question waits for the user's answer, as the daemon says: its card shows.
    asking: bool,
    /// It is a message the user sent from the composer: being sent, refused, or recorded since.
    sent: Option<Sent>,
    /// The lines of a card of links, and the pictures among them.
    links: LinksCard,
    /// The pictures of the conversation, which its reply draws where it wrote them.
    pictures: Option<Pictures>,
    /// The paths of files the daemon said, which its reply draws as links where it wrote them.
    paths: Option<crate::inline_paths::Paths>,
    /// It shows a reply of the agent: the pictures written in it are drawn.
    pictured: bool,
    /// The session its report comes from, as the delivery names it: the card opens it.
    opens: Option<crate::conversation::Opens>,
    /// The bot whose page it is on, a task's card's task as the page last read it, and whether it
    /// shows the work that led to it (`None`: it offers none). Given to it and changed as they
    /// change: a row that read the page to draw would be drawn again each time the page is.
    bot: Option<Rc<OfBot>>,
    task: Option<crate::bot_tasks::Task>,
    work: Option<bool>,
    /// The document of its card is the one open.
    document_open: bool,
    /// The card of a document is right under it: the line under it takes no more than the gap.
    over_card: bool,
    /// It is a message a bot told: its time stands over it, and is not said again under it.
    timed: bool,
    /// The steps of `memory` unfolded to what they read, by their call's id.
    memory_open: HashSet<String>,
    /// It was shown from a quote and is lit, and was ever: only then does it draw a light.
    lit: bool,
    ever_lit: bool,
    unlight: Option<Task<()>>,
    renders: usize,
}

/// What a row of a bot's page draws of the bot.
#[derive(PartialEq)]
struct OfBot {
    id: String,
    name: String,
    machine: Option<String>,
    show_work: bool,
    shell: WeakEntity<Shell>,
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
    fn view(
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
                work: None,
                document_open: false,
                over_card: false,
                timed: false,
                card,
                icons: HashMap::new(),
                pills: HashMap::new(),
                asking,
                sent: None,
                links: LinksCard::default(),
                pictures,
                paths,
                pictured: false,
                opens: None,
                memory_open: HashSet::new(),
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
    fn sending(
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
    fn set_bot(&mut self, bot: Option<Rc<OfBot>>, cx: &mut Context<Self>) {
        self.bot = bot;
        let says = match &*self.block {
            Block::Report { .. } | Block::TaskCard { .. } => true,
            Block::Notice { kind, .. } => kind == MEMORY_KIND,
            _ => false,
        };
        if says {
            cx.notify();
        }
    }

    /// The message being sent was refused (`Some`), or is sent again (`None`).
    fn set_waits(&mut self, waits: Option<String>, cx: &mut Context<Self>) {
        if let Some(sent) = self.sent.as_mut()
            && sent.waits != waits
        {
            sent.waits = waits;
            cx.notify();
        }
    }

    /// The bot tidies its memory, and reads the message being sent right after; or no longer.
    fn set_tidying(&mut self, tidying: bool, cx: &mut Context<Self>) {
        if let Some(sent) = self.sent.as_mut()
            && sent.tidying != tidying
        {
            sent.tidying = tidying;
            cx.notify();
        }
    }

    fn set_refused(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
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
    fn moved(&mut self, at: usize, when: Option<u64>, cx: &mut Context<Self>) {
        self.at = at;
        self.when = when;
        cx.notify();
    }

    /// The message being sent is recorded: the row is the daemon's, at `at`, in its place, and its
    /// ink and its line move to the sent state.
    fn recorded(&mut self, at: usize, block: Block, when: Option<u64>, cx: &mut Context<Self>) {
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
                    .text_size(px(11.5))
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
                        .text_size(px(11.5))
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
                            .leading(Icon::Edit)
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
    fn set_asking(&mut self, asking: bool, cx: &mut Context<Self>) {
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
    fn teller(&self, cx: &App) -> Option<SharedString> {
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
    fn words(&self) -> impl FnOnce() -> String + 'static {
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
                        pictures,
                        paths,
                        offset,
                        depth,
                        run: block.map(|block| crate::run_block::RunBlock::new(self.seq, block)),
                        document: false,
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

    fn set_block(&mut self, block: Block, cx: &mut Context<Self>) {
        self.pictured = matches!(block, Block::Text { .. });
        if let Block::Links { links } = &block {
            self.links.show(links, cx, |row: &mut Row| &mut row.links);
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
            Block::Steps { calls } => {
                for (at, call) in calls.iter().enumerate() {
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
    fn writes(&self, written: &str) -> bool {
        matches!(&*self.block, Block::Text { text } if text.contains(written))
    }

    /// A path it writes was said: its text is drawn again, the path a link.
    fn paths_changed(&mut self, cx: &mut Context<Self>) {
        if let Block::Text { text } = &*self.block {
            let text = text.clone();
            self.set_markdown(&text, false, false, cx);
            cx.notify();
        }
    }

    /// A picture it writes was said, read or no longer awaited: its pieces draw it again.
    fn pictures_changed(&mut self, cx: &mut Context<Self>) {
        for piece in &self.markdown {
            piece.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    }

    /// Its reply is still being written, or no longer. Whether that changed it.
    fn set_arriving(&mut self, arriving: bool, cx: &mut Context<Self>) -> bool {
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
    fn append(&mut self, piece: &str, cx: &mut Context<Self>) {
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
        .mono(11.5)
        .text_color(ink)
        .when_some(said.clone(), |d, said| d.reads(said))
        .children(said)
        .test_support()
}

/// The lines of an edit as they are drawn: each after its sign.
fn diff_text(lines: &[DiffLine]) -> String {
    let line = |line: &DiffLine| match line {
        DiffLine::Removed(text) => format!("- {text}"),
        DiffLine::Added(text) => format!("+ {text}"),
    };
    lines.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// What the folded line of a block of steps says of who let them through: each of the Auto judge
/// and Full mode, with how many when not all of them.
fn allowed_said(calls: &[Call]) -> String {
    let mut bys: Vec<(&str, usize)> = Vec::new();
    for by in calls.iter().filter_map(|call| call.allowed_by.as_deref()) {
        match bys.iter_mut().find(|(seen, _)| *seen == by) {
            Some((_, n)) => *n += 1,
            None => bys.push((by, 1)),
        }
    }
    bys.iter()
        .map(|(by, n)| match *n == calls.len() {
            true => format!(" · allowed by {by}"),
            false => format!(" · {n} allowed by {by}"),
        })
        .collect()
}

/// What the folded sub-agents card says: how many there are and in which state, as in
/// `23 sub-agents · 21 completed · 2 running`, and how many wait for the user, who are counted
/// there and not under their state.
fn sub_agents_said(agents: &[SubAgent], cx: &App) -> (String, usize) {
    let asks = agents.iter().filter(|agent| agent.asks).count();
    let mut line = format!(
        "{} {}",
        agents.len(),
        if agents.len() == 1 {
            "sub-agent"
        } else {
            "sub-agents"
        }
    );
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
fn as_typed(text: &str) -> String {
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

/// How many bytes of `ahead` are an address the Markdown renderer links without a mark (GFM's
/// autolink literal): `http://`, `https://` or `www.` after a character that does not continue a
/// word, to the next space or `<`, less the punctuation that ends a sentence and a closing
/// bracket nothing opened.
fn address(previous: Option<char>, ahead: &str) -> Option<usize> {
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
fn quoted_blocks(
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
struct QuoteAt {
    row: WeakEntity<Row>,
    /// Which piece of the row's Markdown.
    piece: usize,
    /// How far under the top of its item in the list the piece's text starts.
    head: Pixels,
    /// From the corner of the piece's text, and how large that text was.
    at: gpui_kit::Point<Pixels>,
    text: gpui_kit::Size<Pixels>,
    /// It stands under the passage: there was no room over it when it was selected.
    under: bool,
}

/// How far under the end of a selection Quote stands when it has no room over it: its line, which
/// the next click of a sequence is still for.
const QUOTE_UNDER: Pixels = px(14.);

/// How tall Quote is: the kit's floating button, its frame and the gap under it.
pub(crate) fn quote_height() -> Pixels {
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

/// A text drawn as Markdown on its own, in a selection scope of its own: a pull request's
/// description, a comment. It is drawn as a reply is.
pub struct MarkdownText {
    pieces: Vec<Entity<MarkdownPiece>>,
    scope: TextSelectionScopeId,
}

impl MarkdownText {
    pub fn new(text: &str, cx: &mut App) -> Self {
        Self::drawn(text, false, cx)
    }

    /// In the muted ink, as a thought is.
    pub fn quiet(text: &str, cx: &mut App) -> Self {
        Self::drawn(text, true, cx)
    }

    fn drawn(text: &str, muted: bool, cx: &mut App) -> Self {
        let scope = TextSelectionScopeId::new();
        let pieces = markdown_pieces(text)
            .into_iter()
            .map(|piece| {
                let state = cx.new(|cx| TextViewState::markdown(piece, cx));
                cx.new(|_| MarkdownPiece::alone(state, muted, scope, piece.len()))
            })
            .collect();
        Self { pieces, scope }
    }

    pub fn view(&self, id: impl Into<ElementId>) -> AnyElement {
        markdown_view(id.into(), &self.pieces, self.scope).into_any_element()
    }
}

/// A reply or a thought, its Markdown pieces one under the other, in one text-cursor region: the
/// pointer keeps the I-beam from its first line to its last, gaps between the pieces included. A
/// press in a gap begins the selection in this message too.
fn markdown_view(
    id: ElementId,
    pieces: &[Entity<MarkdownPiece>],
    scope: TextSelectionScopeId,
) -> impl IntoElement {
    text_region(id)
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            crate::text_scope::press(scope, window, cx)
        })
        .flex()
        .flex_col()
        .gap(TextViewStyle::default().paragraph_gap())
        .children(pieces.iter().cloned())
        .test_support()
}

/// One piece of a reply's or a thought's Markdown, its own view: a piece streamed draws the last
/// one again, and the others as they were.
///
/// A selection stays in the message it begins in, the scope of its row: the kit orders the text
/// views of a selection by the order they painted in the last frame, and a retained view that did
/// not paint keeps the order of an older one, so a selection across two messages saw its ends
/// swap from one frame to the next and its highlight jump between them, which blinked. Within
/// one message there is one view, or a few in their order.
pub struct MarkdownPiece {
    state: Entity<TextViewState>,
    /// A thought's, in the muted ink.
    muted: bool,
    /// Its inline code is the commands of a message the user typed: the accent's chip.
    chips: bool,
    scope: TextSelectionScopeId,
    /// It is the end of a reply still arriving: a block it draws whose fence is open waits.
    arriving: bool,
    /// Its text while it arrives: a block of code whose fence is still open stays plain.
    text: Option<Arc<str>>,
    /// What colours its blocks of code, and what it was made for (`crate::highlight`).
    highlighter: Option<(crate::highlight::Made, crate::highlight::Highlighter)>,
    /// The page of the conversation it is in, whose picture viewer opens a block it draws larger.
    /// A text outside a conversation (a pull request's description, a comment) draws no block.
    pub(crate) page: Option<WeakEntity<SessionPage>>,
    /// Its text may hold a block the window draws: only then is it given the plugin, so that the
    /// others are never parsed again for it.
    draws: bool,
    /// The length of the text it was last given, to tell a piece that grew from one that did not.
    bytes: usize,
    /// The pictures of the conversation, when it is a piece of the agent's reply: a paragraph
    /// made of one picture is drawn as it (`crate::inline_pictures`).
    pictures: Option<Pictures>,
    /// The paths of the conversation the daemon said, when its text writes one as a link: drawn
    /// by their plugin (`crate::inline_paths`).
    paths: Option<crate::inline_paths::Paths>,
    /// It is a block of a document: larger, its titles in their sizes, its tables without a frame.
    document: bool,
    /// Where it starts in its text: what tells its blocks from those of the other pieces.
    offset: usize,
    /// How many lists deep it is in the reply it was cut from.
    depth: usize,
    /// It is a shell block of an agent's reply, which the user may run (#2140).
    pub(crate) run: Option<crate::run_block::RunBlock>,
    /// How many times it was drawn.
    renders: usize,
}

impl MarkdownPiece {
    /// A block of a document (`document_page.rs`), selected with the others in `scope`.
    pub(crate) fn article(text: &str, scope: TextSelectionScopeId, cx: &mut App) -> Entity<Self> {
        let state = cx.new(|cx| TextViewState::markdown(text, cx));
        cx.new(|_| Self {
            document: true,
            ..Self::alone(state, false, scope, text.len())
        })
    }

    /// A piece of a text outside a conversation: it draws no block of its own.
    fn alone(
        state: Entity<TextViewState>,
        muted: bool,
        scope: TextSelectionScopeId,
        bytes: usize,
    ) -> Self {
        Self {
            state,
            muted,
            chips: false,
            scope,
            arriving: false,
            text: None,
            highlighter: None,
            page: None,
            draws: false,
            bytes,
            pictures: None,
            paths: None,
            document: false,
            offset: 0,
            depth: 0,
            run: None,
            renders: 0,
        }
    }

    /// It is the shell block `block` of the message `seq`, or none.
    fn set_block(
        &mut self,
        seq: u64,
        block: Option<crate::run_block::ShellBlock>,
        cx: &mut Context<Self>,
    ) {
        let changed = match (&mut self.run, block) {
            (Some(run), Some(block)) => run.set_block(block),
            (None, None) => false,
            (run, block) => {
                *run = block.map(|block| crate::run_block::RunBlock::new(seq, block));
                true
            }
        };
        if changed {
            cx.notify();
        }
    }

    /// Whether it is given the parser of pictures: only a piece of a reply that writes one.
    pub fn draws_pictures(&self) -> bool {
        self.pictures.is_some()
    }

    /// Whether it is given the plugin of paths: only a piece of a reply that writes one the
    /// daemon said.
    pub fn draws_paths(&self) -> bool {
        self.paths.is_some()
    }

    /// Its highlighter, made again only when the colours, the highlights made or its text while
    /// it arrives change: the view reads a block's colours again only from a new one.
    fn highlighter(
        &mut self,
        ink: gpui_kit::Hsla,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> crate::highlight::Highlighter {
        let syntax = gpui_design_system::syntax(cx);
        let made = crate::highlight::made(syntax, ink, self.muted, self.text.clone(), cx);
        if made.fading() {
            window.request_animation_frame();
        }
        if let Some((kept, highlighter)) = &self.highlighter
            && *kept == made
        {
            return highlighter.clone();
        }
        let highlighter = crate::highlight::highlighter(cx.entity_id(), &made, cx);
        self.highlighter = Some((made, highlighter.clone()));
        highlighter
    }
}

impl Render for MarkdownPiece {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        crate::timings::built::<Self>(cx);
        let scope = self.scope;
        // The scope is set where the view paints: a piece drawn again alone paints without its
        // row around it.
        let p = palette(cx);
        let ink = if self.muted { p.mute } else { p.text };
        let highlighter = self.highlighter(ink, window, cx);
        let mut style = markdown_style(&p, self.muted);
        let (offset, arriving) = (self.offset, self.arriving);
        let (mut highlighter, mut corner, mut foot) = (highlighter, None, None);
        if self.run.is_some() {
            // Its ground and its frame are the foot's too, around both.
            let room = code_block_style(CODE_ACTIONS_ROOM + RUN_ROOM).border_0();
            style = style
                .with_code_background(gpui_kit::transparent_black())
                .with_code_block(room);
        }
        if let Some(run) = &mut self.run {
            // A command still arriving may be cut: it is read once the reply ended.
            if !arriving && run.unread() {
                let piece = cx.weak_entity();
                cx.defer(move |cx| {
                    piece.update(cx, |piece, cx| piece.check_run(cx)).ok();
                });
            }
            highlighter = run.dimmed(highlighter, (ink, p.card2), window, cx);
            corner = Some(run.corner(offset, arriving, cx.weak_entity()));
            foot = Some((run.foot(offset, &p, window, cx), run.seen()));
        }
        if self.document {
            style = document_style(style, &p);
        }
        if self.chips {
            style = style.with_inline_code(gpui_kit::HighlightStyle {
                color: Some(p.acc),
                background_color: Some(p.acc.opacity(0.14)),
                font_weight: Some(gpui_kit::FontWeight::MEDIUM),
                ..Default::default()
            });
        }
        let text = div()
            .when(self.document, |d| {
                d.text_size(px(15.)).line_height(gpui_kit::relative(1.65))
            })
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                crate::text_scope::press(scope, window, cx)
            })
            .child({
                let mut view = TextView::new(&self.state)
                    .style(style)
                    .shared_code_block_highlighter(highlighter);
                // Each plugin behind its own gate: a piece of the conversation holding a mermaid
                // fence draws it, a piece of a reply writing a picture shows it. A piece given
                // neither is never parsed again for them.
                let drawn = match (self.draws, self.page.clone()) {
                    (true, Some(page)) => Some(crate::drawn_blocks::DrawnBlocks::extensions(
                        self.arriving,
                        page,
                    )),
                    _ => None,
                };
                let drawn = match (drawn, self.paths.clone()) {
                    (drawn, Some(paths)) => Some(
                        drawn
                            .unwrap_or_default()
                            .plugin(crate::inline_paths::PathLinks(paths)),
                    ),
                    (drawn, None) => drawn,
                };
                let drawn = match self.document {
                    true => Some(
                        drawn
                            .unwrap_or_default()
                            .plugin(crate::references::References),
                    ),
                    false => drawn,
                };
                if let Some(drawn) = drawn {
                    view = view.markdown_extensions(drawn);
                }
                let view = view
                    .image_source(no_image)
                    .on_link_click(|url, _, _, cx| crate::tunnels::open_markdown_link(url, cx))
                    .code_block_actions(move |block, window, cx| match &corner {
                        Some(corner) => crate::run_block::corner(corner.clone(), window, cx),
                        None => code_actions(block, offset, &p).into_any_element(),
                    });
                match self.pictures.clone() {
                    Some(pictures) => {
                        let machine = crate::machines::shown_machine(cx);
                        view.markdown_block_parser(crate::inline_pictures::figure_of)
                            .markdown_block_renderer(
                                crate::inline_pictures::FIGURE,
                                move |node, _, cx| pictures.draw(node, machine.as_deref(), cx),
                            )
                    }
                    None => view,
                }
            });
        let depth = self.depth;
        let text = match foot {
            Some((foot, seen)) => crate::run_block::ground(depth, &p, window)
                .child(seen)
                .child(text)
                .child(foot),
            None if depth > 0 => {
                let body = window.text_style().font_size.to_pixels(window.rem_size());
                div().pl(crate::run_block::indent(depth, body)).child(text)
            }
            None => text,
        };
        // In its scope only while a text of another message is being selected (`text_scope.rs`).
        match crate::text_scope::scoped(scope, cx) {
            true => text.text_selection_scope(scope).into_any_element(),
            false => text.into_any_element(),
        }
    }
}

/// How a reply's Markdown is drawn, in Flottille's palette alone: a thought (`muted`) in the muted
/// ink. A table's frame, header and cells are set here too, or the view draws them on its own
/// theme's surface, white.
pub fn markdown_style(p: &Palette, muted: bool) -> TextViewStyle {
    let ink = if muted { p.mute } else { p.text };
    TextViewStyle::default()
        .with_foreground(ink)
        .with_muted_foreground(p.mute)
        .with_link(p.acc)
        .with_selection(p.sel)
        .with_code_background(p.card2)
        .with_code_block(code_block_style(CODE_ACTIONS_ROOM))
        .with_inline_code(gpui_kit::HighlightStyle {
            color: Some(p.text),
            background_color: Some(p.card2),
            ..Default::default()
        })
        .with_table(gpui_kit::StyleRefinement::default().bg(p.card))
        .with_table_cell(gpui_kit::StyleRefinement::default().text_color(ink))
        .with_border(p.line)
        .with_dark(p.bg.l < 0.5)
}

/// [`markdown_style`] for a document: its titles in the sizes of a page, its links in the ink of
/// the text, its tables of lines alone.
fn document_style(style: TextViewStyle, p: &Palette) -> TextViewStyle {
    let clear = p.bg.opacity(0.);
    style
        .with_link(p.text)
        .with_heading(|level| {
            let (size, height) = gpui_design_system::markdown_field::title_size(level);
            gpui_kit::StyleRefinement::default()
                .text_size(px(size))
                .line_height(gpui_kit::relative(height))
        })
        .with_table(
            gpui_kit::StyleRefinement::default()
                .bg(clear)
                .border_0()
                .border_b_1()
                .text_size(px(14.)),
        )
        .with_table_head(
            gpui_kit::StyleRefinement::default()
                .bg(clear)
                .text_size(px(12.5))
                .text_color(p.faint),
        )
        .with_table_cell(
            gpui_kit::StyleRefinement::default()
                .border_color(clear)
                .pl(gpui_kit::Pixels::ZERO)
                .pr(space::MD),
        )
}

/// What the corner of a code block keeps free on the right: the Copy button, 28 px, and its margin.
const CODE_ACTIONS_ROOM: Pixels = px(44.);
/// What Run takes beside Copy: its 28 px and the gap between them.
const RUN_ROOM: Pixels = px(36.);

/// A code block's text: its right edge is the room of its buttons, which sit in the corner over it.
fn code_block_style(room: Pixels) -> gpui_kit::StyleRefinement {
    gpui_kit::StyleRefinement::default()
        .mono(12.)
        .rounded(px(8.))
        .pr(room)
}

/// The corner of a fenced code block: its language, which the view stops drawing once it is given
/// actions, and Copy, which puts the block's text, as it is shown (masked already), on the
/// clipboard and says it in a toast; a shell block of an agent's reply has its own
/// (`run_block.rs`). The ids carry where the block starts in its text, whose piece is at `offset`.
fn code_actions(
    block: &gpui_kit::base::text::CodeBlock,
    offset: usize,
    p: &Palette,
) -> impl IntoElement + use<> {
    let at = offset + block.span.map_or(0, |span| span.start);
    let code = block.code().to_string();
    div()
        .flex()
        .items_center()
        .gap(space::SM)
        .children(block.lang().filter(|lang| !lang.is_empty()).map(|lang| {
            div()
                .id(ElementId::Name(format!("code-language-{at}").into()))
                .text_size(px(11.))
                .text_color(p.faint)
                .reads(lang.clone())
                .child(lang)
                .test_support()
        }))
        .child(
            Button::icon(
                ElementId::Name(format!("copy-code-{at}").into()),
                Icon::Copy,
                "Copy",
            )
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(code.clone()));
                toast(Toast::success(COPIED), cx);
            }),
        )
}

/// Past this many bytes, a reply is cut into another Markdown piece where a block starts.
const MARKDOWN_PIECE: usize = 4096;

/// A reply cut into pieces that parse alone as they would together: each cut, once the piece
/// before it holds [`MARKDOWN_PIECE`] bytes, is before a line at the left margin that starts a
/// block (after a blank line, or a list item after a list item), never inside a fenced code
/// block. The parser reads again the last block of what it shows on every piece streamed, and
/// keeps the others by copying them all: in one piece, a long reply would cost more on each.
pub fn markdown_pieces(text: &str) -> Vec<&str> {
    let item = |line: &str| {
        let numbered = line.trim_start_matches(|c: char| c.is_ascii_digit());
        ["- ", "* ", "+ "].iter().any(|m| line.starts_with(m))
            || (numbered.len() < line.len() && numbered.starts_with(". "))
    };
    let (mut pieces, mut start, mut at) = (Vec::new(), 0, 0);
    let mut fences = crate::stream_markdown::Fences::default();
    let mut previous: Option<&str> = None;
    for line in text.split_inclusive('\n') {
        let margin = line.starts_with(|c: char| !c.is_whitespace());
        let starts_block = previous.is_some_and(|p| p.trim().is_empty() || (item(p) && item(line)));
        if !fences.open() && margin && starts_block && at - start >= MARKDOWN_PIECE {
            pieces.push(&text[start..at]);
            start = at;
        }
        fences.read(line);
        previous = Some(line);
        at += line.len();
    }
    pieces.push(&text[start..]);
    pieces
}

/// An image of a reply is never loaded: its address, which the agent wrote, would reach what the
/// gate does not see.
pub fn no_image(_: &SharedUri) -> ImageSource {
    ImageSource::Custom(Arc::new(|_, _| {
        Some(Err(ImageCacheError::Asset("images are not loaded".into())))
    }))
}

/// What Copy puts on the clipboard, and the toast says.
pub const COPIED: &str = "Copied";

/// What a message a bot told offers of the work that led to it, folded above it.
pub const SEE_ITS_WORK: &str = "See its work";
pub const HIDE_ITS_WORK: &str = "Hide its work";

/// See its work, or Hide its work, on a message a bot told: a tab stop, whose focus shows the
/// message's line as the pointer does.
struct ItsWork {
    page: WeakEntity<SessionPage>,
    at: usize,
    open: bool,
    focus: FocusHandle,
    /// How far its focus shows the line it is in.
    lit: f32,
}

impl ItsWork {
    fn new(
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
/// bubble. `work`: See its work beside them, which the Tab key reaches too. `tight`, 0 to 1: how
/// far the line gives its height back to what is under it, down to the gap between the two.
#[allow(clippy::too_many_arguments)]
fn said(
    id: String,
    content: impl IntoElement,
    end: bool,
    when: Option<u64>,
    text: String,
    work: Option<ItsWork>,
    tight: f32,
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
                .h(px(28.) * (1. - tight) + row_gap() * tight)
                .mt(space::XS * (1. - tight))
                .mb(row_gap() * -tight)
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
                            .mono(11.)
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

/// How far the line under the message of row `at` is in the gap over the card of a document.
fn tight_line(at: usize, over_card: bool, window: &mut Window, cx: &mut App) -> f32 {
    let id = ElementId::Name(format!("row-{at}-over-card").into());
    fade(id, over_card, PANEL, window, cx)
}

/// The button that copies a file's whole path, the one a line cut with an ellipsis stands for.
/// Its click is its own: it neither opens the edit nor folds the steps.
fn copy_path(id: ElementId, path: &str) -> Button {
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
                        .rounded(px(10.))
                        .bg(p.acc.opacity(0.14 * lit))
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
                    let documents: Vec<Option<FromDocument>> =
                        quotes.iter().map(FromDocument::of).collect();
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
                        // One of a document opens it where it is written.
                        if let Some(from) = crate::quotes::shown_of(id)
                            .and_then(|at| documents.get(at).cloned().flatten())
                        {
                            if let Some(page) = &page_of_text {
                                page.update(cx, |page, cx| page.show_quoted_document(&from, cx));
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
                            .max_w(px(540.))
                            .flex()
                            .flex_col()
                            .gap(space::SM)
                            .bg(p.card2)
                            .rounded_tl(px(14.))
                            .rounded_tr(px(14.))
                            .rounded_bl(px(14.))
                            .rounded_br(px(4.))
                            .p(space::SM)
                            .noted(SharedString::from(text.clone()))
                            .when_some(self.label(), |d, from| {
                                d.child(
                                    div()
                                        .id(id("message-from"))
                                        .flex()
                                        .justify_end()
                                        .px(space::SM)
                                        .mono(11.5)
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
                let tight = tight_line(self.at, self.over_card, window, cx);
                said(
                    said_id,
                    message,
                    true,
                    self.when,
                    text.clone(),
                    None,
                    tight,
                    p,
                )
                .into_any_element()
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
                    .mono(11.5)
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
                    // One width for the whole fold: the card is as wide as the conversation lets
                    // it be, folded, unfolding and open.
                    .when(!*sent, |d| d.w_full())
                    .max_w(px(540.))
                    .flex()
                    .flex_col()
                    .border_1()
                    .border_color(p.line2)
                    .rounded_tl(px(14.))
                    .rounded_tr(px(14.))
                    .rounded_br(px(14.))
                    .rounded_bl(px(4.))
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
                                        .text_size(px(13.5))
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
                    0.,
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
                    .text_size(px(13.))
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
                            .mt(px(8.))
                            .ml(px(6.))
                            .pl(space::LG)
                            .border_l_1()
                            .border_color(p.line)
                            .text_size(px(13.))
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
                        .text_size(px(13.))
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
                    .when_some(author, |d, (me, letter)| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(space::SM)
                                .mb(px(5.))
                                .mono(11.5)
                                .text_color(p.faint)
                                .child(
                                    div()
                                        .size(px(20.))
                                        .rounded(px(6.))
                                        .bg(p.text)
                                        .text_color(p.bg)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .mono(10.)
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
                        let tight = tight_line(self.at, self.over_card, window, cx);
                        self.said_text(reply, work, tight, p).into_any_element()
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
                                            .mono(12.5)
                                            .child(SharedString::from(call.name.clone()))
                                            .children(call.allowed_by.as_ref().map(|by| {
                                                let said =
                                                    SharedString::from(format!("allowed by {by}"));
                                                div()
                                                    .id(ElementId::Name(
                                                        format!("step-{}-{at}-allowed", self.at)
                                                            .into(),
                                                    ))
                                                    .text_size(px(11.5))
                                                    .text_color(p.faint)
                                                    .reads(said.clone())
                                                    .child(said)
                                                    .test_support()
                                            }))
                                            .when(call.state == CallState::Interrupted, |d| {
                                                d.child(
                                                    div()
                                                        .mono(10.)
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
                                                    .mono(11.5)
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
                                                    .mono(11.5)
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
                            .child(div().flex_none().mono(11.).text_color(p.faint).child(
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
                        .mono(12.)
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
                    true => "Sub-agents".to_owned(),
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
                                    .text_size(px(12.))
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
                self.links.draw(self.at, links, &open, cx)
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
                            .mono(12.)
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
                    .mono(12.)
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
                            .mono(12.)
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
                    .mono(12.)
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
                                        (None, true) => d.mono(12.).whitespace_normal().child(
                                            growing(id("notice-whole"), div().child(detail)),
                                        ),
                                        (None, false) => {
                                            d.mono(12.).whitespace_normal().child(detail)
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
                                        .text_size(px(13.))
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
                                    .mono(12.)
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
            Block::Document(handed) => {
                crate::documents::card(handed, self.document_open, &self.page, window, cx)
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

impl Row {
    /// See its work, when it is a message a bot told that offers it.
    fn its_work(&self, window: &mut Window, cx: &mut App) -> Option<ItsWork> {
        let open = self.work.filter(|_| self.root)?;
        Some(ItsWork::new(&self.page, self.at, open, window, cx))
    }

    /// The reply with its time and Copy under it, its whole text copied, and what a bot's
    /// message offers of the work that led to it.
    fn said_text(
        &self,
        content: impl IntoElement,
        work: Option<ItsWork>,
        tight: f32,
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
            tight,
            p,
        )
    }

    /// A request in the conversation is one neutral line where it happened, "Request #1 · Read
    /// .env", which lights its card in the rail; once answered, the record of the outcome. The
    /// card, with Allow and Deny, is in the rail: the page says that the user is needed there,
    /// once.
    fn render_card(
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
            .rounded(px(9.))
            .border_1()
            .cursor_pointer()
            .text_size(px(13.))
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
                    .mono(11.)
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
            .mono(12.)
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
    fn render_asked(&self, moved: bool, cx: &App) -> AnyElement {
        let asked = match &*self.block {
            Block::Asked { text, .. } => text.clone(),
            _ => String::new(),
        };
        let p = palette(cx);
        let id = |part: &str| ElementId::Name(format!("row-{}-{part}", self.at).into());
        let title = gpui_design_system::quoted_title(&self.title(cx));
        let said = match self.pilot(cx) {
            Some(pilot) => format!(
                "{title} asks its lead {}",
                gpui_design_system::quoted_title(&pilot)
            ),
            None => format!("{title} asks its lead"),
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
                            .text_size(px(12.5))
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
    fn render_vault_ask(&mut self, ask: VaultAsk, cx: &mut Context<Self>) -> AnyElement {
        crate::vault_ask::line(self.at, &ask, palette(cx))
    }

    /// The connection the agent's accepted request left waiting for the user's review: the card
    /// says so, with the way into the review; it folds away once the review is done.
    fn render_connection_review(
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
    fn render_question(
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
            .rounded(px(9.))
            .border_1()
            .cursor_pointer()
            .text_size(px(13.))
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
    fn title(&self, cx: &App) -> String {
        self.page
            .upgrade()
            .map(|page| page.read(cx).opened.title.clone())
            .unwrap_or_else(|| self.me.clone())
    }
}

/// The element id of "launched by <launcher>" in the header of an agent the session launched.
pub const LAUNCHED_BY: &str = "session-launched-by";

/// What the bar of an agent the session launched adds while its question waits for its launcher.
pub const LAUNCHER_ANSWERS: &str =
    "Its launcher answers at the end of its turn; you can answer here too.";

/// The element id of Stop in the bar of an agent the session launched.
pub const STOP_SHOWN: &str = "stop-shown";

/// The toast of a Stop of an agent the session launched that its machine refused.
pub const NOT_STOPPED: &str = "The agent was not stopped";

/// What a led session's page says above its composer, before its pilot's name.
/// The line above a led session's composer: it names no session, whose title would make it a
/// paragraph.
pub const LED_NOTE: &str = "Your messages go straight to this session; its lead is not asked.";

impl SessionPage {
    /// Who leads the session (`led by …`) or started it (`started by …`), small, beside its
    /// place; it fades and narrows away when the session is detached.
    fn by_line(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let said = match (&self.opened.led_by, &self.opened.started_by) {
            (Some(by), _) => Some((by.clone(), "session-led-by")),
            (None, Some(by)) => Some((by.clone(), "session-started-by")),
            (None, None) => None,
        };
        if let Some((said, id)) = &said {
            self.by_said = (SharedString::from(said.clone()), id);
        }
        let t = fade("session-by-line", said.is_some(), PANEL, window, cx);
        if t <= 0.0 {
            return div().into_any_element();
        }
        let (said, id) = self.by_said.clone();
        let p = palette(cx);
        div()
            .min_w_0()
            .overflow_hidden()
            .opacity(t)
            .when(t < 1.0, |d| d.max_w(px(320. * t)))
            .text_size(px(12.))
            .text_color(p.faint)
            // The title on one line, cut, in emphasis: never a sentence wrapped around it.
            .child(gpui_design_system::quoted(
                id,
                match id {
                    "session-led-by" => "led by ",
                    _ => "started by ",
                },
                &said,
                "",
                window,
                cx,
            ))
            .into_any_element()
    }
}

pub use flottille_protocol::words::{BASE_SAYS, EXCEPTION_SAYS, LEAVE_SAYS};

/// What an agent writes, as the timings name what asked for a frame of the clock.
const WRITING: &str = "writing";

/// The time a thought took, or has taken so far: it ticks only while the thought runs.
pub struct ThinkingTimer {
    since: u64,
    until: Option<u64>,
}

/// A thought shorter than this has no measure worth showing (`0.0s`): it says no time.
const SHORTEST_THOUGHT: u64 = 100;

/// Whether a thought that ran from `since` to `until` (still running when `None`) says its time.
fn timed(since: u64, until: Option<u64>) -> bool {
    until.is_none_or(|until| until.saturating_sub(since) >= SHORTEST_THOUGHT)
}

impl ThinkingTimer {
    fn new(since: u64, until: Option<u64>) -> Self {
        Self { since, until }
    }

    fn end(&mut self, until: Option<u64>, cx: &mut Context<Self>) {
        self.until = until;
        cx.notify();
    }

    pub fn is_ticking(&self) -> bool {
        self.until.is_none()
    }

    /// The time the thought took, or has taken so far.
    pub fn time(&self) -> String {
        let until = self.until.unwrap_or_else(now_ms);
        seconds(until.saturating_sub(self.since))
    }
}

impl Render for ThinkingTimer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.is_ticking() {
            // Ten times a second, on the window's clock.
            let now = cx.background_executor().now();
            clock::draw_at(
                "thought",
                cx.weak_entity(),
                cx.entity_id(),
                now,
                clock::EVERY_THIRD,
                window,
                cx,
            );
        }
        div().mono(12.).child(SharedString::from(self.time()))
    }
}

/// An agent's row in the rail.
#[derive(Clone, Debug, PartialEq)]
pub struct RailAgent {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub model: Option<String>,
    /// Its provider and model, as a line.
    pub runs_on: String,
    /// Its model and effort, by name: what a child's row says before what it does.
    pub model_effort: String,
    pub depth: u64,
    /// The agent that launched it; `None` for the root.
    pub parent: Option<String>,
    /// A child that completed or was stopped: the rail gathers those under one folded row.
    pub ended: bool,
    /// How much of its context it used, in percent.
    pub context: Option<u64>,
    /// The tokens its context holds, when the window's size is not known yet.
    pub context_tokens: Option<u64>,
    /// What it does, in a few words.
    pub doing: String,
    /// It waits between turns for what happens outside (`doing` says what).
    pub waits_on_subscription: bool,
    /// Flottille compacts its conversation.
    pub compacting: bool,
    /// Between turns, it waits for its quota's reset: how its state says it.
    pub out_of_quota: Option<String>,
    pub status: Entity<Status>,
    /// What the parts of Flottille the user can turn off say of it (`agent.tree`).
    pub extensions: serde_json::Value,
    /// A session an agent of the tree leads: a lasting launch, its row says its place.
    pub lasting: bool,
    /// Its place, for a lasting launch: its workspace, `None` for the project's folder.
    pub place: Option<String>,
    /// What it asks its launcher, while it waits on it.
    pub asks: Option<String>,
    /// The most urgent mark of what is under it (`attention` of `agent.tree`): its row says it
    /// while it is folded (#1537).
    pub attention: Option<AgentState>,
}

/// A row of the rail: an agent, or the row of an agent that holds agents of its own, which folds
/// from its right what is under it: a review's checks and its findings, a launch's own launches
/// (#1537). An agent that ended has no row (`docs/design.md` §10, "The Agents panel").
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RailRow {
    Agent(String),
    Fold {
        holder: String,
        /// The rows behind it while it is unfolded: a review's checks, every one of them, ended
        /// or not; a launch's live agents, and theirs behind their own folds.
        count: usize,
        open: bool,
    },
}

/// The key a row's fold is animated and kept under.
pub fn fold_key(holder: &str) -> String {
    format!("fold:{holder}")
}

/// What [`rail_rows`] needs of an agent.
struct Node<'a> {
    id: &'a str,
    parent: Option<&'a str>,
    ended: bool,
    /// It is the pilot of a review: its row folds its passes.
    pilot: bool,
}

/// The rail's rows, in tree order. An agent that ended is left out, unless one of its
/// descendants has not ended: that one would be hidden with it. An agent below the root that
/// holds live agents of its own has a fold, as a review has: the rows behind an open one follow
/// it, in tree order.
fn rail_rows(nodes: &[Node], open: &HashSet<String>) -> Vec<RailRow> {
    fn children<'a, 'b>(
        nodes: &'b [Node<'a>],
        id: &'b str,
    ) -> impl Iterator<Item = &'b Node<'a>> + use<'a, 'b> {
        nodes.iter().filter(move |n| n.parent == Some(id))
    }
    fn all_ended(nodes: &[Node], id: &str) -> bool {
        children(nodes, id).all(|n| n.ended && all_ended(nodes, n.id))
    }
    fn descendants<'a>(nodes: &[Node<'a>], id: &str, out: &mut Vec<&'a str>) {
        for node in children(nodes, id) {
            out.push(node.id);
            descendants(nodes, node.id, out);
        }
    }
    fn walk(nodes: &[Node], open: &HashSet<String>, parent: &str, rows: &mut Vec<RailRow>) {
        for child in children(nodes, parent) {
            if child.ended && all_ended(nodes, child.id) {
                continue;
            }
            let mut behind = Vec::new();
            if child.pilot {
                let mut ids = Vec::new();
                descendants(nodes, child.id, &mut ids);
                behind.extend(ids.into_iter().map(|id| RailRow::Agent(id.to_owned())));
            } else {
                walk(nodes, open, child.id, &mut behind);
            }
            if behind.is_empty() && !child.pilot {
                rows.push(RailRow::Agent(child.id.to_owned()));
                continue;
            }
            let open = open.contains(&fold_key(child.id));
            rows.push(RailRow::Fold {
                holder: child.id.to_owned(),
                count: behind.len(),
                open,
            });
            if open {
                rows.extend(behind);
            }
        }
    }
    let known: HashSet<&str> = nodes.iter().map(|n| n.id).collect();
    let mut rows = Vec::new();
    for top in nodes
        .iter()
        .filter(|n| n.parent.is_none_or(|p| !known.contains(p)))
    {
        rows.push(RailRow::Agent(top.id.to_owned()));
        walk(nodes, open, top.id, &mut rows);
    }
    rows
}

/// The element id of the Agents list, which scrolls within its height.
pub const AGENTS_LIST: &str = "rail-agents-rows";

/// The share of the window's height the Agents list takes at most.
pub const AGENTS_SHARE: f32 = 0.5;

/// The height of a child's row in the rail, which the lines that tie it to its parent run over.
pub(crate) const RAIL_ROW: f32 = 44.;

/// The height of a one-line row of the rail's lists: a subscription.
pub const RAIL_LINE: f32 = 28.;

/// The most a list of the rail is tall (Subscriptions, Exceptions, Write access), about six
/// lines, past which it scrolls inside: the sections under it stay in sight (#1640).
pub const RAIL_LIST_MAX: f32 = 6. * RAIL_LINE;

/// The side of a row's status icon, which sits first on the row's first line.
const MARK: f32 = 16.;
/// The side of a machine's icon on the row of a launch on another machine.
const REMOTE_MARK: f32 = 13.;
/// The height of a row's first line, which holds its icon.
pub(crate) const FIRST_LINE: f32 = 20.;
/// The height of a row's second line, in the mono face at 11 pixels.
const SECOND_LINE: f32 = 15.;

/// Where a row of the rail at `depth` puts its status icon, the one place the lines that tie the
/// rows read it from (#1641): the middle of the icon from the row's left, and from the row's top,
/// on its first line, the lines being centred in the row; `second` is how much of a second line
/// it shows (0 to 1, as one unfolds or folds away).
fn mark_at(depth: u64, second: f32) -> (f32, f32) {
    let x = f32::from(space::LG) * depth as f32 + f32::from(space::SM) + MARK / 2.;
    let y = (RAIL_ROW - FIRST_LINE - SECOND_LINE * second) / 2. + FIRST_LINE / 2.;
    (x, y)
}

/// The column of a row's context gauge, the same on every row so that the gauges line up.
const GAUGE: Pixels = px(64.);

/// The lines the rail draws on a row to tie the children to their parent: a child turns right
/// into its row from the line that comes down from its parent, and that line goes on below the
/// turn while the parent has another child under this one, past every row between them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Lines {
    /// This row is its parent's first child listed: its line starts at the parent's row.
    first: bool,
    /// This row is a child and its parent has another child below it: the line goes on.
    below: bool,
    /// The levels (the depth of the children each ties) whose line goes on past this row.
    through: Vec<u64>,
    /// How much of a second line its parent's row shows (0 to 1), which moves the parent's icon
    /// up with its first line (#1641).
    parent_second_line: f32,
    /// The side of its parent's drawn icon, whose bottom its line leaves from.
    parent_glyph: f32,
}

/// The lines of each row of the rail, in order: `rows` holds, for each row, the parent and the
/// depth of a child's row, `None` for any other row (a root, the folded "ended" row).
fn rail_lines(rows: &[Option<(&str, u64)>]) -> Vec<Lines> {
    // Where the children of each parent start and stop, and their depth.
    let mut spans: HashMap<&str, (usize, usize, u64)> = HashMap::new();
    for (at, row) in rows.iter().enumerate() {
        if let Some((parent, level)) = row {
            spans
                .entry(parent)
                .and_modify(|span| span.1 = at)
                .or_insert((at, at, *level));
        }
    }
    rows.iter()
        .enumerate()
        .map(|(at, row)| {
            let mut lines = Lines::default();
            for (parent, &(first, last, level)) in &spans {
                match row {
                    Some((own, _)) if own == parent => {
                        lines.first |= at == first;
                        lines.below |= at < last;
                    }
                    _ if first < at && at < last => lines.through.push(level),
                    _ => {}
                }
            }
            lines.through.sort_unstable();
            lines
        })
        .collect()
}

/// How a child's row is tied to its parent: how much of a second line it shows (0 to 1, which
/// moves its icon up with its first line) and the side of its icon's drawn shape, which its turn
/// ends against.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Turn {
    pub second: f32,
    pub glyph: f32,
}

/// Where the kit's connector runs on the rail's rows (#1641): each level's line under the
/// middle of its parent's icon, the turn ending against the left side of the child's drawn icon
/// (`glyph` wide), and a first child's line leaving from under its parent's drawn icon a row up.
fn tie_at(lines: &Lines, glyph: f32, p: Palette) -> TieAt {
    let (centre, _) = mark_at(0, 0.);
    let from = match lines.first {
        true => RAIL_ROW - mark_at(0, lines.parent_second_line).1 - lines.parent_glyph / 2.,
        false => 0.,
    };
    TieAt {
        indent: f32::from(space::LG),
        // A line of one pixel, centred on the icon.
        line: centre - 0.5,
        into: centre - glyph / 2.,
        from,
        ink: Some(p.line2),
    }
}

/// The levels whose line goes on past a row, as the kit's connector reads them: one entry for
/// each level from the first, up to `levels`.
fn through_of(lines: &Lines, levels: u64) -> Vec<bool> {
    (1..=levels)
        .map(|level| lines.through.contains(&level))
        .collect()
}

/// A row of the rail at `depth`, indented and tied to its parent by the lines `tie` says, which
/// come in over the row's own entrance: the one place a child's branch is drawn, through the
/// kit's connector, whether the row is an agent of the tree, a session its pilot leads or its
/// launch on another machine. A row that is no child (`child` `None`) carries only the lines that
/// go on past it. The lines are drawn over the row, so that a chosen row's fill does not hide
/// the end of its turn.
pub(crate) fn tied(
    key: &str,
    depth: u64,
    child: Option<Turn>,
    tie: &Lines,
    p: Palette,
    row: impl IntoElement,
    cx: &App,
) -> Div {
    let id = ElementId::Name(key.to_owned().into());
    let lines = match child {
        Some(turn) => {
            let kit = Tie {
                through: through_of(tie, depth.saturating_sub(1)),
                last: !tie.below,
            };
            let at = tie_at(tie, turn.glyph, p);
            // The bottom of the turn is a line of one pixel, centred on the icon's middle.
            let first_line = mark_at(depth, turn.second).1 + 0.5;
            Some(tree_tie_at(id, &kit, first_line, 1., &at, cx).into_any_element())
        }
        None if !tie.through.is_empty() => {
            let levels = tie.through.iter().copied().max().unwrap_or_default();
            let at = tie_at(tie, MARK, p);
            Some(tree_through(id, &through_of(tie, levels), &at, cx).into_any_element())
        }
        None => None,
    };
    div()
        .relative()
        .flex()
        .items_center()
        .pl(space::LG * depth as f32)
        .child(row)
        .children(lines.map(|lines| {
            div().absolute().top_0().left_0().w_full().child(enter(
                ElementId::Name(format!("elbow-{key}").into()),
                0,
                div().relative().w_full().h(px(RAIL_ROW)).child(lines),
            ))
        }))
}

/// The column of a row's status icon, first on its first line, where [`mark_at`] says it is.
pub(crate) fn mark_column(mark: impl IntoElement) -> Div {
    div()
        .size(px(MARK))
        .mr(space::SM)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(mark)
}

/// A row's second line, under its name, past the icon's column.
pub(crate) fn second_line_column(line: impl IntoElement) -> Div {
    div()
        .pl(space::LG + space::SM)
        .overflow_hidden()
        .whitespace_nowrap()
        .child(line)
}

/// Whether a root's row says, on a second line, what it waits for between turns.
fn says_what_it_waits_for(agent: &RailAgent) -> bool {
    agent.waits_on_subscription || agent.compacting || agent.out_of_quota.is_some()
}

/// Whether a review still runs, from its pilot's facts.
/// What an agent's row says under its name (#1537): the question it asks its launcher while it
/// waits on it; else, for a one-shot, its model and effort then what it does; for a lasting launch,
/// its place then what it does.
pub fn second_line(agent: &RailAgent) -> String {
    if let Some(asks) = &agent.asks {
        return format!("asks: {asks}");
    }
    let first = match agent.lasting {
        true => agent.place.clone().unwrap_or_else(|| "main".to_owned()),
        false => agent.model_effort.clone(),
    };
    match (first.as_str(), agent.doing.as_str()) {
        (first, "") => first.to_owned(),
        ("", doing) => doing.to_owned(),
        (first, doing) => format!("{first} · {doing}"),
    }
}

/// The rows of the Agents panels the user folded or unfolded, by their agent: kept while the
/// window is open, whatever page is shown meanwhile, never stored. Any other row is folded
/// (#1804).
#[derive(Default)]
struct RailFolds(HashMap<String, bool>);

impl gpui_kit::Global for RailFolds {}

/// What a row that holds agents says of them beside its own line: `3 agents`.
fn held_said(held: usize) -> String {
    format!("{held} agent{}", if held == 1 { "" } else { "s" })
}

/// What a review's row says under its title, from its pilot's facts: `3/4 checks · 2 findings`,
/// and how it ended once it did.
pub fn review_said(facts: &serde_json::Value) -> String {
    let review = &facts["review"];
    let mut said = format!(
        "{}/{} checks",
        review["passes"]["done"].as_u64().unwrap_or(0),
        review["passes"]["total"].as_u64().unwrap_or(0)
    );
    match review["state"].as_str() {
        Some("done") => {
            let found = review["findings"].as_u64().unwrap_or(0);
            said.push_str(&format!(
                " · {found} finding{}",
                if found == 1 { "" } else { "s" }
            ));
        }
        Some("failed") => said.push_str(" · ended without its findings"),
        Some("stopped") => said.push_str(" · stopped"),
        _ => {}
    }
    if review["changed"].is_string() {
        said.push_str(" · the workspace changed");
    }
    said
}

/// The findings of a review, under its line: each its identifier, severity and confidence, its
/// place, what is wrong, and its status, which fades to a new one; each enters as it comes.
fn review_findings(pilot: &str, facts: &serde_json::Value, p: Palette) -> Vec<AnyElement> {
    let text = |value: &serde_json::Value| value.as_str().unwrap_or_default().to_owned();
    facts["review"]["shown"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(at, finding)| {
            let id = text(&finding["id"]);
            let place = match (finding["file"].as_str(), finding["lines"].as_str()) {
                (Some(file), Some(lines)) => format!(" · {file}:{lines}"),
                (Some(file), None) => format!(" · {file}"),
                _ => String::new(),
            };
            let head = format!(
                "{id} · {} · {}{place}",
                text(&finding["severity"]),
                text(&finding["confidence"])
            );
            let said = text(&finding["text"]);
            let status = match finding["status"].as_str() {
                Some("settle") => "to settle with you".to_owned(),
                Some(status) => status.to_owned(),
                None => String::new(),
            };
            let label = format!("{head} · {status}: {said}");
            enter(
                ElementId::Name(format!("rail-finding-{pilot}-{id}").into()),
                at,
                div()
                    .id(ElementId::Name(
                        format!("rail-finding-row-{pilot}-{id}").into(),
                    ))
                    .py(space::XS)
                    .px(space::SM)
                    .flex()
                    .flex_col()
                    .reads(label)
                    .child(
                        div()
                            .flex()
                            .gap(space::SM)
                            .text_size(px(11.))
                            .text_color(p.faint)
                            .child(head)
                            .child(changing(
                                ElementId::Name(format!("rail-finding-status-{pilot}-{id}").into()),
                                status,
                                |status| div().child(status).into_any_element(),
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.text)
                            .text_ellipsis()
                            .overflow_hidden()
                            .child(said),
                    )
                    .test_support(),
            )
            .into_any_element()
        })
        .collect()
}

/// A count of tokens as the row says it: `812`, `45k`, `1.2M`.
fn tokens(count: u64) -> String {
    match count {
        0..1000 => count.to_string(),
        1000..1_000_000 => format!("{}k", count / 1000),
        _ => format!("{:.1}M", count as f64 / 1_000_000.0),
    }
}

/// The rail: the session's agents, its workspace and its facts.
pub struct SessionRail {
    page: WeakEntity<SessionPage>,
    agents: Vec<RailAgent>,
    marks: HashMap<String, Entity<StateIcon>>,
    /// How far each fold of a row is unfolded (a review's, a launch's): what is under it stays
    /// drawn until a fold ends.
    ended_folds: HashMap<String, EndedFold>,
    /// The agents that came into the tree since it was first read: their rows unfold on the next
    /// frame (#1537).
    arriving: HashSet<String>,
    /// The rows that came, drawn folded until a frame has passed.
    coming: HashSet<String>,
    /// When each agent that ended while its row was drawn ended: its row folds away over
    /// [`PANEL`], then leaves the panel, which shows no ended agent (#1537).
    leaving: HashMap<String, std::time::Instant>,
    /// How far the Agents list is scrolled within its height.
    agents_scroll: ScrollHandle,
    /// How far the bar of each agent's gauge is filled, following the use.
    gauges: HashMap<String, Motion>,
    /// How many task runs each agent last had going: its row says it while the count folds away.
    last_runs: HashMap<String, usize>,
    /// The sessions and children started on other machines the rail has drawn: one that is gone
    /// from the tree's launches folds away with its last words.
    remote_seen: HashMap<String, crate::model::RemoteAgent>,
    /// When each of them left the tree's launches: its row is folding away, and is forgotten,
    /// with the lines it was in, once it has folded.
    remote_left: HashMap<String, std::time::Instant>,
    /// The sessions the session leads: a row each among its Agents, but for those launched on
    /// another machine, whose row is their launch's.
    led: crate::leads::LedRows,
    selected: String,
    workspace: Option<String>,
    project: String,
    place: Option<PlaceFacts>,
    /// The daemon answered for the place (with facts, or with none): until then the Workspace
    /// section waits as a skeleton.
    place_known: bool,
    /// The "⋯" menu of the WORKSPACE section.
    menu: Entity<Menu>,
    /// The Agents and Workspace sections are open under their headings, as the user left them:
    /// open at first (#1690).
    agents_open: bool,
    workspace_open: bool,
    /// A bot's page's rail: its open tasks, its agents, then what it listens to, and no other
    /// section (#2124, #2365). Which are unfolded is the shell's, which keeps it for the bot
    /// (#2251).
    bot: Option<Entity<crate::bot_tasks::TaskList>>,
    listens: Option<Entity<ListenList>>,
    /// How far its Tasks are scrolled within their height.
    tasks_scroll: ScrollHandle,
    /// The documents it handed; whether the section is open on a session's, whose heading
    /// is its own; how far they are scrolled.
    documents: Option<Entity<DocumentList>>,
    documents_open: bool,
    documents_scroll: ScrollHandle,
    /// The same of what it listens to.
    listens_scroll: ScrollHandle,
    /// The "⋯" of each of a bot's agents: open its conversation, stop it.
    bot_agent_menus: HashMap<String, Entity<Menu>>,
    /// The scroll to a task shown from its card, while it moves.
    scrolling: Option<Motion>,
    /// A ticket is linked to the place (or its tracker is being read), as the menu says.
    linked: bool,
    /// The place is a workspace, which the menu can remove.
    removable: bool,
    /// The "⋯" menu of the root's row: it reloads, compacts, detaches and ends the session.
    agent_menu: Entity<Menu>,
    /// The agent that started the session, which the menu detaches it from.
    detach: Option<String>,
    /// The user keeps the session open: the Agents panel says it once, and the menu's switch is
    /// on.
    pinned: bool,
    /// The commands of the session's tree.
    commands: Entity<CommandList>,
    /// What the agents of the session's tree wait for outside Flottille.
    subscriptions: Entity<SubscriptionList>,
    /// The browsers its agents drive (#1691).
    browsers: Entity<BrowserList>,
    /// The leaves that let the session write to another, or another to write to it.
    leaves: Entity<LeaveList>,
    /// The rules of the gate the user lifted for the session.
    exceptions: Entity<ExceptionList>,
    /// The requests that wait for the user, pinned at the rail's bottom.
    waiting: Entity<Waiting>,
    /// The scroll of the sections above what waits.
    scroll: ScrollHandle,
    /// Where a ticket is typed to link it, made when the section first shows a workspace.
    ticket_field: Option<Entity<InputState>>,
    /// The user chose "Link a ticket…": the field shows under the Ticket line.
    linking: bool,
    /// What the daemon said of the ticket typed.
    ticket_error: Option<SharedString>,
    /// The last ticket the place had, drawn while its line folds away after an unlink.
    last_ticket: Option<TicketFacts>,
    /// The last spec the session was said to write or develop, drawn while its line folds away.
    last_spec: Option<crate::extensions::specs::OfSession>,
    _ticket_subscription: Option<Subscription>,
    /// "Remove workspace…" was chosen: the confirmation is open.
    confirming: bool,
    /// Its teardown steps' boxes, in order, set to their defaults when it opens.
    teardown_checked: Vec<bool>,
    /// The daemon is removing the workspace: the section says so until it answers.
    removing: bool,
    /// The workspace is gone: the section folds away and the page stays.
    removed: bool,
    renders: usize,
}

impl SessionRail {
    /// The "⋯" menu of the root's row.
    pub fn agent_menu(&self) -> &Entity<Menu> {
        &self.agent_menu
    }

    /// The "⋯" menu of the Workspace section.
    pub fn workspace_menu(&self) -> &Entity<Menu> {
        &self.menu
    }

    fn new(
        page: WeakEntity<SessionPage>,
        root: String,
        opened: &Opened,
        cx: &mut Context<Self>,
    ) -> Self {
        let rail = cx.entity().downgrade();
        let removable = opened.place.is_some();
        let detach = opened.started_by.clone();
        let agent_menu = cx.new(|cx| agent_menu(&page, detach.as_deref(), false, cx));
        let menu = cx.new(|cx| workspace_menu_of(&page, &rail, removable, false, cx));
        let commands = cx.new(|_| CommandList::new(page.clone()).of_agent(root.clone()));
        let subscriptions = cx.new(|_| SubscriptionList::new(page.clone()));
        let browsers = cx.new(|_| BrowserList::new(page.clone()));
        let leaves = cx.new(|_| LeaveList::new(page.clone(), root.clone()));
        let exceptions = cx.new(|_| ExceptionList::new(page.clone(), root.clone()));
        let waiting = cx.new(|cx| Waiting::new(page.clone(), cx));
        Self {
            page,
            commands,
            subscriptions,
            browsers,
            leaves,
            exceptions,
            waiting,
            scroll: ScrollHandle::new(),
            agents: Vec::new(),
            marks: HashMap::new(),
            arriving: HashSet::new(),
            coming: HashSet::new(),
            leaving: HashMap::new(),
            agents_scroll: ScrollHandle::new(),
            ended_folds: HashMap::new(),
            gauges: HashMap::new(),
            last_runs: HashMap::new(),
            remote_seen: HashMap::new(),
            remote_left: HashMap::new(),
            led: crate::leads::LedRows::default(),
            menu,
            linked: false,
            removable,
            agent_menu,
            detach,
            pinned: false,
            selected: root,
            workspace: opened.place.clone(),
            project: opened.project.clone(),
            place: None,
            place_known: false,
            agents_open: true,
            bot: None,
            listens: None,
            tasks_scroll: ScrollHandle::new(),
            documents: None,
            documents_open: true,
            documents_scroll: ScrollHandle::new(),
            listens_scroll: ScrollHandle::new(),
            bot_agent_menus: HashMap::new(),
            scrolling: None,
            workspace_open: true,
            ticket_field: None,
            linking: false,
            ticket_error: None,
            last_ticket: None,
            last_spec: None,
            _ticket_subscription: None,
            confirming: false,
            teardown_checked: Vec::new(),
            removing: false,
            removed: false,
            renders: 0,
        }
    }

    /// The session it stood in for started: its root is `root` now.
    fn started(&mut self, root: String, cx: &mut Context<Self>) {
        // The sections keep the folds the user left them in (#1690).
        let open = (
            self.commands.read(cx).open,
            self.leaves.read(cx).open,
            self.exceptions.read(cx).open,
        );
        self.commands = cx.new(|_| {
            let mut list = CommandList::new(self.page.clone()).of_agent(root.clone());
            list.open = open.0;
            list
        });
        self.leaves = cx.new(|_| {
            let mut list = LeaveList::new(self.page.clone(), root.clone());
            list.open = open.1;
            list
        });
        self.exceptions = cx.new(|_| {
            let mut list = ExceptionList::new(self.page.clone(), root.clone());
            list.open = open.2;
            list
        });
        self.selected = root;
        cx.notify();
    }

    /// Who started the session, as the daemon says now: the agent's menu offers Detach from it
    /// while there is one.
    pub fn set_detach(&mut self, by: Option<&str>, cx: &mut Context<Self>) {
        if self.detach.as_deref() == by {
            return;
        }
        self.detach = by.map(str::to_owned);
        let (page, detach) = (self.page.clone(), self.detach.clone());
        self.agent_menu = cx.new(|cx| agent_menu(&page, detach.as_deref(), self.pinned, cx));
        cx.notify();
    }

    /// Whether the session is pinned, as the daemon says now: the line unfolds or folds away, and
    /// the menu's switch, open or not, slides there.
    pub fn set_pinned(&mut self, pinned: bool, cx: &mut Context<Self>) {
        if self.pinned == pinned {
            return;
        }
        self.pinned = pinned;
        self.agent_menu.update(cx, |menu, cx| {
            menu.set_switch(&ElementId::Name("rail-agent-pin".into()), pinned, cx)
        });
        cx.notify();
    }

    /// The Workspace menu says what applies to the ticket: it is made again when a ticket is
    /// linked or unlinked.
    fn sync_menu(&mut self, cx: &mut Context<Self>) {
        let linked = self
            .place
            .as_ref()
            .is_some_and(|place| place.ticket.is_some() || place.ticket_pending);
        if self.linked == linked {
            return;
        }
        self.linked = linked;
        let (page, rail, removable) = (self.page.clone(), cx.entity().downgrade(), self.removable);
        self.menu = cx.new(|cx| workspace_menu_of(&page, &rail, removable, linked, cx));
    }

    /// "Remove workspace…": the confirmation opens, unless the workspace is already going.
    fn ask_removal(&mut self, cx: &mut Context<Self>) {
        if self.removing || self.removed {
            return;
        }
        self.teardown_checked = self.teardown().iter().map(|s| s.checked).collect();
        self.confirming = true;
        cx.notify();
    }

    /// Where the workspace's files stay, when its removal waits for a disk that is not mounted.
    fn left(&self) -> Option<&str> {
        let place = self.place.as_ref().filter(|place| place.waits_for_disk)?;
        place.folder.as_deref()
    }

    /// The workspace's teardown steps, as its facts last said.
    fn teardown(&self) -> &[crate::teardown::TeardownBox] {
        self.place
            .as_ref()
            .map(|place| &place.teardown[..])
            .unwrap_or_default()
    }

    /// A box of the removal's teardown clicked.
    fn toggle_teardown(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(checked) = self.teardown_checked.get_mut(index) {
            *checked = !*checked;
            cx.notify();
        }
    }

    /// The confirmation's "Remove workspace": the same command the project page's place sends.
    fn remove_workspace(&mut self, cx: &mut Context<Self>) {
        self.confirming = false;
        let Some(name) = self.workspace.clone() else {
            return;
        };
        self.removing = true;
        let teardown = self.teardown();
        let command = Command::RemoveWorkspace {
            project: self.project.clone(),
            name,
            steps: (!teardown.is_empty())
                .then(|| crate::teardown::chosen(teardown, &self.teardown_checked)),
        };
        self.page
            .update(cx, |page, cx| page.perform(command, cx))
            .ok();
        cx.notify();
    }

    /// What the daemon answered to the removal: a toast says it; once removed, the section folds
    /// away, and the page stays.
    fn removal_answered(
        &mut self,
        refused: Option<&str>,
        done: Removed<'_>,
        cx: &mut Context<Self>,
    ) {
        if !std::mem::take(&mut self.removing) {
            return;
        }
        let name = self.workspace.clone().unwrap_or_default();
        toast(removal_toast(&name, refused, done), cx);
        self.removed = refused.is_none();
        cx.notify();
    }

    /// The field a ticket is typed in.
    pub fn ticket_field(&self) -> Option<&Entity<InputState>> {
        self.ticket_field.as_ref()
    }

    pub fn ticket_error(&self) -> Option<&str> {
        self.ticket_error.as_deref()
    }

    /// The user chose "Link a ticket…": the field shows, for the ticket to be typed.
    fn start_linking(&mut self, cx: &mut Context<Self>) {
        self.linking = true;
        cx.notify();
    }

    /// Links the workspace to the ticket typed, or to none (`None`).
    fn link_ticket(&mut self, ticket: Option<String>, cx: &mut Context<Self>) {
        let Some(name) = self.workspace.clone() else {
            return;
        };
        self.ticket_error = None;
        let command = Command::LinkTicket {
            project: self.project.clone(),
            name,
            ticket,
        };
        self.page
            .update(cx, |page, cx| page.perform(command, cx))
            .ok();
        cx.notify();
    }

    /// The daemon linked what was typed, and the field empties; or it says why not.
    fn ticket_answered(
        &mut self,
        refused: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match refused {
            None => {
                self.ticket_error = None;
                self.linking = false;
                if let Some(field) = self.ticket_field.clone() {
                    field.update(cx, |field, cx| field.set_value("", window, cx));
                }
            }
            Some(why) => self.ticket_error = Some(why.into()),
        }
        cx.notify();
    }

    pub fn agents(&self) -> &[RailAgent] {
        &self.agents
    }

    /// What the rail draws of the agents: the ones in their place, and the folded rows.
    pub fn rows(&self, cx: &App) -> Vec<RailRow> {
        self.rows_among(&self.open_keys(cx))
    }

    /// Whether a row's fold is open: as the user left it, else folded (#1804).
    fn review_open(&self, pilot: &str, cx: &App) -> bool {
        cx.try_global::<RailFolds>()
            .and_then(|folds| folds.0.get(pilot))
            .copied()
            .unwrap_or(false)
    }

    /// The keys of the folds that are open.
    fn open_keys(&self, cx: &App) -> HashSet<String> {
        self.agents
            .iter()
            .filter(|a| self.review_open(&a.id, cx))
            .map(|a| fold_key(&a.id))
            .collect()
    }

    /// Folds or unfolds a row's fold, over [`PANEL`], and keeps what the user chose while the
    /// window is open.
    pub fn toggle_review(&mut self, pilot: &str, cx: &mut Context<Self>) {
        if !self.agents.iter().any(|a| a.id == pilot) {
            return;
        }
        let open = !self.review_open(pilot, cx);
        cx.default_global::<RailFolds>()
            .0
            .insert(pilot.to_owned(), open);
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        self.ended_folds
            .entry(fold_key(pilot))
            .or_insert_with(|| EndedFold::at(!open))
            .animate(open, now, reduce);
        self.sync_marks(cx);
        cx.notify();
    }

    /// The children this tree started on other machines that the rail draws in the tree, under
    /// the agent that started them, as a child of this machine: the live ones and those folding
    /// away, in the order of their keys.
    fn remote_children(&self) -> impl Iterator<Item = &crate::model::RemoteAgent> {
        let mut children: Vec<_> = self
            .remote_seen
            .values()
            .filter(|found| found.kind != "led" && self.agents.iter().any(|a| a.id == found.caller))
            .collect();
        children.sort_by(|a, b| a.key.cmp(&b.key));
        children.into_iter()
    }

    /// [`SessionRail::rows`] with the folds of `open` unfolded. An agent whose row folds away
    /// keeps it until the fold ends.
    fn rows_among(&self, open: &HashSet<String>) -> Vec<RailRow> {
        rail_rows(&self.nodes(), open)
    }

    /// How many agents each row that holds some has under it, at any depth, as its rows would be
    /// listed unfolded.
    fn held(&self) -> HashMap<String, usize> {
        let nodes = self.nodes();
        let all: HashSet<String> = nodes.iter().map(|n| fold_key(n.id)).collect();
        let mut held: HashMap<String, usize> = HashMap::new();
        let rows = rail_rows(&nodes, &all);
        let parent_of: HashMap<&str, &str> = nodes
            .iter()
            .filter_map(|n| n.parent.map(|p| (n.id, p)))
            .collect();
        for row in &rows {
            let id = match row {
                RailRow::Agent(id) | RailRow::Fold { holder: id, .. } => id.as_str(),
            };
            let mut at = parent_of.get(id).copied();
            while let Some(parent) = at {
                *held.entry(parent.to_owned()).or_default() += 1;
                at = parent_of.get(parent).copied();
            }
        }
        held
    }

    /// The agents of the tree and its launches on other machines, as [`rail_rows`] reads them.
    fn nodes(&self) -> Vec<Node<'_>> {
        self.agents
            .iter()
            .map(|a| Node {
                id: &a.id,
                parent: a.parent.as_deref(),
                ended: a.ended && !self.leaving.contains_key(&a.id),
                pilot: a.extensions["review"]["kind"] == "pilot",
            })
            .chain(self.remote_children().map(|remote| Node {
                id: &remote.key,
                parent: Some(&remote.caller),
                ended: false,
                pilot: false,
            }))
            .collect()
    }

    /// The Workspace section's "⋯" menu.
    pub fn menu(&self) -> &Entity<Menu> {
        &self.menu
    }

    pub fn place(&self) -> Option<&PlaceFacts> {
        self.place.as_ref()
    }

    /// The state the mark of `agent`'s row in the Agents list is drawn with.
    pub fn mark_of(&self, agent: &str, cx: &App) -> Option<AgentState> {
        let icon = self.marks.get(agent)?;
        Some(icon.read(cx).status().read(cx).state())
    }

    /// How far the Agents list can scroll within its height: zero when it holds all its rows.
    pub fn agents_overflow(&self) -> f32 {
        f32::from(self.agents_scroll.max_offset().y)
    }

    /// How far the rail is scrolled, in pixels from its top.
    pub fn scrolled(&self) -> Pixels {
        -self.scroll.offset().y
    }

    /// Lights the card of request `number`, in sight at the rail's bottom.
    pub fn reveal(&mut self, key: RequestKey, cx: &mut Context<Self>) {
        self.waiting
            .update(cx, |waiting, cx| waiting.point_at(key, cx));
    }

    pub fn renders(&self) -> usize {
        self.renders
    }

    /// Makes it a bot's rail: its tasks, its agents, then what it listens to.
    fn set_bot(
        &mut self,
        tasks: Entity<crate::bot_tasks::TaskList>,
        listens: Entity<ListenList>,
        cx: &mut Context<Self>,
    ) {
        cx.observe(&tasks, |_, _, cx| cx.notify()).detach();
        cx.observe(&listens, |_, _, cx| cx.notify()).detach();
        self.bot = Some(tasks);
        self.listens = Some(listens);
        cx.notify();
    }

    fn set_documents(&mut self, documents: Entity<DocumentList>, cx: &mut Context<Self>) {
        cx.observe(&documents, |_, _, cx| cx.notify()).detach();
        self.documents = Some(documents);
    }

    /// Whether it is a bot's rail.
    pub fn is_bot(&self) -> bool {
        self.bot.is_some()
    }

    /// The bot's agents its rail lists, by their rows' keys: its own children that run, here and
    /// on other machines; not the bot itself, not the sessions it leads (its tasks') nor what is
    /// under one. The one list that gives the count, the toggle's words and the rows.
    pub fn bot_agents(&self, cx: &App) -> Vec<String> {
        let Some(root) = self
            .agents
            .iter()
            .find(|a| a.depth == 0)
            .map(|a| a.id.clone())
        else {
            return Vec::new();
        };
        let here = self
            .agents
            .iter()
            .filter(|a| self.is_bot_agent(&root, a))
            .filter(|a| !a.ended && !self.leaving.contains_key(&a.id))
            .map(|a| a.id.clone());
        // Those of other machines as the news of them arrives, drawn or not (a closed rail).
        let elsewhere: Vec<String> = cx
            .try_global::<crate::model::RemoteAgents>()
            .map(|launched| launched.0.clone())
            .unwrap_or_default()
            .into_iter()
            .filter(|found| found.kind != "led" && found.caller == root)
            // One that ended there has left, as one of this machine.
            .filter(|found| {
                !matches!(
                    found.mark,
                    AgentState::Completed | AgentState::Failed | AgentState::Stopped
                )
            })
            .map(|found| found.key)
            .collect();
        here.chain(elsewhere).collect()
    }

    /// Whether `agent` is one of the bot `root`'s own agents: its child, no session it leads.
    fn is_bot_agent(&self, root: &str, agent: &RailAgent) -> bool {
        agent.parent.as_deref() == Some(root) && !agent.lasting
    }

    fn set_agents(&mut self, agents: Vec<RailAgent>, cx: &mut Context<Self>) {
        if self.agents == agents {
            return;
        }
        for agent in &agents {
            if self.marks.contains_key(&agent.id) {
                continue;
            }
            // Its mark is the rail's own: a folded row says what it hides. It follows the agent's
            // state as it changes.
            let state = agent.status.read(cx).state();
            let shown = cx.new(|_| Status::new(state));
            cx.observe(&agent.status, |rail, _, cx| rail.sync_marks(cx))
                .detach();
            self.marks
                .insert(agent.id.clone(), cx.new(|cx| StateIcon::new(shown, cx)));
        }
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        // The gauges of the agents that left the rail go with them.
        self.gauges
            .retain(|id, _| agents.iter().any(|agent| &agent.id == id));
        // An agent that comes unfolds its row; one that ends folds its row away (#1537). The
        // first tree read is simply there.
        if !self.agents.is_empty() {
            for agent in &agents {
                match self.agents.iter().find(|before| before.id == agent.id) {
                    None if !agent.ended => {
                        self.arriving.insert(agent.id.clone());
                    }
                    Some(before) if agent.ended && !before.ended => {
                        self.leaving.insert(agent.id.clone(), now);
                    }
                    _ => {}
                }
            }
        }
        // So do a review's fold and the choice the user made of it.
        let here = |id: &str| agents.iter().any(|agent| agent.id == id);
        self.leaving.retain(|id, _| here(id));
        self.arriving.retain(|id| here(id));
        for gone in self.agents.iter().filter(|agent| !here(&agent.id)) {
            self.ended_folds.remove(&fold_key(&gone.id));
        }
        for agent in &agents {
            let fill = agent.context.unwrap_or(0) as f32;
            let had_bar = self
                .agents
                .iter()
                .any(|before| before.id == agent.id && before.context.is_some());
            match self.gauges.get_mut(&agent.id) {
                // The fill follows a change of the use; a bar that unfolds is already at its
                // share, and an agent first seen shows its gauge at once.
                Some(motion) if had_bar => motion.animate(fill, PANEL, now, reduce),
                Some(motion) => *motion = Motion::settled(fill),
                None => {
                    self.gauges.insert(agent.id.clone(), Motion::settled(fill));
                }
            }
        }
        self.agents = agents;
        // Each row's fold is as the user left it, the tree changing or not: one unfolded on a
        // page shown before is drawn unfolded at once (#1804).
        for at in 0..self.agents.len() {
            let id = self.agents[at].id.clone();
            let open = self.review_open(&id, cx);
            self.ended_folds
                .entry(fold_key(&id))
                .or_insert_with(|| EndedFold::at(open));
        }
        self.sync_marks(cx);
        cx.notify();
    }

    /// Draws each row's mark: its agent's state, or, while its row is folded, the most urgent
    /// mark of what it hides when that one is more urgent. It cross-fades as it changes.
    fn sync_marks(&mut self, cx: &mut Context<Self>) {
        let folded: HashSet<String> = self
            .rows_among(&self.open_keys(cx))
            .into_iter()
            .filter_map(|row| match row {
                RailRow::Fold {
                    holder,
                    open: false,
                    ..
                } => Some(holder),
                _ => None,
            })
            .collect();
        for agent in &self.agents {
            let own = agent.status.read(cx).state();
            let shown = match agent.attention.filter(|_| folded.contains(&agent.id)) {
                Some(held) if AgentState::strongest_held([own, held]) == Some(held) => held,
                _ => own,
            };
            if let Some(mark) = self.marks.get(&agent.id) {
                let status = mark.read(cx).status().clone();
                if status.read(cx).state() != shown {
                    status.update(cx, |status, cx| status.set(shown, cx));
                }
            }
        }
    }

    fn set_led(&mut self, lines: Vec<crate::leads::LedLine>, cx: &mut Context<Self>) {
        self.led.set(lines, cx);
        cx.notify();
    }

    fn set_selected(&mut self, selected: String, cx: &mut Context<Self>) {
        if self.selected != selected {
            self.commands
                .update(cx, |commands, cx| commands.show_agent(&selected, cx));
            self.selected = selected;
            cx.notify();
        }
    }

    /// The place's facts; `None` when the daemon has none (the workspace was removed).
    fn set_place(&mut self, place: Option<PlaceFacts>, cx: &mut Context<Self>) {
        let first = !std::mem::replace(&mut self.place_known, true);
        if self.place != place || first {
            self.place = place;
            self.sync_menu(cx);
            cx.notify();
        }
    }

    /// The forge's part of the place, when it answers; the rest of the place is not touched.
    fn set_forge(&mut self, forge: ForgeFacts, cx: &mut Context<Self>) {
        let Some(place) = &mut self.place else {
            return;
        };
        let ForgeFacts {
            pulls,
            forges,
            problem,
        } = forge;
        if place.forge_pending
            || place.pulls != pulls
            || place.forges != forges
            || place.forge_problem != problem
        {
            place.pulls = pulls;
            place.forges = forges;
            place.forge_problem = problem;
            place.forge_pending = false;
            cx.notify();
        }
    }

    /// The ticket's part of the place, when its tracker answers.
    fn set_ticket(&mut self, ticket: Option<TicketFacts>, cx: &mut Context<Self>) {
        let Some(place) = &mut self.place else {
            return;
        };
        if place.ticket_pending || place.ticket != ticket {
            place.ticket = ticket;
            place.ticket_pending = false;
            self.sync_menu(cx);
            cx.notify();
        }
    }
}

/// The ink the words of a launch's row take while they ask: that of the mark of what it waits
/// for, and, when nothing here names it, that of its own mark, which says the user is needed
/// there (`server · needs you`); else the muted one.
fn launch_ink(p: &Palette, asked: Option<AgentState>, mark: AgentState) -> gpui_kit::Hsla {
    asked
        .or((mark == AgentState::NeedsYou).then_some(mark))
        .map_or(p.faint, |state| state.colors(p).0)
}

/// The row of a session or a child this tree started on another machine, in the rail's Agents:
/// its machine's icon in its colour, its title, and the machine and its state. A click brings
/// that machine in front on it. It unfolds as it comes and folds away as it goes, and fades while
/// its machine is off. A session it leads says there too what it waits for, in place of its state,
/// and its failing pull request (`led`), as the row of one of this machine does, and sits under
/// its pilot as its child does, indented and joined by its branch line (`branch`).
fn remote_row(
    remote: &crate::model::RemoteAgent,
    present: bool,
    led: Option<crate::leads::Facts>,
    branch: Option<(&Lines, u64)>,
    (shell, page): (Option<WeakEntity<Shell>>, WeakEntity<SessionPage>),
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = palette(cx);
    let id = format!("rail-remote-{}", remote.agent);
    let off = fade(format!("{id}-off"), remote.offline, HOVER, window, cx);
    let (waits, ink) = match led {
        Some(led) => (led.waits, led.ink),
        None => (None, None),
    };
    // Its words take the ink of the mark of what it waits for, and give it back as it ends.
    let asks = waits.is_some() || remote.mark == AgentState::NeedsYou;
    let asking = fade(format!("{id}-asks"), asks, HOVER, window, cx);
    let ink = launch_ink(&p, ink, remote.mark);
    let said = SharedString::from(format!(
        "{} · {}",
        remote.machine,
        waits.as_deref().unwrap_or(&remote.state)
    ));
    let said_id = match waits {
        Some(_) => crate::leads::led_waits_id(&remote.key),
        None => ElementId::Name(format!("{id}-state").into()),
    };
    let shown = changed(
        &ElementId::Name(format!("{id}-said").into()),
        &said,
        window,
        cx,
    );
    let words = tipped_when_cut(
        div()
            .id(ElementId::Name(format!("{id}-words").into()))
            .mono(11.)
            .text_color(mix(p.faint, ink, asking))
            .text_ellipsis()
            .overflow_hidden()
            .opacity(shown)
            .child(said.clone()),
        said.clone(),
        window,
        cx,
    );
    let state = div().id(said_id).reads(said).child(words).test_support();
    // One launched here by an agent of another machine is read here.
    let machine = (!remote.here).then(|| remote.machine.clone());
    let launch = Launch {
        key: remote.key.clone(),
        agent: remote.agent.clone(),
        launcher: remote.caller.clone(),
        title: remote.title.clone(),
        lasting: remote.kind != "child",
    };
    let mark = crate::machines::mark(
        format!("{id}-mark"),
        &remote.icon,
        &remote.colour,
        REMOTE_MARK,
        window,
        cx,
    );
    let row = div()
        .id(ElementId::Name(format!("{id}-row").into()))
        .aria_label(SharedString::from(format!(
            "{} on {}",
            remote.title, remote.machine
        )))
        .w_full()
        .h(px(RAIL_ROW))
        .flex()
        .items_center()
        .gap(space::SM)
        .pl(space::SM)
        .pr(space::XS)
        .rounded(px(8.))
        .opacity(1.0 - 0.45 * off)
        .cursor_pointer()
        .child(
            div()
                .flex_1()
                .min_w_0()
                // Its icon on the first line, where its turn meets it (#1641); each line clips
                // its own words, and the icon's pulse is not clipped.
                .child(
                    div()
                        .h(px(FIRST_LINE))
                        .flex()
                        .items_center()
                        .child(mark_column(mark))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .medium()
                                .text_size(px(13.))
                                .text_ellipsis()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(SharedString::from(remote.title.clone())),
                        ),
                )
                .child(second_line_column(state)),
        )
        // It opens in its launcher's page, as an agent of its tree does, read on its machine
        // (#1537).
        .presses(move |_, _, cx| {
            if let (Some(shell), Some(page)) = (&shell, page.upgrade()) {
                let (machine, launch) = (machine.clone(), launch.clone());
                shell
                    .update(cx, |shell, cx| {
                        shell.show_launch(&page, machine, launch, cx)
                    })
                    .ok();
            }
        });
    let named = div()
        .id(ElementId::Name(id.clone().into()))
        .noted(SharedString::from(format!(
            "{} on {}",
            remote.title, remote.machine
        )))
        .when(branch.is_some(), |d| d.flex_1().min_w_0())
        .child(hoverable(row, move |d, t| d.bg(p.hover.opacity(t))))
        .test_support();
    let named = match branch {
        Some((tie, depth)) => {
            // A machine's icon is drawn at 13 px, below.
            let turn = Turn {
                second: 1.,
                glyph: REMOTE_MARK,
            };
            tied(&remote.key, depth, Some(turn), tie, p, named, cx).into_any_element()
        }
        None => named.into_any_element(),
    };
    presence(
        ElementId::Name(format!("{id}-block").into()),
        present,
        named,
    )
    .into_any_element()
}

/// How far from the edges of its section a task shown from its card stops: what the kit's
/// `ScrollArea` fades there.
const SECTION_EDGE: Pixels = px(16.);

/// A section of a bot's rail: its name in what the window keeps, its heading, its list and where
/// it scrolls.
struct BotSection<'a> {
    name: &'static str,
    heading: &'static str,
    title: &'static str,
    count: usize,
    area: &'static str,
    scroll: &'a ScrollHandle,
    list: AnyElement,
}

impl SessionRail {
    fn documents_count(&self, cx: &App) -> usize {
        let listed = self.documents.as_ref();
        listed.map_or(0, |listed| listed.read(cx).documents().len())
    }

    /// The documents of a session, as its Agents are listed: there once it handed one.
    fn documents_section(
        &self,
        rail: &WeakEntity<Self>,
        window: &mut Window,
        cx: &App,
    ) -> AnyElement {
        let count = self.documents_count(cx);
        let list = div()
            .id(crate::documents::AREA)
            .max_h(window.viewport_size().height * AGENTS_SHARE)
            .overflow_y_scroll()
            .track_scroll(&self.documents_scroll)
            .children(self.documents.clone())
            .test_support();
        presence(
            "rail-documents-shown",
            count > 0,
            div().pb(space::MD).child(
                gpui_design_system::Group::new(crate::documents::HEADING, "Documents", count)
                    .kept()
                    .header_height(px(32.))
                    .open(self.documents_open)
                    .on_toggle(rail_fold(rail.clone(), |rail: &mut Self, open| {
                        rail.documents_open = open
                    }))
                    .child(list),
            ),
        )
        .into_any_element()
    }
}

impl BotSection<'_> {
    /// Its heading, a click on which folds it, and its list, unfolded as it is `open`.
    fn drawn(
        self,
        open: bool,
        page: &WeakEntity<SessionPage>,
        rail: &WeakEntity<SessionRail>,
        window: &mut Window,
        cx: &mut App,
    ) -> crate::rail_layout::Section {
        let (name, area, scroll) = (self.name, self.area, self.scroll.clone());
        let (page, rail) = (page.clone(), rail.clone());
        let unfolded = fade(self.area, open, PANEL, window, cx);
        let surface = palette(cx).side;
        crate::rail_layout::Section {
            heading: gpui_design_system::Group::new(self.heading, self.title, self.count)
                .kept()
                .header_height(px(32.))
                .open(open)
                .on_toggle(move |open, _, cx| {
                    page.update(cx, |page, cx| page.set_bot_section(name, open, cx))
                        .ok();
                    rail.update(cx, |_, cx| cx.notify()).ok();
                })
                .into_any_element(),
            list: div().opacity(unfolded).child(self.list).into_any_element(),
            open: unfolded,
            there: 1.,
            scroll: self.scroll.clone(),
            area: Box::new(move |space, height| {
                div()
                    .opacity(unfolded)
                    .child(
                        gpui_design_system::ScrollArea::new(area, &scroll, height)
                            .fading(surface)
                            .child(space),
                    )
                    .into_any_element()
            }),
        }
    }
}

impl Render for SessionRail {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        crate::timings::built::<Self>(cx);
        crate::timings::shown_once_drawn("panel", window, cx);
        let p = palette(cx);
        // The sessions and children this tree started on other machines. A child among them that
        // reported has ended: it leaves the panel, as one of this machine (#1537).
        let remote = self
            .page
            .upgrade()
            .map(|page| page.read(cx).remote(cx))
            .unwrap_or_default();
        let now = cx.background_executor().now();
        // The live sessions and children this tree started on other machines: a row each, with
        // its machine's icon. One that is gone, or ended among its parent's, folds away with its
        // words, and is forgotten, with the lines it was in, once it has.
        let live: Vec<&crate::model::RemoteAgent> = remote.iter().collect();
        // One that comes unfolds its row into the panel (#1537); the first frame of the rail
        // draws what it holds as it is.
        for found in &live {
            let new = self
                .remote_seen
                .insert(found.key.clone(), (*found).clone())
                .is_none();
            if new && self.renders > 1 {
                self.arriving.insert(found.key.clone());
            }
            self.remote_left.remove(&found.key);
        }
        let reduce = cx.reduce_motion();
        let gone: Vec<String> = self
            .remote_seen
            .keys()
            .filter(|key| !live.iter().any(|found| &found.key == *key))
            .cloned()
            .collect();
        for key in gone {
            let left = *self.remote_left.entry(key.clone()).or_insert(now);
            if reduce || now.saturating_duration_since(left) >= PANEL {
                self.remote_seen.remove(&key);
                self.remote_left.remove(&key);
            } else {
                window.request_animation_frame();
            }
        }
        // An agent that ended keeps its row while it folds away, then leaves the panel.
        let left: Vec<String> = self
            .leaving
            .iter()
            .filter(|(_, at)| reduce || now.saturating_duration_since(**at) >= PANEL)
            .map(|(id, _)| id.clone())
            .collect();
        for id in left {
            self.leaving.remove(&id);
        }
        if !self.leaving.is_empty() {
            window.request_animation_frame();
        }
        // An agent that came unfolds its row: drawn folded until the frame that drew it so has
        // passed, however many times the rail is built meanwhile, then unfolding from nothing.
        for id in std::mem::take(&mut self.arriving) {
            if self.coming.insert(id.clone()) {
                cx.on_next_frame(window, move |rail, _, cx| {
                    rail.coming.remove(&id);
                    cx.notify();
                });
            }
        }
        let arriving = self.coming.clone();
        // A folding row still has what is under it until the fold ends.
        let open_now = self.open_keys(cx);
        let mut drawn_open = open_now.clone();
        for (parent, fold) in &mut self.ended_folds {
            if fold.motion.is_running(now) {
                window.request_animation_frame();
                drawn_open.insert(parent.clone());
            } else {
                fold.motion.settle(now);
            }
        }
        for motion in self.gauges.values_mut() {
            if motion.is_running(now) {
                window.request_animation_frame();
            } else {
                motion.settle(now);
            }
        }
        // The root alone is ended (the daemon refuses a child), and only while it is not ended.
        let endable = self.agents.iter().any(|a| {
            a.parent.is_none()
                && !matches!(
                    a.status.read(cx).state(),
                    AgentState::Failed | AgentState::Completed | AgentState::Stopped
                )
        });
        let listed = self.rows_among(&drawn_open);
        // The sessions it leads come last, as its children: those of this machine, then the
        // launches on other machines of the sessions it leads, then what its tree launched
        // there that no agent of the tree started.
        let in_tree: Vec<crate::model::RemoteAgent> = self.remote_children().cloned().collect();
        let mut seen: Vec<_> = self
            .remote_seen
            .values()
            .filter(|found| !in_tree.iter().any(|tree| tree.key == found.key))
            .cloned()
            .collect();
        seen.sort_by(|a, b| (a.kind != "led", &a.key).cmp(&(b.kind != "led", &b.key)));
        // A led session its tree holds is a row of that tree; one launched on another machine is
        // its launch's row.
        let held: HashMap<String, ()> = self
            .remote_seen
            .keys()
            .chain(self.agents.iter().map(|a| &a.id))
            .map(|key| (key.clone(), ()))
            .collect();
        self.led.sync(&held, cx);
        // The lines that tie each child to its parent, from the order the rows are drawn in.
        let mut keys: Vec<String> = listed
            .iter()
            .map(|row| match row {
                RailRow::Agent(id) | RailRow::Fold { holder: id, .. } => id.clone(),
            })
            .collect();
        let pilot = self.agents.iter().find(|a| a.depth == 0).map(|a| &a.id);
        let mut parents: Vec<Option<(&str, u64)>> = listed
            .iter()
            .map(|row| match row {
                RailRow::Agent(id) | RailRow::Fold { holder: id, .. } => self
                    .agents
                    .iter()
                    .find(|a| &a.id == id)
                    .and_then(|a| (a.depth > 0).then_some((a.parent.as_deref()?, a.depth))),
            })
            .collect();
        // A child of another machine is a child of its caller, one level under it.
        for (row, parent) in listed.iter().zip(&mut parents) {
            if let (RailRow::Agent(id), None) = (row, &*parent)
                && let Some(found) = in_tree.iter().find(|found| &found.key == id)
            {
                *parent = self
                    .agents
                    .iter()
                    .find(|a| a.id == found.caller)
                    .map(|caller| (caller.id.as_str(), caller.depth + 1));
            }
        }
        for key in self.led.keys().chain(
            seen.iter()
                .filter(|found| found.kind == "led")
                .map(|found| found.key.as_str()),
        ) {
            keys.push(key.to_owned());
            parents.push(pilot.map(|pilot| (pilot.as_str(), 1)));
        }
        // A parent's icon is on the first of its two lines; the root's second line, what it
        // waits for, unfolds and folds away, and its icon moves with it.
        let root_second = self
            .agents
            .iter()
            .find(|a| a.depth == 0)
            .map_or(0., |root| {
                let id = format!("rail-waiting-{}-lines", root.id);
                fade(id, says_what_it_waits_for(root), PANEL, window, cx)
            });
        let second_line_of = |parent: &str| match self.agents.iter().find(|a| a.id == parent) {
            Some(a) if a.depth == 0 => root_second,
            _ => 1.,
        };
        // A parent's icon as drawn in this frame, swaps included. Every agent of the rail has
        // its icon; a parent the rail does not list has none drawn, and no row of its own for a
        // line to leave from.
        let glyph_of = |id: &str| {
            self.marks
                .get(id)
                .map_or(0., |mark| mark.read(cx).drawn(cx))
        };
        let lines: HashMap<String, Lines> = keys
            .into_iter()
            .zip(
                rail_lines(&parents)
                    .into_iter()
                    .zip(&parents)
                    .map(|(mut lines, parent)| {
                        lines.parent_second_line =
                            parent.map_or(0., |(parent, _)| second_line_of(parent));
                        lines.parent_glyph = parent.map_or(MARK, |(parent, _)| glyph_of(parent));
                        lines
                    }),
            )
            .collect();
        let lines_of = |key: &str| lines.get(key).cloned().unwrap_or_default();
        // The chevrons of the rows that fold turn as what is under them folds.
        let turns: HashMap<String, f32> = listed
            .iter()
            .filter_map(|row| match row {
                RailRow::Fold { holder, .. } => {
                    Some((fold_key(holder), format!("rail-review-{holder}")))
                }
                RailRow::Agent(_) => None,
            })
            .map(|(key, id)| {
                let open = open_now.contains(&key);
                let id = ElementId::Name(id.into());
                (key, turning(id, open, window, cx))
            })
            .collect();
        // The "⋯" of each of a bot's agents, made once and dropped with it; one of another machine
        // has the same, its actions sent to that machine.
        if self.bot.is_some() {
            let keep = self.bot_agents(cx);
            self.bot_agent_menus.retain(|id, _| keep.contains(id));
            let shell = self.page.upgrade().map(|page| page.read(cx).shell.clone());
            let elsewhere = cx
                .try_global::<crate::model::RemoteAgents>()
                .map(|launched| launched.0.clone())
                .unwrap_or_default();
            for id in keep {
                if self.bot_agent_menus.contains_key(&id) {
                    continue;
                }
                let page = self.page.clone();
                let (open, stop): (Act, Act) = match elsewhere.iter().find(|found| found.key == id)
                {
                    Some(found) => {
                        let (machine, launch) = remote_launch(found);
                        let (shell, stops) = (shell.clone(), shell.clone());
                        let (there, agent) = (machine.clone(), launch.agent.clone());
                        let open: Act = Rc::new(move |cx: &mut App| {
                            show_remote(&shell, &page, &machine, &launch, cx)
                        });
                        // Stopped on its machine, by the Stop the page sends one of this machine.
                        let stop: Act = Rc::new(move |cx: &mut App| {
                            let Some(shell) = stops.as_ref().and_then(|s| s.upgrade()) else {
                                return;
                            };
                            let (there, session) = (there.clone(), agent.clone());
                            shell.update(cx, |shell, _| {
                                shell.reach_of(there).0.send(Command::Stop { session });
                            });
                        });
                        (open, stop)
                    }
                    None => {
                        let (a, b, stops) = (id.clone(), id.clone(), page.clone());
                        let open: Act = Rc::new(move |cx: &mut App| {
                            page.update(cx, |page, cx| page.select(&a, cx)).ok();
                        });
                        let stop: Act = Rc::new(move |cx: &mut App| {
                            stops.update(cx, |page, cx| page.stop_agent(&b, cx)).ok();
                        });
                        (open, stop)
                    }
                };
                let menu = cx.new(|cx| bot_agent_menu(&id, open, stop, cx));
                self.bot_agent_menus.insert(id, menu);
            }
        }
        let agent_menu = self.agent_menu.clone();
        // A row that holds agents says how many beside its own line, folded or not (#1804).
        let held = self.held();
        // An agent waiting on its wake says when it is due, as its row in the sidebar does.
        let wakes: HashMap<String, u64> = self
            .subscriptions
            .read(cx)
            .rows()
            .iter()
            .filter(|row| row.wake)
            .map(|row| (row.agent.clone(), row.expires_at))
            .collect();
        // The bar of a gauge unfolds, its gap with it, once the window's size is known.
        let bars: HashMap<String, f32> = self
            .agents
            .iter()
            .map(|agent| {
                let bar = fade(
                    format!("rail-context-bar-{}", agent.id),
                    agent.context.is_some(),
                    PANEL,
                    window,
                    cx,
                );
                (agent.id.clone(), bar)
            })
            .collect();
        // The task runs each agent has going, said on its row in the list while another agent is
        // shown: nothing running in the tree stays hidden.
        let mut going: HashMap<String, usize> = HashMap::new();
        for run in self.commands.read(cx).rows() {
            if run.running() && run.is_listed() {
                *going.entry(run.agent.clone()).or_default() += 1;
            }
        }
        self.last_runs.extend(going.clone());
        let counts: HashMap<String, f32> = self
            .agents
            .iter()
            .filter(|agent| agent.depth > 0)
            .map(|agent| {
                let on = agent.id != self.selected && going.contains_key(&agent.id);
                let id = format!("rail-runs-count-fade-{}", agent.id);
                (agent.id.clone(), fade(id, on, PANEL, window, cx))
            })
            .collect();
        let shell = self.page.upgrade().map(|page| page.read(cx).shell.clone());
        // A child of another machine, live or among the ended, drawn one level under its caller
        // with its branch line, as a child of this machine is.
        let bot = self.bot.is_some();
        let remote_child_row = |id: &str, window: &mut Window, cx: &mut App| {
            let found = in_tree.iter().find(|found| found.key == id)?;
            let depth = self
                .agents
                .iter()
                .find(|a| a.id == found.caller)
                .map_or(1, |a| a.depth + 1);
            // One that ended and is not folding away in the tree is gathered as it is.
            let here = (live.iter().any(|now| now.key == found.key)
                || !self.remote_seen.contains_key(&found.key))
                && !arriving.contains(&found.key);
            // A bot's agent of another machine has the row of one of this machine: machines are
            // one.
            if bot {
                let (shell, page) = (shell.clone(), self.page.clone());
                let (machine, launch) = remote_launch(found);
                let mark = crate::machines::mark(
                    format!("rail-remote-{}-mark", found.agent),
                    &found.icon,
                    &found.colour,
                    REMOTE_MARK,
                    window,
                    cx,
                )
                .into_any_element();
                return Some(bot_agent_row(
                    BotAgentRow {
                        id: found.key.clone(),
                        name: found.title.clone().into(),
                        said: format!("{} · {}", found.machine, found.state).into(),
                        mark,
                        selected: found.key == self.selected,
                        present: here,
                        menu: self.bot_agent_menus.get(&found.key).cloned(),
                        open: Rc::new(move |cx: &mut App| {
                            show_remote(&shell, &page, &machine, &launch, cx)
                        }),
                    },
                    window,
                    cx,
                ));
            }
            Some(remote_row(
                found,
                here,
                None,
                Some((&lines_of(&found.key), depth)),
                (shell.clone(), self.page.clone()),
                window,
                cx,
            ))
        };
        let rail = cx.entity().downgrade();
        // `fold` is `Some((open, turned))` on a review's row, which folds what is under it.
        let agent_row = |agent: &RailAgent,
                         tie: &Lines,
                         fold: Option<(bool, f32)>,
                         window: &mut Window,
                         cx: &mut App| {
            let mark = self.marks[&agent.id].clone();
            let page = self.page.clone();
            let target = agent.id.clone();
            // A bot's agent, as the prototype draws it (`bot_agent_row`).
            if bot {
                let id = agent.id.clone();
                let present = !self.leaving.contains_key(&id) && !arriving.contains(&id);
                return bot_agent_row(
                    BotAgentRow {
                        id: id.clone(),
                        name: agent.name.clone().into(),
                        said: second_line(agent).into(),
                        mark: mark.into_any_element(),
                        selected: id == self.selected,
                        present,
                        menu: self.bot_agent_menus.get(&id).cloned(),
                        open: Rc::new(move |cx: &mut App| {
                            if let Some(page) = page.upgrade() {
                                page.update(cx, |page, cx| page.select(&target, cx));
                            }
                        }),
                    },
                    window,
                    cx,
                );
            }
            let kid = agent.depth > 0;
            let runs = agent.runs_on.clone();
            // The root has no name on screen: what it runs on says it, alone on its row.
            let top_id = match kid {
                false => format!("rail-runs-on-{}", agent.id),
                true => format!("rail-name-{}", agent.id),
            };
            let review = agent.extensions["review"]["kind"] == "pilot";
            let (name, said) = match kid {
                false => (runs, None),
                // A review's line counts its checks already.
                true if review => (agent.name.clone(), Some(review_said(&agent.extensions))),
                // A session it leads is named by its own title, as the sidebar would.
                true => (
                    match agent.lasting {
                        true => self
                            .led
                            .title_of(&agent.id)
                            .unwrap_or(&agent.name)
                            .to_owned(),
                        false => agent.name.clone(),
                    },
                    Some(match held.get(&agent.id) {
                        Some(&held) if fold.is_some() => match second_line(agent) {
                            line if line.is_empty() => held_said(held),
                            line => format!("{line} · {}", held_said(held)),
                        },
                        _ => second_line(agent),
                    }),
                ),
            };
            let waiting_line = says_what_it_waits_for(agent).then(|| {
                SharedString::from(match wakes.get(&agent.id) {
                    _ if agent.compacting => COMPACTING.to_owned(),
                    _ if agent.out_of_quota.is_some() => {
                        agent.out_of_quota.clone().unwrap_or_default()
                    }
                    Some(at) => format!("waiting: wake at {}", clock(*at)),
                    None => agent.doing.clone(),
                })
            });
            // A child with task runs going says how many; a click opens it with its Runs section.
            let chip_t = counts.get(&agent.id).copied().unwrap_or_default();
            let runs_chip = (kid && chip_t > 0.).then(|| {
                let n = self.last_runs.get(&agent.id).copied().unwrap_or_default();
                let said = SharedString::from(format!("{n} run{}", if n == 1 { "" } else { "s" }));
                let (page, target) = (self.page.clone(), agent.id.clone());
                let chip = div()
                    .id(ElementId::Name(
                        format!("rail-runs-count-{}", agent.id).into(),
                    ))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(space::XS)
                    .h(px(18.))
                    .px(space::XS)
                    .rounded(px(5.))
                    .max_w(px(80.) * chip_t)
                    .opacity(chip_t)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .mono(10.5)
                    .text_color(p.faint)
                    .cursor_pointer()
                    .aria_label(said.clone())
                    .child(icon(Icon::Play).size(px(9.)))
                    .child(said)
                    .presses(move |_, _, cx| {
                        cx.stop_propagation();
                        if let Some(page) = page.upgrade() {
                            page.update(cx, |page, cx| page.select(&target, cx));
                        }
                    });
                hoverable(chip, move |d, t| {
                    d.bg(p.hover.opacity(t)).text_color(mix(p.faint, p.text, t))
                })
            });
            let bar = bars.get(&agent.id).copied().unwrap_or_default();
            let fill = self.gauges.get(&agent.id).map_or(0., |m| m.value(now));
            let gauge_text = match (agent.context, agent.context_tokens) {
                (Some(used), _) => Some((
                    format!("{}%", used.min(100)),
                    format!("{}% of the context used", used.min(100)),
                )),
                (None, Some(used)) => Some((
                    tokens(used),
                    format!("{} tokens in the context", tokens(used)),
                )),
                (None, None) => None,
            };
            let has_gauge = gauge_text.is_some();
            let gauge = match gauge_text {
                Some((text, label)) => {
                    // The share (or the tokens used) and its bar on one line, the share before it.
                    div()
                        .id(ElementId::Name(format!("rail-context-{}", agent.id).into()))
                        .w(GAUGE)
                        .flex()
                        .items_center()
                        .justify_end()
                        .mono(10.5)
                        .text_color(p.faint)
                        .reads(SharedString::from(label))
                        .child(
                            div()
                                .id(ElementId::Name(
                                    format!("rail-context-text-{}", agent.id).into(),
                                ))
                                .child(SharedString::from(text))
                                .test_support(),
                        )
                        // Drawn while it unfolds and while it folds away, too.
                        .when(agent.context.is_some() || bar > 0., |d| {
                            d.child(
                                div()
                                    .id(ElementId::Name(
                                        format!("rail-context-bar-{}", agent.id).into(),
                                    ))
                                    .ml(space::XS * bar)
                                    .w(px(32.) * bar)
                                    .h(px(3.))
                                    .flex_none()
                                    .rounded(px(2.))
                                    .bg(p.line2)
                                    .opacity(bar)
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h_full()
                                            .w(px(32. * fill.clamp(0., 100.) / 100.) * bar)
                                            .rounded(px(2.))
                                            .bg(p.mute),
                                    )
                                    .test_support(),
                            )
                        })
                        .test_support()
                        .into_any_element()
                }
                None => div().into_any_element(),
            };
            // The whole gauge unfolds and fades in when the first usage arrives.
            let gauge = presence(
                ElementId::Name(format!("rail-context-{}-block", agent.id).into()),
                has_gauge,
                gauge,
            );
            let named = SharedString::from(name.clone());
            // A bot's agent says its name whole, wrapped on as many lines as it takes (#2124).
            let name_element = match bot {
                true => div()
                    .id(ElementId::Name(top_id.into()))
                    .medium()
                    .text_size(px(13.))
                    .noted(SharedString::from(name.clone()))
                    // The rail's width less the mark's column and the "⋯": its words wrap there,
                    // not at its longest word.
                    .w(px(RAIL - 96.))
                    .min_w_0()
                    .child(SharedString::from(name))
                    .test_support()
                    .into_any_element(),
                false => tipped_when_cut(
                    div()
                        .id(ElementId::Name(top_id.into()))
                        .medium()
                        .text_size(px(13.))
                        .text_ellipsis()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .noted(SharedString::from(name.clone()))
                        .flex_1()
                        .min_w_0()
                        .child(SharedString::from(name.clone())),
                    SharedString::from(name),
                    window,
                    cx,
                )
                .into_any_element(),
            };
            let row = div()
                .id(ElementId::Name(format!("rail-row-{}", agent.id).into()))
                .aria_label(named)
                .aria_selected(agent.id == self.selected)
                .flex_1()
                .min_w_0()
                .when(!bot, |d| d.h(px(RAIL_ROW)))
                .when(bot, |d| d.min_h(px(RAIL_ROW)).py(space::XS))
                .flex()
                .items_center()
                .gap(space::SM)
                .pl(space::SM)
                .pr(space::XS)
                .rounded(px(8.))
                .cursor_pointer()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        // The icon sits on the first line, where the turn of a child meets it
                        // (#1641), and the gauge at its right, so that the second line says its
                        // words whole with all the row's width but the icon's column. Each line
                        // clips its own words, and the icon's pulse is not clipped.
                        .child(
                            div()
                                .when(!bot, |d| d.h(px(FIRST_LINE)).items_center())
                                .when(bot, |d| d.min_h(px(FIRST_LINE)).items_start())
                                .flex()
                                .child(
                                    mark_column(mark)
                                        .id(ElementId::Name(
                                            format!("rail-mark-{}", agent.id).into(),
                                        ))
                                        .test_support(),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap(space::XS)
                                        .child(name_element)
                                        .children(runs_chip)
                                        .child(
                                            div()
                                                .w(GAUGE)
                                                .flex_none()
                                                .whitespace_nowrap()
                                                .flex()
                                                .justify_end()
                                                .child(gauge),
                                        ),
                                ),
                        )
                        .child(second_line_column(
                            div()
                                .children(said.map(|said| {
                                    let said = SharedString::from(said);
                                    let id = ElementId::Name(
                                        format!("rail-runs-on-{}", agent.id).into(),
                                    );
                                    // A new state fades in as it changes.
                                    let shown = changed(&id, &said, window, cx);
                                    tipped_when_cut(
                                        div()
                                            .id(id)
                                            .mono(11.)
                                            .text_color(p.faint)
                                            .text_ellipsis()
                                            .overflow_hidden()
                                            .opacity(shown)
                                            .reads(said.clone())
                                            .child(said.clone()),
                                        said,
                                        window,
                                        cx,
                                    )
                                }))
                                // What the root waits for between turns, folding in and away with it.
                                .when(!kid, |d| {
                                    d.child(presence_of(
                                        ElementId::Name(
                                            format!("rail-waiting-{}-block", agent.id).into(),
                                        ),
                                        waiting_line.clone(),
                                        {
                                            let (id, p) = (agent.id.clone(), p);
                                            move |line| {
                                                div()
                                                    .id(ElementId::Name(
                                                        format!("rail-waiting-{id}").into(),
                                                    ))
                                                    .mono(11.)
                                                    .text_color(p.faint)
                                                    .text_ellipsis()
                                                    .overflow_hidden()
                                                    .reads(line.clone())
                                                    .child(line)
                                                    .test_support()
                                                    .into_any_element()
                                            }
                                        },
                                    ))
                                }),
                        )),
                )
                .map(|d| match (fold, !kid && endable) {
                    (Some((open, turn)), _) => {
                        // At the row's end, as the sidebar's rows have it: it folds what is under
                        // the review, and never opens the review's conversation.
                        let (rail, pilot) = (rail.clone(), agent.id.clone());
                        let mark = hoverable(
                            div()
                                .id(ElementId::Name(
                                    format!("rail-review-{}-mark", agent.id).into(),
                                ))
                                .size(px(28.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(6.))
                                .child(
                                    icon(Icon::Chevron)
                                        .size(px(12.))
                                        .text_color(p.faint)
                                        .with_transformation(Transformation::rotate(radians(
                                            -FRAC_PI_2 * turn,
                                        ))),
                                ),
                            move |d, t| d.bg(p.hover.opacity(t)),
                        );
                        d.child(
                            div()
                                .id(toggle_id(ElementId::Name(
                                    format!("rail-row-{}", agent.id).into(),
                                )))
                                .flex_none()
                                .cursor_pointer()
                                .aria_expanded(open)
                                .aria_label(match (open, review) {
                                    (true, true) => "Fold the review",
                                    (false, true) => "Unfold the review",
                                    (true, false) => "Fold its agents",
                                    (false, false) => "Unfold its agents",
                                })
                                .presses(move |_, _, cx| {
                                    cx.stop_propagation();
                                    rail.update(cx, |rail, cx| rail.toggle_review(&pilot, cx))
                                        .ok();
                                })
                                .child(mark)
                                .test_support(),
                        )
                    }
                    // Its menu opens with a right click or from the keyboard: no button.
                    (None, _) => d.child(div().w(px(28.)).flex_none()),
                })
                .presses(move |_, _, cx| {
                    if let Some(page) = page.upgrade() {
                        page.update(cx, |page, cx| page.select(&target, cx));
                    }
                });
            let (row, lit) = match fold.is_none() && !kid && endable {
                true => with_menu(row, &agent_menu, window, cx),
                false => (row, 0.),
            };
            let drawn = tied(
                &agent.id,
                agent.depth,
                // A child's row always has its second line.
                kid.then(|| Turn {
                    second: 1.,
                    glyph: self.marks[&agent.id].read(cx).drawn(cx),
                }),
                tie,
                p,
                selectable(row, agent.id == self.selected, move |d, hover, chosen| {
                    d.bg(mix(p.hover.opacity(hover.max(lit)), p.card2, chosen))
                }),
                cx,
            )
            .id(ElementId::Name(format!("rail-agent-{}", agent.id).into()))
            .test_support();
            // It unfolds as it comes and folds away as it ends (#1537).
            let present = !self.leaving.contains_key(&agent.id) && !arriving.contains(&agent.id);
            presence(
                ElementId::Name(format!("rail-agent-item-{}", agent.id).into()),
                present,
                drawn,
            )
            .into_any_element()
        };
        /// A fold open in the walk: the rows under its holder, gathered until it has them all.
        struct Open {
            holder: String,
            left: usize,
            children: Vec<AnyElement>,
            last: String,
        }
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut opened: Vec<Open> = Vec::new();
        // A bot's rail lists its own agents, here and on other machines (`bot_agents`): not its
        // own row, nor the sessions it leads, its tasks', nor what is under one. An agent that
        // ends keeps its row while it folds away.
        let listed: Vec<RailRow> = match bot {
            true => {
                let root = self
                    .agents
                    .iter()
                    .find(|a| a.depth == 0)
                    .map(|a| a.id.clone());
                listed
                    .into_iter()
                    .filter(|row| {
                        let (RailRow::Agent(id) | RailRow::Fold { holder: id, .. }) = row;
                        let Some(root) = &root else {
                            return false;
                        };
                        match self.agents.iter().find(|a| &a.id == id) {
                            Some(agent) => self.is_bot_agent(root, agent),
                            None => in_tree
                                .iter()
                                .any(|found| &found.key == id && &found.caller == root),
                        }
                    })
                    .collect()
            }
            false => listed,
        };
        for row in listed {
            let (id, fold) = match &row {
                RailRow::Agent(id) => (id.clone(), None),
                RailRow::Fold {
                    holder,
                    count,
                    open,
                } => (holder.clone(), Some((*count, *open))),
            };
            let drawn = match self.agents.iter().find(|a| a.id == id) {
                Some(agent) => {
                    let chevron = fold.map(|_| {
                        (
                            self.review_open(&agent.id, cx),
                            turns.get(&fold_key(&id)).copied().unwrap_or(0.0),
                        )
                    });
                    Some(agent_row(agent, &lines_of(&id), chevron, window, cx))
                }
                None => remote_child_row(&id, window, cx),
            };
            // The row is one of what the open folds hold.
            for open in &mut opened {
                open.left = open.left.saturating_sub(1);
                open.last = id.clone();
            }
            match opened.last_mut() {
                Some(open) => open.children.extend(drawn),
                None => rows.extend(drawn),
            }
            if let Some((count, open)) = fold
                && open
                && self.ended_folds.contains_key(&fold_key(&id))
            {
                opened.push(Open {
                    holder: id.clone(),
                    left: count,
                    children: Vec::new(),
                    last: id.clone(),
                });
            }
            // A fold that has all its rows closes, and those around it that do too.
            while opened.last().is_some_and(|open| open.left == 0) {
                let Some(mut open) = opened.pop() else {
                    break;
                };
                let key = fold_key(&open.holder);
                if let Some(holder) = self.agents.iter().find(|a| a.id == open.holder) {
                    // A review's findings close what is under it; the lines above go on past.
                    let findings = review_findings(&open.holder, &holder.extensions, p);
                    if !findings.is_empty() {
                        let indent = space::LG * (holder.depth as f32 + 1.0);
                        let through = lines_of(&open.last).through;
                        let levels = through.iter().copied().max().unwrap_or_default();
                        open.children.push(
                            div()
                                .relative()
                                .child(tree_through(
                                    ElementId::Name(format!("findings-{}", open.holder).into()),
                                    &through_of(
                                        &Lines {
                                            through,
                                            ..Lines::default()
                                        },
                                        levels,
                                    ),
                                    &tie_at(&Lines::default(), MARK, p),
                                    cx,
                                ))
                                .children(
                                    findings
                                        .into_iter()
                                        .map(|row| div().pl(indent).child(row).into_any_element()),
                                )
                                .into_any_element(),
                        );
                    }
                }
                let Some(fold) = self.ended_folds.get(&key) else {
                    continue;
                };
                let frame = fold_frame(
                    ElementId::Name(format!("rail-review-children-{}", open.holder).into()),
                    open_now.contains(&key),
                    fold.motion.is_running(now),
                    fold.motion.value(now),
                    &fold.height,
                    div().flex().flex_col().children(open.children),
                )
                .into_any_element();
                match opened.last_mut() {
                    Some(around) => around.children.push(frame),
                    None => rows.push(frame),
                }
            }
        }
        // The sessions it leads that have no such row (those of this machine, and every one of a
        // session of another machine) and the launches on other machines of the sessions it
        // leads sit under it as its children do, after its own.
        if !bot {
            rows.extend(
                self.led
                    .draw(&lines, shell.clone(), self.page.clone(), window, cx),
            );
        }
        for found in seen.into_iter().filter(|_| !bot) {
            let here =
                live.iter().any(|now| now.key == found.key) && !arriving.contains(&found.key);
            let led = self.led.facts(&found.key);
            let tie = (found.kind == "led").then(|| (lines_of(&found.key), 1));
            rows.push(remote_row(
                &found,
                here,
                Some(led),
                tie.as_ref().map(|(lines, depth)| (lines, *depth)),
                (shell.clone(), self.page.clone()),
                window,
                cx,
            ));
        }
        // A bot's rail: its open tasks, its agents, its documents, then what it listens to when it does (#2365),
        // each counted by its heading, all in sight at once (#2124, #2251), and what waits for the
        // user, pinned under them as in a session's (#2327); nothing else of a session's.
        if let Some(tasks) = self.bot.clone() {
            // A task shown from its card: its section scrolls it into sight once it is drawn, its
            // line a little under the top.
            let now = cx.background_executor().now();
            match tasks.update(cx, |tasks, _| tasks.scroll_target(now)) {
                Some(Some(line)) => {
                    let view = self.tasks_scroll.bounds();
                    // Clear of the fade of either edge.
                    let margin = SECTION_EDGE;
                    let offset = self.tasks_scroll.offset();
                    if line.top() < view.top() + margin || line.bottom() > view.bottom() - margin {
                        let max = self.tasks_scroll.max_offset().y;
                        let y = (offset.y + (view.top() + margin - line.top())).clamp(-max, px(0.));
                        // It moves there, on the window's own easing.
                        let mut motion = Motion::settled(f32::from(offset.y));
                        motion.animate(f32::from(y), PANEL, now, cx.reduce_motion());
                        self.scrolling = Some(motion);
                    }
                    tasks.update(cx, |tasks, _| tasks.scrolled());
                }
                Some(None) => window.request_animation_frame(),
                None => {}
            }
            if let Some(motion) = &self.scrolling {
                let offset = self.tasks_scroll.offset();
                self.tasks_scroll
                    .set_offset(gpui_kit::point(offset.x, px(motion.value(now))));
                match motion.is_running(now) {
                    true => window.request_animation_frame(),
                    false => self.scrolling = None,
                }
            }
            let count = tasks.read(cx).tasks().open.len();
            let running = self.bot_agents(cx).len();
            // Before the tree is read, nothing says that no agent runs.
            let none = rows.is_empty() && !self.agents.is_empty();
            let agents = div()
                .id(AGENTS_LIST)
                .w_full()
                .flex()
                .flex_col()
                .child(presence(
                    "rail-agents-none-shown",
                    none,
                    div()
                        .id("rail-agents-none")
                        .px(space::SM)
                        .py(space::XS)
                        .text_size(px(12.5))
                        .text_color(p.faint)
                        .child(flottille_protocol::words::NO_AGENT)
                        .test_support(),
                ))
                .children(rows)
                .test_support();
            // Until the window read which sections are folded, none is drawn: one the user folded
            // never shows unfolded first, in a drawer opened at once either.
            let known = self.page.upgrade().is_none_or(|page| {
                let page = page.read(cx);
                page.bot_section_open(crate::bot_tasks::TASKS_SECTION, cx)
                    .is_some()
            });
            let shown = fade("rail-sections-known", known, PANEL, window, cx);
            if !known {
                return div().id("rail").size_full().test_support();
            }
            use crate::bot_tasks as ids;
            let mut sections = vec![
                BotSection {
                    name: ids::TASKS_SECTION,
                    heading: ids::TASKS_HEADING,
                    title: "Tasks",
                    count,
                    area: ids::TASKS_AREA,
                    scroll: &self.tasks_scroll,
                    list: tasks.into_any_element(),
                },
                BotSection {
                    name: ids::AGENTS_SECTION,
                    heading: ids::AGENTS_HEADING,
                    title: "Agents",
                    count: running,
                    area: ids::AGENTS_AREA,
                    scroll: &self.agents_scroll,
                    list: agents.into_any_element(),
                },
                BotSection {
                    name: crate::documents::SECTION,
                    heading: crate::documents::HEADING,
                    title: "Documents",
                    count: self.documents_count(cx),
                    area: crate::documents::AREA,
                    scroll: &self.documents_scroll,
                    list: match &self.documents {
                        Some(documents) => documents.clone().into_any_element(),
                        None => div().into_any_element(),
                    },
                },
            ];
            // What it listens to is a section only while it listens to something: it unfolds with
            // the first and folds away with the last.
            let listens = self.listens.clone();
            let count = listens.as_ref().map_or(0, |list| list.read(cx).count());
            let there = fade("rail-listens-there", count > 0, PANEL, window, cx);
            if let Some(list) = listens.clone().filter(|_| there > 0.) {
                sections.push(BotSection {
                    name: crate::listens::SECTION,
                    heading: crate::listens::HEADING,
                    title: "Listens to",
                    count,
                    area: crate::listens::AREA,
                    scroll: &self.listens_scroll,
                    list: list.into_any_element(),
                });
            }
            let mut sections: Vec<_> = sections
                .into_iter()
                .map(|section| {
                    let open = self
                        .page
                        .upgrade()
                        .and_then(|page| page.read(cx).bot_section_open(section.name, cx))
                        .unwrap_or(true);
                    section.drawn(open, &self.page, &rail, window, cx)
                })
                .collect();
            if let Some(section) = sections.get_mut(3) {
                section.there = there;
            }
            let removal = listens.map(|list| ListenList::confirm(&list, cx));
            return div()
                .id("rail")
                .size_full()
                .flex()
                .flex_col()
                .opacity(shown)
                .children(removal)
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .px(space::MD)
                        .pt(space::SM)
                        .pb(space::XS)
                        .child(crate::rail_layout::Sections {
                            sections,
                            gap: space::MD,
                        }),
                )
                .child(
                    div()
                        .flex_none()
                        .px(space::MD)
                        .pb(space::MD)
                        .child(self.waiting.clone()),
                )
                .test_support();
        }
        // The list scrolls within about half the window's height: it never pushes the sections
        // under it out of sight (#1537).
        let agents = div()
            .id("rail-agents")
            .flex()
            .flex_col()
            .pb(space::MD)
            .child(
                rail_section("rail-agents-heading", "Agents", self.agents_open, {
                    rail_fold(rail.clone(), |rail: &mut Self, open| {
                        rail.agents_open = open
                    })
                })
                // Said once, under the heading: it unfolds as the session is pinned and folds
                // away, its words with it, as it is unpinned.
                .child(presence_of(
                    "rail-pinned-line",
                    self.pinned.then(|| PINNED.into()),
                    move |said| {
                        div()
                            .id("rail-pinned")
                            .flex()
                            .items_center()
                            .gap(space::SM)
                            .px(space::XS)
                            .pb(space::XS)
                            .text_size(px(12.))
                            .text_color(p.faint)
                            .reads(said.clone())
                            .child(icon(glyphs::PIN).size(px(FACT_ICON)).text_color(p.faint))
                            .child(said)
                            .test_support()
                            .into_any_element()
                    },
                ))
                .child(
                    div()
                        .id(AGENTS_LIST)
                        .flex()
                        .flex_col()
                        .max_h(window.viewport_size().height * AGENTS_SHARE)
                        .overflow_y_scroll()
                        .track_scroll(&self.agents_scroll)
                        .children(rows)
                        .test_support(),
                ),
            )
            .test_support();

        // The workspace: one labelled line each, as its place on the project page.
        let pull_of = |path: &str| {
            self.place
                .iter()
                .flat_map(|place| place.pulls.iter())
                .find(|pull| pull.repository == path)
                .cloned()
        };
        let status_of = |path: &str| {
            self.place
                .iter()
                .flat_map(|place| place.statuses.iter())
                .find(|status| status.path == path)
                .cloned()
        };
        let repositories: Vec<(String, String, RepositoryFacts, Option<RepositoryStatus>)> = self
            .place
            .iter()
            .flat_map(|place| place.repositories.iter())
            .map(|(path, facts)| {
                (
                    path.clone(),
                    crate::project::repository_label(&self.project, path),
                    facts.clone(),
                    status_of(path),
                )
            })
            .collect();
        let several = repositories.len() > 1;
        let forge_pending = self.place.as_ref().is_some_and(|place| place.forge_pending);
        // What the session is about, when the section does not say it already: a ticket or a pull
        // request, its key, its title and a button that opens it. The ticket the workspace links
        // and a pull request that has its own line say it above.
        let about_now = self
            .page
            .upgrade()
            .map(|page| page.read(cx).about_now())
            .unwrap_or_default();
        let about_last = about_now.about.clone();
        let linked_reference = self
            .place
            .as_ref()
            .and_then(|place| place.ticket.as_ref())
            .map(|ticket| ticket.reference.clone());
        let said_above = |about: &About| match about.pull {
            true => pull_number(&about.key).is_some_and(|number| {
                self.place
                    .iter()
                    .flat_map(|place| place.pulls.iter())
                    .any(|pull| {
                        is_that_pull(
                            about.repository.as_deref(),
                            number,
                            Some(&pull.repository),
                            pull.number,
                        )
                    })
            }),
            false => linked_reference
                .as_deref()
                .is_some_and(|linked| same_ticket(linked, &about.key)),
        };
        let about_shown =
            about_now.present && about_last.as_ref().is_some_and(|about| !said_above(about));
        let about_content = match about_last.clone() {
            Some(about) => {
                let said = SharedString::from(match &about.title {
                    Some(title) => format!("{} {title}", about.key),
                    None => about.key.to_string(),
                });
                let key = about.key.clone();
                let open = about.url.clone().map(|url| {
                    let page = self.page.clone();
                    Button::icon("rail-about-open", Icon::OpenInEditor, format!("Open {key}"))
                        .on_click(move |_, _, cx| {
                            page.update(cx, |page, _| page.open_link(&url)).ok();
                        })
                });
                let row = div()
                    .id("rail-about-line")
                    .px(space::XS)
                    .min_h(px(24.))
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .text_size(px(FACT_LABEL_SIZE))
                    .child(
                        div().w(px(FACT_ICON)).flex_none().child(
                            icon(match about.pull {
                                true => glyphs::PULL_REQUEST,
                                false => glyphs::TICKET,
                            })
                            .size(px(FACT_ICON))
                            .text_color(p.faint),
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .gap(space::XS)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .mono(FACT_SIZE)
                            .child(div().flex_none().child(key))
                            .children(about.title.clone().map(|title| {
                                div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(SharedString::from(title))
                            })),
                    )
                    .children(open);
                div()
                    .id(match about.pull {
                        true => "rail-about-pull",
                        false => "rail-about-ticket",
                    })
                    .reads(said)
                    .child(tipped(
                        row,
                        format!("What it is about, from {}.", about.from),
                        24.,
                        window,
                        cx,
                    ))
                    .test_support()
                    .into_any_element()
            }
            None => div().into_any_element(),
        };
        let about_line = presence("rail-about-block", about_shown, about_content);
        // What a free session last held, under the line of what it was about.
        let held_content = match &about_now.held {
            Some(held) => {
                let said = SharedString::from(held.clone());
                let row = div()
                    .id("rail-about-last-row")
                    .px(space::XS)
                    .min_h(px(24.))
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .text_size(px(FACT_LABEL_SIZE))
                    .child(div().w(px(FACT_ICON)).flex_none())
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .mono(FACT_SIZE)
                            .text_color(p.faint)
                            .child(said.clone()),
                    );
                div()
                    .id("rail-about-last")
                    .reads(said)
                    .child(tipped(
                        row,
                        "What it is about, from what it last held.",
                        24.,
                        window,
                        cx,
                    ))
                    .test_support()
                    .into_any_element()
            }
            None => div().into_any_element(),
        };
        let held_line = presence(
            "rail-about-last-block",
            about_now.held_present,
            held_content,
        );
        // What it waits on, said under the line of what it waits on: the ticket's, or the pull
        // request's. It comes back by itself when they answer; anywhere else it says what for.
        let (waiting, waited) = self
            .page
            .upgrade()
            .map(|page| page.read(cx).wait_now())
            .unwrap_or_default();
        let wait_on = waiting
            .as_ref()
            .or(waited.as_ref())
            .and_then(|blocked| blocked.on.clone());
        // Under the line of the ticket or the pull request it waits on, when the section says it
        // just above: the workspace's ticket, or the session's subject.
        let under_subject = match &wait_on {
            Some(crate::model::WaitOn::Ticket(key)) => {
                linked_reference
                    .as_deref()
                    .is_some_and(|linked| same_ticket(linked, key))
                    || (about_shown
                        && about_last
                            .as_ref()
                            .is_some_and(|about| !about.pull && same_ticket(&about.key, key)))
            }
            Some(crate::model::WaitOn::PullRequest { repository, number }) => {
                about_shown
                    && about_last.as_ref().is_some_and(|about| {
                        about.pull
                            && pull_number(&about.key).is_some_and(|said| {
                                is_that_pull(
                                    repository.as_deref(),
                                    *number,
                                    about.repository.as_deref(),
                                    said,
                                )
                            })
                    })
            }
            None => false,
        };
        // One instance of the line each place it can be in: it folds away where it was and
        // unfolds where it comes, never jumping from one to the other.
        let make_wait = {
            let present = waiting.is_some();
            let shown = waiting.clone().or(waited.clone());
            move |window: &mut Window,
                  cx: &mut App,
                  block: ElementId,
                  here: bool,
                  what: bool|
                  -> AnyElement {
                let content = match &shown {
                    Some(blocked) => {
                        let said = SharedString::from(blocked_line(blocked, what));
                        let row =
                            div()
                                .id("rail-wait-line")
                                .px(space::XS)
                                .min_h(px(24.))
                                .flex()
                                .items_center()
                                .gap(space::SM)
                                .text_size(px(FACT_LABEL_SIZE))
                                .text_color(p.away)
                                .child(div().w(px(FACT_ICON)).flex_none().child(
                                    icon(glyphs::PERSON).size(px(FACT_ICON)).text_color(p.away),
                                ))
                                .child(
                                    div()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .child(said.clone()),
                                );
                        div()
                            .id("rail-wait")
                            .reads(said)
                            .child(tipped(row, blocked_tip(blocked), 24., window, cx))
                            .test_support()
                            .into_any_element()
                    }
                    None => div().into_any_element(),
                };
                presence(block, present && here, content).into_any_element()
            }
        };
        // Under the line of the pull request it waits on when the section draws that line (the
        // first of its repository, the one `pull_of` gives): the repository's path. Else at the
        // top.
        let wait_under_pull: Option<String> = match &wait_on {
            Some(crate::model::WaitOn::PullRequest { repository, number }) => repositories
                .iter()
                .map(|(path, ..)| path)
                .find(|path| {
                    pull_of(path).is_some_and(|pull| {
                        is_that_pull(
                            repository.as_deref(),
                            *number,
                            Some(&pull.repository),
                            pull.number,
                        )
                    })
                })
                .cloned(),
            _ => None,
        };
        let mut lines: Vec<AnyElement> = Vec::new();
        // The icon before each repository says where the session works, as the sidebar's does.
        let (place_icon, place_said) = match &self.workspace {
            None => (
                Icon::Folder,
                SharedString::from("Works in the project folder itself"),
            ),
            Some(_) => (
                Icon::Branch,
                SharedString::from(match self.place.as_ref().and_then(|p| p.folder.as_ref()) {
                    Some(folder) => format!("Works in a workspace of its own: {folder}"),
                    None => "Works in a workspace of its own".to_owned(),
                }),
            ),
        };
        for (path, name, facts, status) in repositories {
            let changes = match facts {
                RepositoryFacts::Changes(Some(c)) if c.added == 0 && c.removed == 0 => {
                    div().text_color(p.faint).child("clean").into_any_element()
                }
                RepositoryFacts::Changes(Some(c)) => div()
                    .flex()
                    .gap(space::XS)
                    .child(div().text_color(p.ok).child(SharedString::from(format!(
                        "{}+{}",
                        if c.capped { "≥" } else { "" },
                        c.added
                    ))))
                    .child(
                        div()
                            .text_color(p.fail)
                            .child(SharedString::from(format!("−{}", c.removed))),
                    )
                    .into_any_element(),
                RepositoryFacts::Changes(None) => div()
                    .text_color(p.faint)
                    .child("unreadable")
                    .into_any_element(),
                // A long branch is cut with an ellipsis, its whole name in a tooltip: the
                // repository's name beside it keeps its room.
                RepositoryFacts::Branch(branch) => {
                    let branch =
                        SharedString::from(branch.unwrap_or_else(|| "no branch".to_owned()));
                    tipped_when_cut(
                        div()
                            .id(ElementId::Name(
                                format!("rail-repository-{path}-branch").into(),
                            ))
                            .min_w_0()
                            .text_color(p.faint)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(branch.clone()),
                        branch,
                        window,
                        cx,
                    )
                    .into_any_element()
                }
            };
            lines.push(
                div()
                    .id(ElementId::Name(
                        format!("rail-line-repository-{path}").into(),
                    ))
                    .flex()
                    .flex_col()
                    .px(space::XS)
                    .py(space::XS)
                    .role(Role::Group)
                    .aria_label(SharedString::from(format!("Repository {name}")))
                    .child(
                        div()
                            .id(ElementId::Name(format!("rail-repository-{path}").into()))
                            .flex()
                            .items_center()
                            .gap(space::SM)
                            .text_size(px(REPOSITORY_SIZE))
                            .medium()
                            .child(tipped(
                                div()
                                    .id(ElementId::Name(
                                        format!("rail-repository-{path}-icon").into(),
                                    ))
                                    .reads(place_said.clone())
                                    .w(px(FACT_ICON))
                                    .flex_none()
                                    .child(
                                        icon(place_icon).size(px(FACT_ICON)).text_color(p.faint),
                                    ),
                                place_said.clone(),
                                FACT_ICON,
                                window,
                                cx,
                            ))
                            .child(
                                div()
                                    .id(ElementId::Name(
                                        format!("rail-repository-{path}-label").into(),
                                    ))
                                    .flex_none()
                                    .whitespace_nowrap()
                                    .noted(SharedString::from(name.clone()))
                                    .child(SharedString::from(name.clone()))
                                    .test_support(),
                            )
                            // The facts keep the rest of the line, at its right edge.
                            .child(div().flex_1())
                            .child(
                                div()
                                    .id(ElementId::Name(
                                        format!("rail-repository-{path}-value").into(),
                                    ))
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .mono(11.5)
                                    .child(changes)
                                    .test_support(),
                            )
                            .test_support(),
                    )
                    // Its branch, commits ahead, files not committed and setup played; it
                    // unfolds once the daemon said, and fades back in when it says another
                    // (a branch renamed).
                    .child(
                        presence(
                            ElementId::Name(format!("rail-status-{path}-block").into()),
                            status.is_some(),
                            {
                                let said = SharedString::from(
                                    status.as_ref().map(|s| s.line()).unwrap_or_default(),
                                );
                                let line = tipped_when_cut(
                                    div()
                                        .id(ElementId::Name(format!("rail-status-{path}").into()))
                                        .pl(space::XL)
                                        .mono(STATUS_SIZE)
                                        .text_color(p.faint)
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .reads(SharedString::from(status.as_ref().map_or(
                                            String::new(),
                                            |s| match &s.note {
                                                Some(note) => format!("{} · {note}", s.line()),
                                                None => s.line(),
                                            },
                                        )))
                                        .child(said.clone()),
                                    said.clone(),
                                    window,
                                    cx,
                                );
                                changing(
                                    ElementId::Name(format!("rail-status-{path}-change").into()),
                                    said,
                                    move |_| line,
                                )
                            },
                        )
                        .space(space::XS),
                    )
                    .test_support()
                    .into_any_element(),
            );
            let pull_line = pull_of(&path).map(|pull| {
                let page = self.page.clone();
                let url = pull.url.clone();
                let row = pull_row(
                    ElementId::Name(format!("rail-pull-{path}").into()),
                    &pull,
                    cx,
                )
                .presses(move |_, _, cx| {
                    page.update(cx, |page, _| page.open_link(&url)).ok();
                });
                let key = match several {
                    true => format!(
                        "Pull request · {}",
                        crate::project::repository_label(&self.project, &path)
                    ),
                    false => "Pull request".to_owned(),
                };
                fact_line(
                    format!("rail-line-pull-{path}"),
                    Some(glyphs::PULL_REQUEST),
                    key,
                    pull.label(),
                    pull_hover(row, cx),
                    p,
                )
                .into_any_element()
            });
            // A workspace's pull request waits for its forge: a skeleton stands for the row, and
            // folds away when the repository turns out to have none.
            match self.workspace.is_some() {
                true => lines.push(
                    awaiting(
                        ElementId::Name(format!("rail-pull-wait-{path}").into()),
                        forge_pending,
                        skeleton_line(format!("rail-pull-skeleton-{path}"), 44.),
                        pull_line.unwrap_or_else(|| div().into_any_element()),
                    )
                    .into_any_element(),
                ),
                false => lines.extend(pull_line),
            }
            // Built for each repository on every frame: the line unfolds where the wait comes
            // and folds away where it was, a block present at its first frame would pop in.
            lines.push(make_wait(
                window,
                cx,
                ElementId::Name(format!("rail-wait-pull-block-{path}").into()),
                wait_under_pull.as_deref() == Some(path.as_str()),
                false,
            ));
        }
        // On top, under the ticket's line, when it waits on a ticket or on a pull request the
        // section does not show.
        let wait_top = make_wait(
            window,
            cx,
            ElementId::Name("rail-wait-block".into()),
            wait_under_pull.is_none(),
            !under_subject,
        );
        let forge_problem = self.place.as_ref().and_then(|p| p.forge_problem.clone());
        // The forge is the project's setting, not a line of the workspace: the section only says
        // which repositories have none, once, since their pull requests cannot show.
        let no_forge: Vec<String> = self
            .place
            .iter()
            .flat_map(|place| place.forges.iter())
            .filter(|(_, line)| line.starts_with(flottille_core::declared::NO_FORGE))
            .map(|(path, _)| crate::project::repository_label(&self.project, path))
            .collect();
        let no_forge = (!no_forge.is_empty()).then(|| {
            SharedString::from(format!(
                "No forge set for {}: choose it in the project's Settings",
                no_forge.join(", ")
            ))
        });
        if self.workspace.is_some() && self.ticket_field.is_none() {
            let field = cx.new(|cx| {
                let mut field = InputState::new(window, cx).placeholder("#123 or ABC-123");
                follow_theme(&mut field, cx);
                field
            });
            self._ticket_subscription =
                Some(
                    cx.subscribe_in(&field, window, |this, field, event, _, cx| {
                        if let InputEvent::PressEnter { .. } = event {
                            let typed = field.read(cx).value().trim().to_owned();
                            if !typed.is_empty() {
                                this.link_ticket(Some(typed), cx);
                            }
                        }
                    }),
                );
            self.ticket_field = Some(field);
        }
        let linked = self.place.as_ref().and_then(|p| p.ticket.clone());
        if linked.is_some() {
            self.last_ticket = linked.clone();
        }
        let ticket = linked.or_else(|| self.last_ticket.clone());
        // The ticket is why the workspace exists: its line opens the section's lines, before any
        // pull request.
        let ticket_content = ticket.map(|ticket| {
            let page = self.page.clone();
            let said = match (&ticket.title, &ticket.problem) {
                (_, Some(problem)) => problem.clone(),
                (title, None) => title.clone().unwrap_or_default(),
            };
            let url = ticket.url.clone();
            let row = div()
                .id("rail-ticket")
                .min_w_0()
                .flex()
                .items_center()
                .gap(space::XS)
                .overflow_hidden()
                .whitespace_nowrap()
                .mono(FACT_SIZE)
                .when(url.is_some(), |d| d.cursor_pointer())
                .aria_label(SharedString::from(
                    format!(
                        "{} {} {said}",
                        ticket.reference,
                        ticket.state.clone().unwrap_or_default()
                    )
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
                ))
                .child(
                    div()
                        .flex_none()
                        .child(SharedString::from(ticket.reference.clone())),
                )
                .child(tipped_when_cut(
                    div()
                        .id("rail-ticket-title")
                        .min_w_0()
                        .text_ellipsis()
                        .overflow_hidden()
                        .child(SharedString::from(said.clone())),
                    SharedString::from(said),
                    window,
                    cx,
                ))
                .presses(move |_, _, cx| {
                    if let Some(url) = &url {
                        page.update(cx, |page, _| page.open_link(url)).ok();
                    }
                });
            let row = hoverable(row, move |d, t| d.text_color(mix(p.mute, p.text, t)));
            fact_line(
                "rail-line-ticket".to_owned(),
                Some(glyphs::TICKET),
                "Ticket",
                ticket.reference.clone(),
                row,
                p,
            )
            .into_any_element()
        });
        // A linked ticket waits for its tracker: a skeleton holds its line's place until it is read.
        let ticket_pending = self
            .place
            .as_ref()
            .is_some_and(|place| place.ticket_pending);
        // Unlinked, the line folds away with what it last said.
        let ticket_present =
            ticket_pending || self.place.as_ref().is_some_and(|p| p.ticket.is_some());
        let ticket_line = presence(
            "rail-ticket-block",
            ticket_present,
            awaiting(
                "rail-ticket-wait",
                ticket_pending,
                skeleton_line("rail-ticket-skeleton".to_owned(), 150.),
                ticket_content.unwrap_or_else(|| div().into_any_element()),
            ),
        );
        // The spec the session writes or develops: its line opens the spec's page.
        let of_spec = self
            .agents
            .iter()
            .find(|agent| agent.parent.is_none())
            .and_then(|root| crate::extensions::specs::OfSession::of(&root.extensions));
        if of_spec.is_some() {
            self.last_spec = of_spec.clone();
        }
        let shell = self.page.upgrade().map(|page| page.read(cx).shell.clone());
        let spec_content = self.last_spec.clone().zip(shell).map(|(of, shell)| {
            let said = of.said();
            let row = crate::extensions::specs::session_value(shell, &self.project, &of, cx);
            fact_line(
                "rail-line-spec".to_owned(),
                Some(Icon::File),
                "Spec",
                said,
                row,
                p,
            )
            .into_any_element()
        });
        let spec_line = presence(
            "rail-spec-block",
            of_spec.is_some(),
            spec_content.unwrap_or_else(|| div().into_any_element()),
        );
        // What the session noted for the memory: a link to the project's Memory tab, on what it
        // noted (`docs/memory.md`, "In the window").
        let noted = self.page.upgrade().map(|page| {
            let page = page.read(cx);
            (
                page.memory_noted(),
                page.id().to_owned(),
                page.title().to_owned(),
                page.shell(),
            )
        });
        let memory_line = {
            let count = noted.as_ref().map_or(0, |(count, ..)| *count);
            let said = format!("{count} noted");
            // The count fades to its new words as the session notes more.
            let value = noted.map(|(_, session, title, shell)| {
                let project = self.project.clone();
                changing(
                    "rail-memory-change",
                    SharedString::from(said.clone()),
                    move |said| {
                        hoverable(
                            div()
                                .id("rail-memory")
                                .aria_label(said.clone())
                                .cursor_pointer()
                                .child(said)
                                .presses(move |_, window, cx| {
                                    shell
                                        .update(cx, |shell, cx| {
                                            shell.open_memory_of_session(
                                                &project, &session, &title, window, cx,
                                            )
                                        })
                                        .ok();
                                }),
                            move |d, t| d.text_color(mix(p.mute, p.text, t)),
                        )
                        .into_any_element()
                    },
                )
            });
            presence(
                "rail-memory-block",
                count > 0,
                fact_line(
                    "rail-line-memory".to_owned(),
                    Some(Icon::Text),
                    "Memory",
                    said.clone(),
                    div().children(value),
                    p,
                ),
            )
        };
        let ticket_field = self
            .ticket_field
            .clone()
            .filter(|_| self.workspace.is_some());
        let ticket_error = self.ticket_error.clone();
        let mut facts: Vec<(&str, String)> = Vec::new();
        if let (Some(_), Some(place)) = (&self.workspace, &self.place)
            && !place.bases.is_empty()
        {
            facts.push(("From", place.bases.join(", ")));
        }
        // What the window knows of the section before the daemon answers: its repositories and
        // the base they started from, and whether the session is about a ticket.
        let (skeleton_repositories, skeleton_ticket, skeleton_from) = match self.page.upgrade() {
            Some(page) => {
                let page = page.read(cx);
                let ticket = page.subject().and_then(ticket_key).is_some();
                let (repositories, from) = page.shell().upgrade().map_or((0, false), |shell| {
                    let snapshot = shell.read(cx).snapshot();
                    match &self.workspace {
                        Some(name) => snapshot
                            .workspace(&self.project, name)
                            .map_or((0, false), |w| (w.repositories.len(), !w.bases.is_empty())),
                        None => snapshot
                            .projects
                            .iter()
                            .find(|p| p.name == self.project)
                            .map_or((0, false), |p| (p.repositories.len(), false)),
                    }
                });
                (repositories, ticket, from)
            }
            None => (0, false, false),
        };
        let workspace = div()
            .id("rail-workspace")
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(p.line)
            .pt(space::SM)
            .pb(space::MD)
            .child(
                rail_section(
                    "rail-workspace-heading",
                    "Workspace",
                    self.workspace_open,
                    {
                        rail_fold(rail.clone(), |rail: &mut Self, open| {
                            rail.workspace_open = open
                        })
                    },
                )
                .trailing(self.menu.clone())
                // Before the daemon's first answer the section is a skeleton; its lines replace it.
                .child(awaiting(
                    "rail-workspace-wait",
                    !self.place_known,
                    workspace_skeleton(skeleton_repositories, skeleton_ticket, skeleton_from),
                    div()
                        .id("rail-workspace-read")
                        .test_support()
                        .flex()
                        .flex_col()
                        .child(presence(
                            "rail-removing-block",
                            self.removing,
                            div()
                                .id("rail-removing")
                                .px(space::XS)
                                .py(space::XS)
                                .text_size(px(11.5))
                                .text_color(p.faint)
                                .child("Removing the workspace…")
                                .reads("Removing the workspace…")
                                .test_support(),
                        ))
                        .child(ticket_line)
                        .child(about_line)
                        .child(held_line)
                        .child(wait_top)
                        .child(spec_line)
                        .child(memory_line)
                        .children(lines)
                        .child(presence(
                            "rail-no-forge-block",
                            no_forge.is_some(),
                            div()
                                .id("rail-no-forge")
                                .px(space::XS)
                                .py(space::XS)
                                .text_size(px(11.5))
                                .text_color(p.faint)
                                .children(no_forge.clone())
                                .reads(no_forge.unwrap_or_default())
                                .test_support(),
                        ))
                        .children(forge_problem.map(|problem| {
                            div()
                                .id("rail-forge-problem")
                                .px(space::XS)
                                .py(space::XS)
                                .text_size(px(11.5))
                                .text_color(p.faint)
                                .child(SharedString::from(problem))
                                .test_support()
                        }))
                        .child(presence(
                            "rail-ticket-field-block",
                            self.linking && ticket_field.is_some(),
                            div()
                                .id("rail-ticket-field")
                                .h(px(30.))
                                .mx(space::XS)
                                .my(space::XS)
                                .px(space::SM)
                                .rounded(px(7.))
                                .bg(p.field)
                                .border_1()
                                .border_color(p.line2)
                                .flex()
                                .items_center()
                                .mono(11.5)
                                .children(ticket_field.map(|field| {
                                    text_input(
                                        div().id("rail-ticket-input").flex_1(),
                                        &field,
                                        "Ticket",
                                        window,
                                        cx,
                                    )
                                    .child(Input::new(&field))
                                }))
                                .test_support(),
                        ))
                        .child(presence_of(
                            "rail-ticket-error-block",
                            ticket_error,
                            move |error| {
                                div()
                                    .id("rail-ticket-error")
                                    .px(space::XS)
                                    .py(space::XS)
                                    .text_size(px(11.5))
                                    .text_color(p.fail)
                                    .child(error)
                                    .test_support()
                                    .into_any_element()
                            },
                        ))
                        .child(
                            div()
                                .id("rail-facts")
                                .pt(space::SM)
                                .flex()
                                .flex_col()
                                .children(facts.into_iter().map(|(key, value)| {
                                    let said = SharedString::from(value.clone());
                                    let value = tipped_when_cut(
                                        div()
                                            .id(ElementId::Name(
                                                format!("rail-fact-{key}-value").into(),
                                            ))
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .mono(FACT_SIZE)
                                            .child(SharedString::from(value)),
                                        said.clone(),
                                        window,
                                        cx,
                                    );
                                    fact_line(format!("rail-fact-{key}"), None, key, said, value, p)
                                }))
                                .test_support(),
                        ),
                )),
            )
            .test_support();
        // Removed, the whole section folds away; the page and the rest of the rail stay.
        let workspace = presence("rail-workspace-block", !self.removed, workspace);
        let confirm = self.workspace.clone().map(|name| {
            let (this, again) = (cx.entity().downgrade(), cx.entity().downgrade());
            crate::dialogs::confirm(
                "rail-workspace-removal",
                format!("Remove the workspace {name}?"),
                self.confirming,
                cx,
            )
            .sentence(crate::project::removal_sentence(self.left()))
            .action("Remove workspace")
            .refused({
                let living = self
                    .page
                    .read_with(cx, |page, cx| page.living_here(cx))
                    .unwrap_or_default();
                let statuses = self.place.as_ref().map(|place| &place.statuses[..]);
                removal_refused(&self.project, statuses.unwrap_or_default(), &living)
            })
            .when(
                !self.teardown().is_empty() && self.left().is_none(),
                |confirm| {
                    let rail = cx.entity().downgrade();
                    confirm.child(crate::teardown::boxes(
                        "rail",
                        self.teardown(),
                        &self.teardown_checked,
                        0,
                        move |index, _, cx| {
                            rail.update(cx, |rail, cx| rail.toggle_teardown(index, cx))
                                .ok();
                        },
                        cx,
                    ))
                },
            )
            .on_confirm(move |_, cx| {
                this.update(cx, |rail, cx| rail.remove_workspace(cx)).ok();
            })
            .on_cancel(move |_, cx| {
                again
                    .update(cx, |rail, cx| {
                        rail.confirming = false;
                        cx.notify();
                    })
                    .ok();
            })
        });
        div()
            .id("rail")
            .size_full()
            .flex()
            .flex_col()
            .children(confirm)
            .child(
                div()
                    .id("rail-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .px(space::MD)
                    .pt(space::SM)
                    .pb(space::LG)
                    .flex()
                    .flex_col()
                    .child(agents)
                    .child(self.documents_section(&rail, window, cx))
                    .child(self.browsers.clone())
                    .child(workspace)
                    .child(self.subscriptions.clone())
                    .child(self.leaves.clone())
                    .child(self.exceptions.clone())
                    .child(self.commands.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .px(space::MD)
                    .pb(space::MD)
                    .child(self.waiting.clone()),
            )
            .test_support()
    }
}

/// The size of every value in the Workspace section's facts (From, Ticket, Pull request).
const FACT_SIZE: f32 = 12.;

/// The width of the icon column of the Workspace section's lines.
const FACT_ICON: f32 = 14.;

/// A fact line that waits for its read: blocks where its icon, its label and its value will be.
fn skeleton_line(id: String, value: f32) -> impl IntoElement {
    let part = |what: &str| ElementId::Name(format!("{id}-{what}").into());
    div()
        .id(ElementId::Name(id.clone().into()))
        .reads("Reading…")
        .px(space::XS)
        .min_h(px(24.))
        .flex()
        .items_center()
        .gap(space::SM)
        .child(
            Skeleton::new(part("icon"))
                .w(px(FACT_ICON))
                .h(px(FACT_ICON)),
        )
        .child(
            Skeleton::new(part("label"))
                .w(px(72.))
                .h(px(FACT_LABEL_SIZE)),
        )
        .child(div().flex_1())
        .child(Skeleton::new(part("value")).w(px(value)).h(px(FACT_SIZE)))
        .test_support()
}

/// The size of a fact's label.
const FACT_LABEL_SIZE: f32 = 12.5;

/// The size of a repository's name in the Workspace section, and of its status under it.
const REPOSITORY_SIZE: f32 = 13.;
const STATUS_SIZE: f32 = 11.5;

/// The Workspace section before the daemon first answered, shaped as what replaces it: the
/// ticket's line when the session is about one, then each repository's, its name over its status,
/// one when the window does not know them yet, then the base they started from when they have
/// one. Each bar is of its text's size, in a line of its height.
fn workspace_skeleton(repositories: usize, ticket: bool, from: bool) -> impl IntoElement {
    let bar = |id: String, width: f32, size: f32| {
        Skeleton::new(ElementId::Name(id.into()))
            .w(px(width))
            .h(px(size))
    };
    div()
        .id("rail-workspace-skeleton")
        .flex()
        .flex_col()
        .children(ticket.then(|| skeleton_line("rail-skeleton-ticket".to_owned(), 150.)))
        .children((0..repositories.max(1)).map(|n| {
            let id = |part: &str| format!("rail-skeleton-repository-{n}-{part}");
            div()
                .id(ElementId::Name(id("line").into()))
                .flex()
                .flex_col()
                .px(space::XS)
                .py(space::XS)
                .child(
                    div()
                        .h(px(BODY * 1.5))
                        .flex()
                        .items_center()
                        .gap(space::SM)
                        .child(bar(id("icon"), FACT_ICON, FACT_ICON))
                        .child(bar(id("name"), 96., REPOSITORY_SIZE)),
                )
                .child(
                    div()
                        .mt(space::XS)
                        .pl(space::XL)
                        .h(px((STATUS_SIZE * 1.4).round()))
                        .flex()
                        .items_center()
                        .child(bar(id("status"), 140., STATUS_SIZE)),
                )
                .test_support()
        }))
        // The facts sit under the lines after a space of their own, whether there is one or not.
        .child(
            div()
                .pt(space::SM)
                .children(from.then(|| skeleton_line("rail-skeleton-from".to_owned(), 60.))),
        )
        .test_support()
}

/// One fact of the Workspace section: the icon column, the label, then the value at the right
/// edge. Every line of the section sits in the same columns: a fact with no icon keeps the
/// column empty, so that its label starts where the others do. `said` is the value in words.
/// What a step of `memory` says under its line (`docs/memory.md`, "In the window"): what became of
/// a note once the memory writer filed it, `filed as M-230` or `updated M-230` (a link to the
/// entry) or `dropped: <why>`, unfolding when it is known; or, for a recall, "What it read",
/// which unfolds to what the agent was given. Nothing for any other call.
#[allow(clippy::too_many_arguments)]
fn memory_step(
    page: &WeakEntity<SessionPage>,
    call: &Call,
    id: &dyn Fn(&str) -> ElementId,
    open: bool,
    toggle: impl Fn(&mut Window, &mut App) + 'static,
    p: Palette,
    cx: &mut App,
) -> AnyElement {
    match &call.memory {
        Some(MemoryCall::Note { note }) => {
            let page = page.upgrade();
            let outcome = note
                .as_ref()
                .and_then(|note| page.as_ref()?.read(cx).memory_outcome(note).cloned());
            let project = page
                .as_ref()
                .map(|page| page.read(cx).project().to_owned())
                .unwrap_or_default();
            let shell = page.as_ref().map(|page| page.read(cx).shell());
            let said = outcome
                .as_ref()
                .map(|outcome| SharedString::from(outcome.said()));
            let entry = outcome
                .as_ref()
                .and_then(|outcome| outcome.entry().map(str::to_owned));
            let (line_id, change_id) = (id("memory"), id("memory-change"));
            // It unfolds once known, and fades to its new words as the note moves on (waiting,
            // then filed or updated).
            presence_of(id("memory-line"), said, move |said| {
                changing(change_id, said, move |said| {
                    memory_outcome_line(line_id, said, entry, project, shell, p)
                })
                .into_any_element()
            })
            .into_any_element()
        }
        Some(MemoryCall::Read { read: Some(read) }) => {
            // The kit's fold, as an entry's revisions are: "What it read", the text under it.
            let said = SharedString::from(read.clone());
            Disclosure::new(id("read-toggle"), "What it read", open)
                .body(
                    div()
                        .id(id("read"))
                        .reads(said.clone())
                        .px(space::MD)
                        .py(space::SM)
                        .rounded(px(8.))
                        .bg(p.field)
                        .border_1()
                        .border_color(p.line)
                        .mono(11.5)
                        .text_color(p.mute)
                        .whitespace_normal()
                        .child(said)
                        .test_support(),
                )
                .on_toggle(move |_, window, cx| toggle(window, cx))
                .into_any_element()
        }
        _ => div().into_any_element(),
    }
}

/// What became of a note, on its step: a link to its entry once it was filed in one.
fn memory_outcome_line(
    id: ElementId,
    said: SharedString,
    entry: Option<String>,
    project: String,
    shell: Option<WeakEntity<Shell>>,
    p: Palette,
) -> AnyElement {
    let line = div()
        .id(id)
        .reads(said.clone())
        .mono(11.5)
        .text_color(p.faint)
        .child(said);
    match (entry, shell) {
        (Some(entry), Some(shell)) => hoverable(
            line.cursor_pointer().presses(move |_, window, cx| {
                shell
                    .update(cx, |shell, cx| {
                        shell.open_memory_entry(&project, &entry, window, cx)
                    })
                    .ok();
            }),
            move |d, t| d.text_color(mix(p.faint, p.text, t)),
        )
        .into_any_element(),
        _ => line.test_support().into_any_element(),
    }
}

fn fact_line(
    id: String,
    glyph: Option<Icon>,
    label: impl Into<SharedString>,
    said: impl Into<SharedString>,
    value: impl IntoElement,
    p: Palette,
) -> impl IntoElement {
    let label = label.into();
    let slot = div()
        .id(ElementId::Name(format!("{id}-icon").into()))
        .w(px(FACT_ICON))
        .flex_none()
        .children(glyph.map(|glyph| icon(glyph).size(px(FACT_ICON)).text_color(p.faint)))
        .test_support();
    div()
        .id(ElementId::Name(id.clone().into()))
        .role(Role::Group)
        .aria_label(SharedString::from(format!("{label} {}", said.into())))
        .px(space::XS)
        .min_h(px(24.))
        .flex()
        .items_center()
        .gap(space::SM)
        .text_size(px(FACT_LABEL_SIZE))
        .child(slot)
        .child(
            div()
                .id(ElementId::Name(format!("{id}-label").into()))
                .flex_none()
                .text_color(p.faint)
                .child(label)
                .test_support(),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .justify_end()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(value),
        )
        .test_support()
}

/// The menu of the root's row in the rail, opened with a right click or from the keyboard: each
/// action has its own icon, and Detach is there while an agent that started the session
/// (`detach`) still has it, as in the sidebar.
fn agent_menu(
    page: &WeakEntity<SessionPage>,
    detach: Option<&str>,
    pinned: bool,
    cx: &mut Context<Menu>,
) -> Menu {
    let (reloader, compactor, pinner, detacher, ender) = (
        page.clone(),
        page.clone(),
        page.clone(),
        page.clone(),
        page.clone(),
    );
    let mut menu = Menu::new("rail-agent-menu", "Session actions", cx)
        .context()
        .entry(
            "rail-agent-reload-tools",
            RELOAD_TOOLS,
            Some(Icon::Restart),
            move |_, cx| {
                reloader.update(cx, |page, cx| page.reload_tools(cx)).ok();
            },
        )
        .entry(
            "rail-agent-compact",
            COMPACT,
            Some(Icon::Fold),
            move |_, cx| {
                compactor.update(cx, |page, cx| page.compact(cx)).ok();
            },
        )
        .switch(
            "rail-agent-pin",
            PIN_ENTRY,
            Some(glyphs::PIN),
            pinned,
            move |_, cx| {
                pinner.update(cx, |page, cx| page.pin(cx)).ok();
            },
        );
    if let Some(by) = detach {
        menu = menu
            .entry(
                "rail-agent-detach",
                DETACH,
                Some(Icon::Detach),
                move |_, cx| {
                    detacher.update(cx, |page, cx| page.detach(cx)).ok();
                },
            )
            .detail(by.to_owned());
    }
    menu.entry(
        "rail-agent-end",
        "End session…",
        Some(glyphs::STOP),
        move |_, cx| {
            ender.update(cx, |page, cx| page.ask_end(cx)).ok();
        },
    )
}

/// What an entry of a menu, or a click, does.
type Act = Rc<dyn Fn(&mut App)>;

/// The "⋯" of one of a bot's agents in its rail: its conversation opens, or it stops.
fn bot_agent_menu(agent: &str, open: Act, stop: Act, cx: &mut Context<Menu>) -> Menu {
    // Its list opens on a right click, and from the row's "⋯" button: no trigger of its own.
    Menu::new(
        ElementId::Name(format!("rail-agent-menu-{agent}").into()),
        "Agent actions",
        cx,
    )
    .context()
    .entry(
        ElementId::Name(format!("rail-agent-menu-{agent}-open").into()),
        "Open its conversation",
        None,
        move |_, cx| open(cx),
    )
    .entry(
        ElementId::Name(format!("rail-agent-menu-{agent}-stop").into()),
        "Stop",
        None,
        move |_, cx| stop(cx),
    )
}

/// A bot's agent in its rail, of this machine or another: what [`bot_agent_row`] draws.
struct BotAgentRow {
    /// Its row's key: its id, or the key of a launch of another machine.
    id: String,
    name: SharedString,
    /// What it runs on and does (`laptop · running` for one of another machine).
    said: SharedString,
    mark: AnyElement,
    selected: bool,
    /// Drawn: false while it unfolds in or folds away.
    present: bool,
    menu: Option<Entity<Menu>>,
    /// What a click on it does: its conversation opens.
    open: Act,
}

/// A bot's agent, as the prototype draws it, whatever machine it runs on: its mark, its whole
/// name over the row's width, what it runs on and does under it, and its "⋯" at the right end on
/// hover and while its menu is open, its list on a right click too.
fn bot_agent_row(row: BotAgentRow, window: &mut Window, cx: &mut App) -> AnyElement {
    let p = palette(cx);
    let BotAgentRow {
        id,
        name,
        said,
        mark,
        selected,
        present,
        menu,
        open,
    } = row;
    let line = div()
        .id(ElementId::Name(format!("rail-row-{id}").into()))
        .aria_label(name.clone())
        .aria_selected(selected)
        .flex()
        .items_start()
        .gap(space::SM)
        .px(space::SM)
        .py(space::XS)
        .rounded(px(8.))
        .cursor_pointer()
        .child(
            div()
                .id(ElementId::Name(format!("rail-mark-{id}").into()))
                .mt(px(2.))
                .flex_none()
                .child(mark)
                .test_support(),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .id(ElementId::Name(format!("rail-name-{id}").into()))
                        .medium()
                        .text_size(px(13.))
                        .noted(name.clone())
                        .child(name)
                        .test_support(),
                )
                .child(
                    div()
                        .id(ElementId::Name(format!("rail-said-{id}").into()))
                        .mono(11.5)
                        .text_color(p.faint)
                        .reads(said.clone())
                        .child(changing(
                            ElementId::Name(format!("rail-said-{id}-fade").into()),
                            said,
                            |said| div().child(said).into_any_element(),
                        ))
                        .test_support(),
                ),
        )
        .presses(move |_, _, cx| open(cx));
    let (line, lit) = match &menu {
        Some(menu) => with_menu(line, menu, window, cx),
        None => (line, 0.),
    };
    // Its "⋯": its click is its own, never the row's.
    let more = menu.map(|menu| {
        div()
            .id(ElementId::Name(format!("rail-agent-more-{id}").into()))
            .flex_none()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                Button::icon(
                    ElementId::Name(format!("rail-agent-more-{id}-button").into()),
                    Icon::More,
                    "Agent actions",
                )
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    menu.update(cx, |menu, cx| menu.open(window, cx));
                }),
            )
            .test_support()
    });
    let drawn = selectable(line, selected, move |d, hover, chosen| {
        d.bg(mix(p.hover.opacity(hover.max(lit)), p.card2, chosen))
            .children(more.map(|more| div().flex_none().opacity(hover.max(lit)).child(more)))
    })
    .into_any_element();
    presence(
        ElementId::Name(format!("rail-agent-item-{id}").into()),
        present,
        div()
            .id(ElementId::Name(format!("rail-agent-{id}").into()))
            .child(drawn)
            .test_support(),
    )
    .into_any_element()
}

/// The machine of a launch of another machine, `None` when it runs here, and its launch as the
/// page shows it.
fn remote_launch(remote: &crate::model::RemoteAgent) -> (Option<String>, Launch) {
    (
        (!remote.here).then(|| remote.machine.clone()),
        Launch {
            key: remote.key.clone(),
            agent: remote.agent.clone(),
            launcher: remote.caller.clone(),
            title: remote.title.clone(),
            lasting: remote.kind != "child",
        },
    )
}

/// Shows the launch of another machine in its launcher's page, read on its machine (#1537).
fn show_remote(
    shell: &Option<WeakEntity<Shell>>,
    page: &WeakEntity<SessionPage>,
    machine: &Option<String>,
    launch: &Launch,
    cx: &mut App,
) {
    if let (Some(shell), Some(page)) = (shell, page.upgrade()) {
        let (machine, launch) = (machine.clone(), launch.clone());
        shell
            .update(cx, |shell, cx| {
                shell.show_launch(&page, machine, launch, cx)
            })
            .ok();
    }
}

/// The rail's Workspace "⋯" menu, for a ticket linked or not.
fn workspace_menu_of(
    page: &WeakEntity<SessionPage>,
    rail: &WeakEntity<SessionRail>,
    removable: bool,
    linked: bool,
    cx: &mut Context<Menu>,
) -> Menu {
    let editor = page.clone();
    let (linking, unlinks, removes) = (rail.clone(), rail.clone(), rail.clone());
    workspace_menu(
        "workspace-menu",
        WorkspaceActions {
            open_in_editor: Box::new(move |cx| {
                editor.update(cx, |page, _| page.open_in_editor()).ok();
            }),
            ticket_linked: linked,
            // A ticket is linked to a workspace: a session in the project's folder has none to
            // link, as it has none to remove.
            link_ticket: removable.then(|| -> WorkspaceAction {
                Box::new(move |cx| {
                    linking.update(cx, |rail, cx| rail.start_linking(cx)).ok();
                })
            }),
            unlink_ticket: removable.then(|| -> WorkspaceAction {
                Box::new(move |cx| {
                    unlinks
                        .update(cx, |rail, cx| rail.link_ticket(None, cx))
                        .ok();
                })
            }),
            prepare: None,
            remove: removable.then(|| -> WorkspaceAction {
                Box::new(move |cx| {
                    removes.update(cx, |rail, cx| rail.ask_removal(cx)).ok();
                })
            }),
        },
        cx,
    )
}

/// What a workspace's "⋯" offers, wherever it is drawn: the rail's Workspace and the workspace's
/// place on the project page build it with this, so that both say the same.
pub struct WorkspaceActions {
    pub open_in_editor: WorkspaceAction,
    /// A ticket is linked to the workspace: its menu offers to change and to unlink it, not to
    /// link one.
    pub ticket_linked: bool,
    /// Shows where a ticket is typed; `None` where the workspace links none.
    pub link_ticket: Option<WorkspaceAction>,
    pub unlink_ticket: Option<WorkspaceAction>,
    /// Plays its setup again; `None` where it is not prepared from.
    pub prepare: Option<WorkspaceAction>,
    /// Asks before removing it; `None` where it is not removed from.
    pub remove: Option<WorkspaceAction>,
}

pub type WorkspaceAction = Box<dyn Fn(&mut App)>;

/// What a removal that went through says beside it.
#[derive(Clone, Copy, Default)]
pub struct Removed<'a> {
    /// The teardown steps that failed, the removal having gone on.
    pub warned: Option<&'a str>,
    /// Where its files stay, when it was forgotten without its disk.
    pub left: Option<&'a str>,
}

/// What a toast says of a workspace's removal, from the project page's place or the session's
/// rail: removed, or not removed with the refusal's detail.
pub(crate) fn removal_toast(name: &str, refused: Option<&str>, done: Removed<'_>) -> Toast {
    let removed = || Toast::success(format!("Workspace {name} removed"));
    match (refused, done.warned, done.left) {
        (Some(why), ..) => {
            Toast::failure(format!("Workspace {name} was not removed")).detail(why.to_owned())
        }
        (None, Some(failed), _) => Toast::failure(format!(
            "Workspace {name} removed, but a teardown step failed"
        ))
        .detail(failed.to_owned()),
        (None, None, Some(left)) => removed().detail(format!(
            "Its files stay in {left} if its disk comes back; its branches are kept."
        )),
        (None, None, None) => {
            removed().detail("Its folder is gone; a branch with commits of its own stays.")
        }
    }
}

/// A workspace's "⋯" menu.
pub fn workspace_menu(id: &str, actions: WorkspaceActions, cx: &mut Context<Menu>) -> Menu {
    let WorkspaceActions {
        open_in_editor,
        ticket_linked,
        link_ticket,
        unlink_ticket,
        prepare,
        remove,
    } = actions;
    let mut menu = Menu::new(
        ElementId::Name(id.to_owned().into()),
        "Workspace actions",
        cx,
    )
    .entry(
        "open-in-editor",
        "Open in editor",
        Some(Icon::OpenInEditor),
        move |_, cx| open_in_editor(cx),
    );
    if let Some(link) = link_ticket {
        let (label, glyph) = match ticket_linked {
            true => ("Change the ticket…", Icon::Change),
            false => ("Link a ticket…", glyphs::TICKET),
        };
        menu = menu.entry("workspace-link-ticket", label, Some(glyph), move |_, cx| {
            link(cx)
        });
    }
    if let Some(unlink) = unlink_ticket.filter(|_| ticket_linked) {
        menu = menu.entry(
            "workspace-unlink-ticket",
            "Unlink the ticket",
            Some(Icon::Unlink),
            move |_, cx| unlink(cx),
        );
    }
    if let Some(prepare) = prepare {
        menu = menu.entry(
            "workspace-prepare",
            "Prepare again",
            Some(Icon::Restart),
            move |_, cx| prepare(cx),
        );
    }
    if let Some(remove) = remove {
        menu = menu.danger("remove-workspace", "Remove workspace…", move |_, cx| {
            remove(cx)
        });
    }
    menu
}

/// A pull request's row: its number and state, and its checks' mark, drawn by shape as well as
/// colour. The project page's place draws the same.
pub(crate) fn pull_row(id: ElementId, pull: &PullRequest, cx: &App) -> Stateful<Div> {
    let p = palette(cx);
    let (mark, color, said) = match pull.mark.as_deref() {
        Some("passing") => (Some(Icon::Check), p.ok, "checks passing"),
        Some("failing") => (Some(Icon::Close), p.fail, "checks failing"),
        Some("stopped") => (Some(Icon::Stopped), p.faint, "checks stopped"),
        Some(_) => (Some(Icon::Running), p.run, "checks pending"),
        None => (None, p.faint, "no checks"),
    };
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(space::SM)
        .cursor_pointer()
        .mono(FACT_SIZE)
        .reads(SharedString::from(format!("{}, {said}", pull.label())))
        .child(SharedString::from(pull.label()))
        .children(mark.map(|mark| icon(mark).size(px(12.)).text_color(color)))
}

/// A [`pull_row`] once its handlers and children are on: its hover fades in.
pub(crate) fn pull_hover(row: Stateful<Div>, cx: &App) -> gpui_design_system::Hoverable {
    let p = palette(cx);
    hoverable(row, move |d, t| d.text_color(mix(p.mute, p.text, t)))
}

/// What the daemon said when it took a message: its delivery, and the last event before it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Accepted {
    pub delivery: String,
    pub after: u64,
    /// Its machine is off: it waits on this one until that one is back, said by why it is off
    /// (`server is offline since 22:14`).
    pub waits: Option<String>,
}

/// A message sent from the composer and not recorded yet: shown from the moment it is sent, in
/// the conversation, or under it where a message waits when a turn ran as it was sent.
#[derive(Clone, Debug)]
pub struct Pending {
    pub key: u64,
    pub text: String,
    /// The passages it quotes, each with its answer: they come back with it to be edited.
    pub quotes: Vec<flottille_protocol::Quote>,
    pub images: Vec<Arc<gpui_kit::Image>>,
    /// The large pasted texts that go with it, as files.
    pub texts: Vec<Pasted>,
    /// The other files attached to it.
    pub files: Vec<AttachedFile>,
    /// Why the daemon refused it: it stays, with Retry and Edit.
    pub refused: Option<String>,
    pub accepted: Option<Accepted>,
    /// A turn ran as it was sent, the bot tidied its memory or something waited already: it is under
    /// the conversation, over the composer, until it is read. Chosen once, as it is sent.
    pub queued: bool,
    /// The last event of the conversation shown as it was sent: its record comes after.
    pub since: Option<u64>,
    /// The id its delivery takes, chosen here: its record is known by it whenever it comes.
    pub delivery: String,
    /// The ask whose card was in front of the user as they sent it (`agent.send`'s `seen`).
    pub seen: Option<Vec<u64>>,
}

impl Pending {
    /// Sent, and the daemon has not answered yet.
    pub fn in_flight(&self) -> bool {
        self.accepted.is_none() && self.refused.is_none()
    }

    /// Taken by the daemon as `delivery`, and not refused since.
    fn is(&self, delivery: &str) -> bool {
        self.refused.is_none()
            && self
                .accepted
                .as_ref()
                .is_some_and(|a| a.delivery == delivery)
    }
}

/// The id of a part of a message being sent: `pending-<key>-<part>`.
pub fn pending_part(key: u64, part: &str) -> ElementId {
    ElementId::Name(format!("pending-{key}-{part}").into())
}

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
    dock: WeakEntity<crate::ask_dock::AskDock>,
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
    options: Entity<SessionOptions>,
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
    waits: bool,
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
    /// The root waits for a known quota reset: the composer offers to resume at it.
    quota: Option<Quota>,
    /// The last wait that was offered: the chip keeps its words and its fill while it fades out.
    quota_last: Option<Quota>,
    /// The switch flipped, until the daemon answers: what it was asked to become.
    quota_pending: Option<bool>,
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
            toolbar_width: Rc::new(Cell::new(px(0.))),
            quota: None,
            quota_last: None,
            quota_pending: None,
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

    fn set_tidying(&mut self, tidying: bool, cx: &mut Context<Self>) {
        if self.tidying != tidying {
            self.tidying = tidying;
            self.sync_status(cx);
            cx.notify();
        }
    }

    fn set_stayed(&mut self, stayed: Option<String>, cx: &mut Context<Self>) {
        if self.stayed != stayed {
            self.stayed = stayed;
            self.sync_status(cx);
            cx.notify();
        }
    }

    fn set_activity(&mut self, activity: Option<Activity>, cx: &mut Context<Self>) {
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

    fn set_images(&mut self, images: Option<bool>) {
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

    /// The root's wait for its quota's reset, as the tree says it: the switch shows while the
    /// reset is known.
    pub fn set_quota(&mut self, quota: Option<Quota>, cx: &mut Context<Self>) {
        let quota = quota.filter(|quota| quota.reset_at.is_some());
        if self.quota != quota {
            self.quota = quota;
            self.quota_last = quota.or(self.quota_last);
            cx.notify();
        }
    }

    /// Whether the switch shows, and whether it is on: what it was asked to become while the
    /// daemon has not answered.
    pub fn quota_offer(&self) -> Option<bool> {
        self.quota
            .map(|quota| self.quota_pending.unwrap_or(quota.resume))
    }

    pub fn toggle_quota(&mut self, cx: &mut Context<Self>) {
        let Some(on) = self.quota_offer() else {
            return;
        };
        if self.quota_pending.is_some() {
            return;
        }
        self.quota_pending = Some(!on);
        let command = Command::QuotaResume {
            session: self.session.clone(),
            resume: !on,
        };
        self.asks.send(command);
        cx.notify();
    }

    /// The daemon's answer to a flip: taken, the tree says it next; refused, the switch goes
    /// back and a toast says why.
    pub fn quota_answered(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        let asked = self.quota_pending.take();
        match refused {
            None => {
                if let (Some(quota), Some(asked)) = (&mut self.quota, asked) {
                    quota.resume = asked;
                }
            }
            Some(why) => toast(
                Toast::failure("The resume at the reset was not changed").detail(why),
                cx,
            ),
        }
        cx.notify();
    }

    /// Resume at the reset, a quiet chip at the end of the toolbar's controls while the root waits
    /// for its quota: its room opens and it fades in, folds and fades out; its ground follows the
    /// choice (never the accent fill) and its label the reset. At rest it is its natural width,
    /// and the explanation is its tooltip. In a short toolbar its words give way to its icon.
    fn render_quota(
        &self,
        squeeze: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let offered = self.quota.is_some();
        let shown = fade("reply-quota-shown", offered, PANEL, window, cx);
        if !offered && shown == 0.0 {
            return None;
        }
        let on = self
            .quota_offer()
            .or(self.quota_last.map(|quota| quota.resume));
        let label = self
            .quota
            .or(self.quota_last)
            .and_then(|quota| quota.reset_at)
            .map(resume_at)
            .unwrap_or_default();
        let icon_only = squeeze > 0.5;
        // The chip's room is for an hour: the date of another day is in its tooltip, as the hour is
        // without its words.
        let day = self
            .quota
            .or(self.quota_last)
            .and_then(|quota| resets(quota.reset_at?))
            .filter(|when| icon_only || when.starts_with("on "));
        let tooltip = match day {
            Some(when) => format!("Resets {when}. {QUOTA_HINT}"),
            None => QUOTA_HINT.to_owned(),
        };
        let chip = Button::choice("reply-quota", label, on.unwrap_or(false))
            .ghost()
            .when(icon_only, |b| b.leading(Icon::Clock))
            .icon_only(icon_only)
            .tooltip(tooltip)
            .disabled(self.quota_pending.is_some())
            .on_click(cx.listener(|this, _, _, cx| this.toggle_quota(cx)));
        let room = QUOTA_CHIP_WIDTH + (ICON_CHIP_WIDTH - QUOTA_CHIP_WIDTH) * squeeze;
        Some(
            Self::squeezed(chip.into_any_element(), QUOTA_CHIP_WIDTH, squeeze)
                .opacity(shown)
                .when(shown < 1.0, |d| d.w(px(room) * shown).overflow_hidden())
                .into_any_element(),
        )
    }

    fn set_running(&mut self, running: bool, cx: &mut Context<Self>) {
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

    /// The commands the `/` list offers now, each with its description: those whose name holds
    /// what follows the `/`, the project's, then the composer's own (`/reload-tools`), which
    /// takes the place of a project's command of its name. None while the list is closed.
    pub fn slash_entries(&self) -> Vec<(String, String)> {
        let (Some(typed), Some(commands), false) = (&self.slash, &self.commands, self.dismissed)
        else {
            return Vec::new();
        };
        let typed = typed.to_lowercase();
        let reviews = |name: &str| self.review && crate::extensions::review::is_command(name);
        commands
            .iter()
            .filter(|p| p.name != RELOAD_COMMAND && p.name.to_lowercase().contains(&typed))
            .filter(|p| !reviews(&p.name))
            .map(|p| (p.name.clone(), p.description.clone()))
            .chain(
                // A bot's tools are its settings' business, never its page's.
                (!self.to_bot && RELOAD_COMMAND.contains(&typed))
                    .then(|| (RELOAD_COMMAND.to_owned(), RELOAD_COMMAND_LINE.to_owned())),
            )
            .chain(
                crate::extensions::review::COMMANDS
                    .iter()
                    .filter(|(name, _)| self.review && name.contains(&typed))
                    .map(|(name, line)| ((*name).to_owned(), (*line).to_owned())),
            )
            .collect()
    }

    /// The daemon has listed the project's commands since the composer was made.
    pub fn knows_commands(&self) -> bool {
        self.commands.is_some()
    }

    fn slash_open(&self) -> bool {
        self.slash.is_some() && !self.dismissed
    }

    /// The composer, knowing what the window knows of the parts the user can turn off.
    pub fn with_extensions(mut self, extensions: WeakEntity<crate::extensions::Registry>) -> Self {
        self.extensions = extensions;
        self
    }

    /// The message changed, its cursor at its end: a text set from code says it here.
    pub fn typed(&mut self, text: &str, cx: &mut Context<Self>) {
        self.typed_at(text, text.len(), cx);
    }

    /// The message changed, its cursor at the byte `cursor`: a word there that starts with `/`
    /// opens the list, asking the daemon for the commands again (the project's file is the user's
    /// to edit). The field says it when the user types.
    pub fn typed_at(&mut self, text: &str, cursor: usize, cx: &mut Context<Self>) {
        let cursor = cursor.min(text.len());
        let start = text[..cursor].rfind(char::is_whitespace).map_or(0, |at| {
            at + text[at..].chars().next().map_or(1, char::len_utf8)
        });
        let end = text[cursor..]
            .find(char::is_whitespace)
            .map_or(text.len(), |at| cursor + at);
        // A command's chip is a command already: it opens no list.
        let chipped = self
            .field
            .read(cx)
            .tokens()
            .iter()
            .any(|span| span.range().start < end.max(start + 1) && start < span.range().end);
        let slash = text[start..end]
            .strip_prefix('/')
            .filter(|_| !chipped)
            .map(str::to_owned);
        self.slash_at = start..end;
        // `/review` is offered while Review is on in the project. Not read through the shell,
        // which may be the one setting the text.
        self.review = self.extensions.upgrade().is_some_and(|extensions| {
            extensions
                .read(cx)
                .active(crate::extensions::review::NAME, &self.project)
        });
        if slash.is_none() {
            self.dismissed = false;
        }
        if slash.is_some() && self.slash.is_none() {
            self.list_commands(cx);
        }
        if self.slash != slash {
            self.slash = slash;
            self.highlighted = 0;
            cx.notify();
        }
    }

    /// Asks the daemon for the project's commands: the `/` list offers them, and the chips know
    /// them.
    fn list_commands(&self, _: &mut Context<Self>) {
        // A bot is of no project: it has no commands to offer.
        if self.project.is_empty() {
            return;
        }
        let command = Command::Commands {
            project: self.project.clone(),
        };
        self.asks.send(command);
    }

    /// The project's commands, as the daemon listed them.
    pub fn commands_listed(
        &mut self,
        project: &str,
        listed: &Result<Vec<CommandInfo>, String>,
        cx: &mut Context<Self>,
    ) {
        if project != self.project {
            return;
        }
        if let Ok(list) = listed
            && self.commands.as_ref() != Some(list)
        {
            self.commands = Some(list.clone());
            self.highlighted = 0;
            // The commands of a message put back become chips once they are known.
            self.rechip = true;
            cx.notify();
        }
    }

    fn highlight(&mut self, by: isize, cx: &mut Context<Self>) {
        let count = self.slash_entries().len();
        if count > 0 {
            self.highlighted = (self.highlighted as isize + by).rem_euclid(count as isize) as usize;
            cx.notify();
        }
    }

    /// Enter: picks the command the `/` list is on; with none offered, the message is sent as
    /// text.
    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let entries = self.slash_entries();
        match entries.get(self.highlighted).or(entries.first()) {
            Some((name, _)) => {
                let name = name.clone();
                self.complete(&name, true, window, cx)
            }
            None => self.send(window, cx),
        }
    }

    /// Completes the `/` word at the cursor into `/name `, the rest of the message as it was, for
    /// the user to add what the command is about before sending.
    pub fn pick(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.complete(name, false, window, cx);
    }

    /// `pick`; `entered` when Enter picked it, whose line break the field put after the word.
    /// `/reload-tools` is done at once, its word taken out of the message.
    fn complete(&mut self, name: &str, entered: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.slash = None;
        self.dismissed = true;
        self.has_text = true;
        let now = self.field.read(cx).value().to_string();
        let at = self.slash_at.start.min(now.len())..self.slash_at.end.min(now.len());
        let after = &now[at.end..];
        // The line break Enter put after the word goes.
        let broken = entered && after.starts_with('\n');
        let after = if broken { &after[1..] } else { after };
        if (self.review && crate::extensions::review::is_command(name))
            || (name == RELOAD_COMMAND && !self.to_bot)
        {
            // Done at once: its word leaves the message, and the spaces after it.
            let spaces = after.len() - after.trim_start().len();
            let end = at.end + usize::from(broken) + spaces;
            self.field.update(cx, |field, cx| {
                field.set_selected_range(at.start..end, cx);
                field.replace("", window, cx);
            });
            self.has_text = !self.field.read(cx).value().trim().is_empty();
            if name == RELOAD_COMMAND {
                let command = Command::ReloadTools {
                    session: self.session.clone(),
                };
                self.asks.send(command);
            } else if name == crate::extensions::review::STOP_COMMAND {
                crate::extensions::review::stop(&self.asks, &self.session);
            } else {
                crate::extensions::review::start(&self.asks, &self.session);
            }
            cx.notify();
            return;
        }
        if broken {
            self.field.update(cx, |field, cx| {
                field.set_selected_range(at.end..at.end + 1, cx);
                field.replace("", window, cx);
            });
        }
        // The word becomes the command's chip, a space after it for what it is about.
        self.field
            .update(cx, |field, cx| field.set_selected_range(at.clone(), cx));
        self.tokens.update(cx, |field, cx| {
            field.insert(crate::tokens::command(name), window, cx).ok()
        });
        if !after.starts_with(char::is_whitespace) {
            self.field
                .update(cx, |field, cx| field.insert(" ", window, cx));
        } else {
            let caret = at.start + name.len() + 2;
            self.field
                .update(cx, |field, cx| field.set_selected_range(caret..caret, cx));
        }
        cx.notify();
    }

    /// The commands the message uses now, in the order of their first use: the chips under the
    /// field.
    pub fn commands_used(&self, cx: &App) -> Vec<String> {
        let Some(commands) = &self.commands else {
            return Vec::new();
        };
        let text = self.field.read(cx).value().to_string();
        let mut used: Vec<String> = Vec::new();
        for (_, name) in flottille_core::commands::used(&text, |name| {
            commands.iter().any(|command| command.name == name)
        }) {
            if !used.iter().any(|known| known == name) {
                used.push(name.to_owned());
            }
        }
        used
    }

    /// The `/` list, over the composer: the commands offered. It unfolds when it opens and folds
    /// away when it closes, and its height follows its rows.
    fn render_slash(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let entries = self.slash_entries();
        // A word that names no command is a message like any other: nothing to show, unless the
        // project has no command at all.
        let none = self.slash_open()
            && self.slash.as_deref() == Some("")
            && self.commands.as_ref().is_some_and(|c| c.is_empty());
        let open = !entries.is_empty() || none;
        let on = entries.get(self.highlighted).or(entries.first()).cloned();
        if open {
            let now = cx.background_executor().now();
            self.slash_rows.sync(
                entries.into_iter().map(|entry| (entry.0.clone(), entry)),
                now,
                cx.reduce_motion(),
            );
        }
        // The composer's own commands sit under their heading, the project's under theirs: the
        // note about the project's commands belongs to the second one alone.
        let mut builtin: Vec<AnyElement> = Vec::new();
        let mut project: Vec<AnyElement> = Vec::new();
        for row in self.slash_rows.rows() {
            let (name, description) = row.value.clone();
            let is_builtin = name == RELOAD_COMMAND
                || (self.review && crate::extensions::review::is_command(&name));
            let picked = name.clone();
            let mut line = ListRow::new(
                ElementId::Name(format!("slash-{name}").into()),
                format!("/{name}"),
            )
            .line(description)
            .selected(open && on.as_ref().is_some_and(|(on, _)| *on == name));
            if open && !row.placement.is_gone() {
                line = line.on_click(
                    cx.listener(move |this, _, window, cx| this.pick(&picked, window, cx)),
                );
            }
            let item = gpui_design_system::Item::new(
                ElementId::Name(format!("slash-item-{name}").into()),
                row.placement,
                line,
            )
            .gap(space::XS)
            .into_any_element();
            if is_builtin {
                builtin.push(item);
            } else {
                project.push(item);
            }
        }
        let flottille_s = |name: &str| {
            name == RELOAD_COMMAND || (self.review && crate::extensions::review::is_command(name))
        };
        let builtin_listed = self
            .slash_rows
            .rows()
            .any(|row| flottille_s(&row.value.0) && !row.placement.is_gone());
        let project_listed = self
            .slash_rows
            .rows()
            .any(|row| !flottille_s(&row.value.0) && !row.placement.is_gone());
        let note = div()
            .id("slash-none")
            .reads("No command of this project yet: add one in its settings.")
            .px(space::MD)
            .py(space::SM)
            .text_size(px(12.5))
            .text_color(p.faint)
            .child("No command of this project yet: add one in its settings.")
            .test_support();
        let card = div()
            .id("slash-list")
            .when(open, |card| card.occlude())
            .p(space::SM)
            .rounded(px(12.))
            .bg(p.card)
            .border_1()
            .border_color(p.line2)
            .shadow_lg()
            .flex()
            .flex_col()
            // The rows are `Item`s, which fold the gap of this column: it keeps it, and the labels
            // and the note borrow it (`KEPT` in `tests/a_block_has_its_own_space.rs`).
            .gap(space::XS)
            .child(
                presence(
                    "slash-builtin-label",
                    builtin_listed,
                    section_label("Flottille", cx),
                )
                .gap(space::XS),
            )
            .children(builtin)
            .child(
                presence(
                    "slash-project-label",
                    project_listed || none,
                    section_label("This project", cx),
                )
                .gap(space::XS),
            )
            .children(project)
            .child(presence("slash-note", none, note).gap(space::XS))
            .test_support();
        let panel = div()
            .absolute()
            .left_0()
            .right_0()
            .bottom(gpui_kit::relative(1.))
            .pb(space::SM)
            .child(presence("slash-panel", open, card));
        // Drawn over the page (deferred) only while it is open or folds away: a deferred draw
        // keeps GPUI from drawing the views around it again from their last frame, so a closed
        // list would have every frame of a face on the page or in the sidebar build the page
        // or the whole shell again (#2047). Folded, it draws nothing, in place.
        let now = cx.background_executor().now();
        if open {
            self.slash_leaving = Some(now + PANEL);
        }
        if self.slash_leaving.is_some_and(|until| now < until) {
            if !open {
                // One frame past the fold, to draw it in place again.
                window.request_animation_frame();
            }
            gpui_kit::deferred(panel).priority(1).into_any_element()
        } else {
            self.slash_leaving = None;
            panel.into_any_element()
        }
    }

    /// Deletes a file kept from a message taken back, which the message sent now leaves out.
    fn forget_file(&self, name: String) {
        self.asks.send(Command::ForgetFile {
            session: self.session.clone(),
            name,
        });
    }

    /// Sends what the field holds to the root agent: it leaves the composer at once and shows as
    /// a message being sent until the daemon records it.
    pub fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Each picture's chip goes as its marker, where the agent finds it (#773), and each pasted
        // text's as its marker with the text as a file (#848), and each quote's as its marker
        // (#2122): the agent reads what was written in its order.
        let (message, quotes) = self.message_now(cx);
        let message = message.trim().to_owned();
        if self.sending {
            return;
        }
        // A picture that is not there yet would be left behind: the sender waits for it.
        if self.is_scaling() {
            return toast(Toast::failure(NOT_SENT).detail(STILL_SCALING), cx);
        }
        if message.is_empty() && self.attached.is_empty() && self.quotes.is_empty() {
            return;
        }
        for name in self.attached.forget() {
            self.forget_file(name);
        }
        let key = self.next_pending;
        self.next_pending += 1;
        // A bot's questions wait for their card, whatever is written to it. Another machine is told
        // only once it was seen on a build that takes it: one of before would refuse the message.
        let seen = (!self.to_bot && crate::machines::front_takes_seen(cx)).then(|| {
            let shown = self.dock.upgrade().and_then(|dock| {
                // The card shown, unfolded and not answered yet.
                let card = dock.read(cx).shown()?.read(cx);
                (!card.is_folded() && !card.is_sent(cx)).then(|| card.seq())
            });
            shown.into_iter().collect()
        });
        self.pending.push(Pending {
            key,
            seen,
            text: message,
            quotes,
            images: self.attached.take(cx),
            texts: self.attached.take_texts(cx),
            files: self.attached.take_files(cx),
            refused: None,
            accepted: None,
            queued: self.running || self.tidying || self.waits || self.sends_under(),
            since: None,
            delivery: format!(
                "user-{}{}",
                flottille_core::agent::new_id().unwrap_or_default(),
                flottille_core::agent::new_id().unwrap_or_default()
            ),
        });
        self.quotes.take();
        self.has_text = false;
        self.tokens
            .update(cx, |field, cx| field.set_value(Vec::new(), window, cx).ok());
        self.typed("", cx);
        // Sent: its draft goes now, not 500 ms later, so that a window closed right after does
        // not bring the sent words back.
        self.keep_draft_now(cx);
        self.ask(key, cx);
    }

    /// Whether a message being sent goes over the composer: the next goes after it.
    fn sends_under(&self) -> bool {
        self.pending.iter().any(|p| p.queued && p.refused.is_none())
    }

    /// Asks the daemon to take the message `key`.
    fn ask(&mut self, key: u64, cx: &mut Context<Self>) {
        let Some(pending) = self.pending.iter().find(|p| p.key == key) else {
            return;
        };
        self.sending = true;
        let command = Command::Reply {
            session: self.session.clone(),
            key,
            message: pending.text.clone(),
            images: pending
                .images
                .iter()
                .map(|image| Picture {
                    mime: image.format.mime_type().to_owned(),
                    bytes: image.bytes.clone(),
                })
                .collect(),
            texts: pending.texts.clone(),
            files: pending.files.clone(),
            // A bot's compaction is Flottille's own, never offered on its page.
            compact: self.compact_offer().filter(|_| !self.to_bot),
            to_bot: self.to_bot,
            quotes: pending.quotes.clone(),
            delivery: pending.delivery.clone(),
            seen: pending.seen.clone(),
        };
        self.asks.send(command);
        cx.notify();
    }

    /// Sends again a message the daemon refused: it shows as being sent again, in its place.
    pub fn retry(&mut self, key: u64, cx: &mut Context<Self>) {
        if self.sending {
            return;
        }
        let Some(pending) = self.pending.iter_mut().find(|p| p.key == key) else {
            return;
        };
        if pending.refused.take().is_none() {
            return;
        }
        pending.accepted = None;
        pending.since = None;
        self.ask(key, cx);
    }

    /// Puts a message the daemon refused back in the composer: it leaves the conversation.
    pub fn edit_pending(&mut self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self
            .pending
            .iter()
            .position(|p| p.key == key && p.refused.is_some())
        else {
            return;
        };
        let pending = self.pending.remove(at);
        let pictures = pending
            .images
            .iter()
            .map(|image| Picture {
                mime: image.format.mime_type().to_owned(),
                bytes: image.bytes.clone(),
            })
            .collect();
        self.restore_all(
            &pending.text,
            pictures,
            (pending.texts, pending.files),
            pending.quotes,
            true,
            window,
            cx,
        );
    }

    /// The message `key` is recorded: it is shown as the daemon has it now.
    pub fn resolve(&mut self, key: u64, cx: &mut Context<Self>) -> Option<Pending> {
        let at = self.pending.iter().position(|p| p.key == key)?;
        cx.notify();
        Some(self.pending.remove(at))
    }

    /// A waiting message taken back to be changed: its text goes at the end of what the field
    /// holds, so that nothing typed is lost, and its pictures join the ones already attached.
    pub fn restore(
        &mut self,
        text: &str,
        pictures: Vec<Picture>,
        quotes: Vec<flottille_protocol::Quote>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.restore_all(text, pictures, Default::default(), quotes, true, window, cx);
    }

    /// [`Reply::restore`], with the pasted texts and the files the message carried: their markers
    /// become their chips again, each quote's too where it stood (one of an older window's goes
    /// after the text, its answer after it).
    #[allow(clippy::too_many_arguments)]
    fn restore_all(
        &mut self,
        text: &str,
        pictures: Vec<Picture>,
        carried: (Vec<Pasted>, Vec<AttachedFile>),
        quotes: Vec<flottille_protocol::Quote>,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Its pictures' markers become their chips again, its commands once they are known.
        let (text, keys) = crate::quotes::Quotes::restore(text, quotes, cx);
        let restored = self.attached.restore_with(&text, pictures, carried, cx);
        let restored = crate::quotes::Quotes::chips(restored, &keys, cx);
        let mut pieces = self.tokens.read(cx).value(cx);
        if crate::tokens::sent_text(&pieces, |_| None)
            .trim()
            .is_empty()
        {
            pieces = restored;
        } else {
            if let Some(Piece::Text(last)) = pieces.last_mut() {
                *last = last.trim_end().to_owned().into();
            }
            pieces.push(Piece::Text("\n".into()));
            pieces.extend(restored);
        }
        self.tokens
            .update(cx, |field, cx| field.set_value(pieces, window, cx).ok());
        self.quotes.follow(&self.tokens, cx);
        let joined = self.field.read(cx).value().to_string();
        let end = joined.len();
        self.field
            .update(cx, |field, cx| field.set_selected_range(end..end, cx));
        self.has_text = !joined.trim().is_empty();
        self.typed(&joined, cx);
        // Put back by code, not typed: a message that ends with a command is not asking for the
        // list, and Enter sends it.
        self.dismissed = self.slash.is_some();
        self.rechip = true;
        self.list_commands(cx);
        // A draft read at opening does not take the focus from where the user put it.
        if focus {
            let focus = self.field.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    /// What the daemon answered for the message `key`: it waits to be recorded, or it stays
    /// where it is, refused, with why.
    pub fn replied(&mut self, key: u64, answer: Result<Accepted, String>, cx: &mut Context<Self>) {
        self.sending = false;
        // An answer to a message answered already (said refused by the agent's end) is late.
        let Some(at) = self
            .pending
            .iter()
            .position(|p| p.key == key && p.in_flight())
        else {
            return cx.notify();
        };
        match answer {
            Ok(accepted) => {
                let left = self.left.remove(&accepted.delivery);
                self.pending[at].accepted = Some(accepted);
                match left {
                    Some(Some(why)) => self.pending[at].refused = Some(why),
                    Some(None) => {
                        self.pending.remove(at);
                    }
                    None => {}
                }
            }
            Err(why) => self.pending[at].refused = Some(why),
        }
        cx.notify();
    }

    /// A delivery left the queue: taken back (`why` is `None`), or never to be read, and why.
    /// The message it is leaves, or stays refused; one not answered yet finds it on its answer.
    pub fn delivery_left(&mut self, delivery: &str, why: Option<String>, cx: &mut Context<Self>) {
        let Some(at) = self.pending.iter().position(|p| p.is(delivery)) else {
            if self.pending.iter().any(Pending::in_flight) {
                self.left.insert(delivery.to_owned(), why);
            }
            return;
        };
        match why {
            Some(why) => self.pending[at].refused = Some(why),
            None => {
                self.pending.remove(at);
            }
        }
        cx.notify();
    }

    /// The root ended or failed: what it took and has not read yet will never be, and says why.
    pub fn root_ended(&mut self, why: &str, cx: &mut Context<Self>) {
        let mut changed = false;
        for pending in &mut self.pending {
            if pending.accepted.is_some() && pending.refused.is_none() {
                pending.refused = Some(why.to_owned());
                changed = true;
            }
        }
        if changed {
            cx.notify();
        }
    }

    /// Stamps the messages just sent with the last event of the conversation shown.
    fn stamp(&mut self, last: u64) {
        for pending in &mut self.pending {
            pending.since.get_or_insert(last);
        }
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
                    // An optional chip goes after the fixed controls: its arrival moves none.
                    .children(
                        self.render_quota(squeeze, window, cx)
                            .filter(|_| !self.to_bot),
                    )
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
                                                cx.listener(|this, _, _, cx| this.interrupt(cx)),
                                            ),
                                    ),
                                )
                            })
                            .test_support(),
                    ),
            )
            .test_support()
    }
}

/// What the root does while its turn runs (`Thinking…`, `Writing…`, `Running <tool>…`), in the
/// composer's bar. A change of words cross-fades: the old ones fade out as the new fade in.
pub struct StatusLine {
    current: Option<SharedString>,
    leaving: Option<SharedString>,
    /// How far the change is, 0 to 1.
    motion: Motion,
}

impl StatusLine {
    fn new() -> Self {
        Self {
            current: None,
            leaving: None,
            motion: Motion::settled(1.0),
        }
    }

    fn set(&mut self, status: Option<SharedString>, cx: &mut Context<Self>) {
        if self.current == status {
            return;
        }
        self.leaving = self.current.take();
        self.current = status;
        let now = cx.background_executor().now();
        self.motion
            .play(0.0, 1.0, Duration::ZERO, PANEL, now, cx.reduce_motion());
        cx.notify();
    }

    /// The words shown now.
    pub fn shown(&self) -> Option<&str> {
        self.current.as_deref()
    }
}

impl Render for StatusLine {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let now = cx.background_executor().now();
        let t = self.motion.value(now);
        if self.motion.is_running(now) {
            window.request_animation_frame();
        } else {
            self.leaving = None;
        }
        let line = |id: &'static str,
                    text: SharedString,
                    opacity: f32,
                    window: &mut Window,
                    cx: &mut App| {
            tipped_when_cut(
                div()
                    .id(id)
                    .reads(text.clone())
                    .text_size(px(12.5))
                    .text_color(p.faint)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .opacity(opacity)
                    .child(text.clone()),
                text,
                window,
                cx,
            )
        };
        // The new words take the room; the old ones leave over them, from the same edge.
        let current = self
            .current
            .clone()
            .map(|text| line("reply-status", text, t, window, cx));
        div()
            .relative()
            .flex()
            .justify_end()
            .children(current)
            .children(self.leaving.clone().map(|text| {
                let leaving = line("reply-status-leaving", text, 1.0 - t, window, cx);
                match self.current.is_some() {
                    true => div().absolute().right_0().child(leaving).into_any_element(),
                    false => leaving.into_any_element(),
                }
            }))
    }
}

/// What an agent runs on, as a line: its provider and its model.
pub fn runs_on(providers: &Providers, provider: &str, model: Option<&str>) -> String {
    format!("{provider} · {}", providers.model_line(provider, model))
}

/// What a session runs on, as its root's line: its provider and its model, then the Claude account
/// it keeps (`docs/agents.md`, "Accounts") once there is one to tell apart: it is not the first, or
/// the machine has several.
pub fn root_runs_on(providers: &Providers, root: &TreeAgent) -> String {
    let line = runs_on(providers, &root.provider, root.model.as_deref());
    let several = providers
        .get(&root.provider)
        .and_then(|provider| provider.accounts.as_ref())
        .is_some_and(|accounts| accounts.len() > 1);
    match root.account.as_deref() {
        Some(account)
            if root.provider == "claude"
                && (several || account != flottille_core::provider::DEFAULT_ACCOUNT) =>
        {
            format!("{line} · {account}")
        }
        _ => line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::StyleRefinement;

    fn call_allowed_by(by: Option<&str>) -> Call {
        Call {
            id: "c".into(),
            name: "run".into(),
            args: String::new(),
            path: None,
            state: CallState::Done,
            since: 0,
            until: Some(1),
            allowed_by: by.map(str::to_owned),
            cut: None,
            pictures: Vec::new(),
            shows: false,
            asked: true,
            input_refused: false,
            unknown: false,
            retried: false,
            reason: None,
            memory: None,
        }
    }

    #[test]
    fn the_words_of_a_launch_that_needs_the_user_take_the_ink_of_its_mark() {
        let p = Palette::base();
        // Held for the user there: nothing here names what it needs, its mark says it.
        assert_eq!(
            launch_ink(&p, None, AgentState::NeedsYou),
            AgentState::NeedsYou.colors(&p).0
        );
        // What it waits for takes the ink of its own mark.
        assert_eq!(
            launch_ink(&p, Some(AgentState::Blocked), AgentState::Blocked),
            AgentState::Blocked.colors(&p).0
        );
        // A launch that only runs keeps the muted ink.
        assert_eq!(launch_ink(&p, None, AgentState::Running), p.faint);
    }

    #[test]
    fn the_folded_steps_say_who_allowed_them_the_judge_or_full_mode() {
        let line = |by: &[Option<&str>]| {
            allowed_said(&by.iter().map(|by| call_allowed_by(*by)).collect::<Vec<_>>())
        };
        assert_eq!(line(&[None, None]), "");
        assert_eq!(
            line(&[Some("the judge"), Some("the judge")]),
            " · allowed by the judge"
        );
        assert_eq!(
            line(&[Some("Full mode"), Some("Full mode")]),
            " · allowed by Full mode"
        );
        assert_eq!(
            line(&[
                Some("Full mode"),
                None,
                Some("the judge"),
                Some("Full mode")
            ]),
            " · 2 allowed by Full mode · 1 allowed by the judge"
        );
    }

    #[test]
    fn a_markdown_table_takes_its_surface_and_inks_from_the_palette() {
        let dark = Palette::base();
        let mut light = Palette::base();
        (light.bg, light.card, light.card2, light.text, light.mute) = (
            gpui_design_system::color::hex(0xfafafa),
            gpui_design_system::color::hex(0xf0f0f0),
            gpui_design_system::color::hex(0xe6e6e6),
            gpui_design_system::color::hex(0x1c1c1c),
            gpui_design_system::color::hex(0x555555),
        );
        for (p, muted) in [(dark, false), (dark, true), (light, false), (light, true)] {
            let style = markdown_style(&p, muted);
            let ink = if muted { p.mute } else { p.text };
            let reference = StyleRefinement::default();
            assert_eq!(
                style.table().background,
                reference.clone().bg(p.card).background,
                "the frame is the card colour"
            );
            assert_eq!(
                style.table_cell().text.color,
                reference.text_color(ink).text.color,
                "the cells' ink is the reply's"
            );
            assert_eq!(style.code_background(), p.card2, "the header row");
            assert_eq!(style.border(), p.line);
        }
    }

    #[test]
    fn a_typed_url_is_drawn_as_typed_and_the_marks_around_it_are_escaped() {
        let url = "https://bitbucket.org/krinestt/flottille-sandbox/pull-requests/1";
        assert_eq!(
            as_typed(&format!("see {url} now")),
            format!("see {url} now")
        );
        assert_eq!(
            as_typed(&format!("*see* {url}.")),
            format!("\\*see\\* {url}\\."),
            "the full stop is the sentence's, not the address's"
        );
        assert_eq!(
            as_typed(&format!("(a-b: {url}) and {url}")),
            format!("\\(a\\-b: {url}\\) and {url}")
        );
        assert_eq!(
            as_typed("https://en.wikipedia.org/wiki/Foo_(bar) a_b www.example.com/a-b_c"),
            "https://en.wikipedia.org/wiki/Foo_(bar) a\\_b www.example.com/a-b_c"
        );
        assert_eq!(
            as_typed("xhttps://a.b-c"),
            "xhttps://a\\.b\\-c",
            "a word that ends in a scheme is no address"
        );
    }

    fn agent(parent: Option<&str>, state: &str) -> TreeAgent {
        TreeAgent {
            id: "a1".into(),
            parent: parent.map(str::to_owned),
            depth: u64::from(parent.is_some()),
            role: "lead".into(),
            title: Some("build the form".into()),
            state: state.into(),
            state_reason: None,
            provider: "claude".into(),
            account: None,
            model: None,
            effort: None,
            runs_on: String::new(),
            pending: crate::session_link::Pending::default(),
            doing: String::new(),
            waiting_on: None,
            needs_user: false,
            questions: Vec::new(),
            resumable: false,
            stopping: false,
            images: None,
            gate_mode: Some("auto".into()),
            pinned: false,
            context: None,
            context_tokens: None,
            queued: Vec::new(),
            tools_outdated: false,
            tools_reload: false,
            extensions: serde_json::Value::Null,
            compacting: false,
            tidying: None,
            quota: None,
            led_by: None,
            lasting: false,
            asks: None,
            launcher_questions: Vec::new(),
            answering: Vec::new(),
            attention: None,
            workspace: None,
            project: String::new(),
        }
    }

    #[test]
    fn the_older_list_of_tools_is_said_only_of_a_root_that_runs() {
        let mut root = agent(None, "idle");
        assert_eq!(older_tools(Some(&root)), None);
        root.tools_outdated = true;
        assert_eq!(older_tools(Some(&root)), Some(OLDER_TOOLS));
        for ended in ["ended", "failed"] {
            root.state = ended.into();
            assert_eq!(older_tools(Some(&root)), None, "{ended}");
        }
        assert_eq!(older_tools(None), None);
    }

    #[test]
    fn a_ticket_is_the_same_whatever_its_spelling() {
        assert!(same_ticket("#5", "#5"));
        assert!(same_ticket("#5", "5"));
        assert!(same_ticket(" 5 ", "#5"));
        assert!(same_ticket("abc-1", "ABC-1"));
        assert!(same_ticket("#ABC-1", "abc-1"));
        assert!(!same_ticket("#5", "#6"));
        assert!(!same_ticket("ABC-1", "ABC-11"));
        assert!(!same_ticket("#5", "ABC-5"));
    }

    #[test]
    fn a_wait_says_who_since_when_and_that_it_comes_back_by_itself() {
        let blocked = |by: &[&str]| crate::model::Blocked {
            by: by.iter().map(|name| name.to_string()).collect(),
            why: "ticket ATL-48".into(),
            on: None,
            since: 0,
        };
        let line = blocked_line(&blocked(&["Maya"]), false);
        assert!(line.starts_with("Waits for Maya · since "), "{line}");
        // Away from the line of what it waits on, it says what for.
        let line = blocked_line(&blocked(&["Maya"]), true);
        assert!(
            line.starts_with("Waits for Maya: ticket ATL-48 · since "),
            "{line}"
        );
        assert_eq!(
            blocked_tip(&blocked(&["Maya"])),
            "It comes back by itself when Maya answers."
        );
        assert_eq!(
            blocked_tip(&blocked(&["Maya", "Noor"])),
            "It comes back by itself when they answer."
        );
    }

    #[test]
    fn only_a_root_needs_the_user_and_a_child_waiting_on_its_parent_waits() {
        let mut root = agent(None, "working");
        root.needs_user = true;
        assert_eq!(state_of(&root), AgentState::NeedsYou);
        let mut child = agent(Some("r"), "working");
        child.needs_user = true;
        child.waiting_on = Some("parent".into());
        assert_eq!(state_of(&child), AgentState::Waiting);
        child.waiting_on = None;
        assert_eq!(state_of(&child), AgentState::Running);
    }

    #[test]
    fn a_lasting_launch_needs_the_user_and_waits_on_its_launcher() {
        // A session an agent leads is its launcher's child in the tree, and a root of its own.
        let mut led = agent(Some("r"), "idle");
        led.lasting = true;
        led.needs_user = true;
        led.waiting_on = Some("user".into());
        assert_eq!(state_of(&led), AgentState::NeedsYou);
        led.needs_user = false;
        led.waiting_on = Some("pilot".into());
        assert_eq!(state_of(&led), AgentState::Waiting);
    }

    #[test]
    fn an_ended_child_that_reported_is_completed_else_stopped() {
        let mut child = agent(Some("r"), "ended");
        assert_eq!(state_of(&child), AgentState::Stopped);
        child.state_reason = Some("it reported".into());
        assert_eq!(state_of(&child), AgentState::Completed);
        assert_eq!(state_of(&agent(Some("r"), "failed")), AgentState::Failed);
        assert_eq!(state_of(&agent(None, "idle")), AgentState::Idle);
    }

    #[test]
    fn a_root_is_named_by_its_role_and_a_child_by_its_task() {
        assert_eq!(name_of(&agent(None, "idle")), "lead");
        assert_eq!(name_of(&agent(Some("r"), "idle")), "build the form");
    }

    fn node<'a>(id: &'a str, parent: Option<&'a str>, ended: bool) -> Node<'a> {
        Node {
            id,
            parent,
            ended,
            pilot: false,
        }
    }

    #[test]
    fn a_review_is_one_row_with_its_checks_behind_it_ended_or_not() {
        let nodes = [
            node("lead", None, false),
            Node {
                pilot: true,
                ..node("pilot", Some("lead"), false)
            },
            node("bugs", Some("pilot"), true),
            node("standards", Some("pilot"), false),
            node("helper", Some("lead"), false),
        ];
        assert_eq!(
            rail_rows(&nodes, &HashSet::new()),
            [
                agent_row("lead"),
                RailRow::Fold {
                    holder: "pilot".into(),
                    count: 2,
                    open: false
                },
                agent_row("helper"),
            ]
        );
        let open: HashSet<String> = [fold_key("pilot")].into();
        assert_eq!(
            rail_rows(&nodes, &open)[1..4],
            [
                RailRow::Fold {
                    holder: "pilot".into(),
                    count: 2,
                    open: true
                },
                agent_row("bugs"),
                agent_row("standards"),
            ]
        );
    }

    #[test]
    fn a_review_s_row_says_its_checks_and_its_findings() {
        let running = serde_json::json!({"review": {"state": "running",
            "passes": {"done": 1, "total": 2}, "findings": 0, "changed": null}});
        assert_eq!(review_said(&running), "1/2 checks");
        let done = serde_json::json!({"review": {"state": "done",
            "passes": {"done": 3, "total": 4}, "findings": 2, "changed": null}});
        assert_eq!(review_said(&done), "3/4 checks · 2 findings");
    }

    #[test]
    fn the_rail_s_line_goes_on_past_a_child_s_own_children_for_its_later_sibling() {
        // lead, a (child), a1 (a's child), a2 (a's child), b (child), an "ended" row of the lead.
        let rows = [
            None,
            Some(("lead", 1)),
            Some(("a", 2)),
            Some(("a", 2)),
            Some(("lead", 1)),
            None,
        ];
        let lines = rail_lines(&rows);
        // The lead's line starts at the first child and goes on under each child but the last.
        assert_eq!(
            (lines[1].first, lines[1].below),
            (true, true),
            "a: the line goes on below its turn"
        );
        assert_eq!(
            (lines[4].first, lines[4].below),
            (false, false),
            "b: the last"
        );
        // It runs past a's children, whose own line starts under a and stops at the last one.
        assert_eq!(lines[2].through, [1]);
        assert_eq!(lines[3].through, [1]);
        assert!(lines[2].below && !lines[3].below);
        assert!(lines[2].first && !lines[3].first);
        // Nothing runs past the last child, nor beside the lead.
        assert_eq!(lines[0], Lines::default());
        assert_eq!(lines[5], Lines::default());
        assert!(lines[4].through.is_empty());
    }

    #[test]
    fn the_rail_s_line_runs_through_a_folded_row_between_two_children() {
        // The "ended" row of a sits between a's last child and b, and the line goes through it.
        let rows = [
            None,
            Some(("lead", 1)),
            Some(("a", 2)),
            None,
            Some(("lead", 1)),
        ];
        let lines = rail_lines(&rows);
        assert_eq!(lines[3].through, [1]);
        assert!(lines[4].through.is_empty() && !lines[4].below);
    }

    fn agent_row(id: &str) -> RailRow {
        RailRow::Agent(id.to_owned())
    }

    fn fold_row(holder: &str, count: usize, open: bool) -> RailRow {
        RailRow::Fold {
            holder: holder.to_owned(),
            count,
            open,
        }
    }

    #[test]
    fn an_agent_that_ended_leaves_the_panel() {
        let nodes = [
            node("lead", None, false),
            node("live", Some("lead"), false),
            node("old", Some("lead"), true),
            node("older", Some("old"), true),
        ];
        assert_eq!(
            rail_rows(&nodes, &HashSet::new()),
            [agent_row("lead"), agent_row("live")],
            "no row of the ended, and no `N ended`"
        );
    }

    #[test]
    fn a_launch_s_own_launches_fold_under_it_folded_by_default() {
        // lead launched mid (a lasting launch), which launched a and b; a launched deep.
        let nodes = [
            node("lead", None, false),
            node("mid", Some("lead"), false),
            node("a", Some("mid"), false),
            node("deep", Some("a"), false),
            node("b", Some("mid"), true),
            node("other", Some("lead"), false),
        ];
        assert_eq!(
            rail_rows(&nodes, &HashSet::new()),
            [
                agent_row("lead"),
                fold_row("mid", 1, false),
                agent_row("other")
            ]
        );
        let open: HashSet<String> = [fold_key("mid"), fold_key("a")].into();
        assert_eq!(
            rail_rows(&nodes, &open),
            [
                agent_row("lead"),
                fold_row("mid", 2, true),
                fold_row("a", 1, true),
                agent_row("deep"),
                agent_row("other")
            ]
        );
    }

    #[test]
    fn an_ended_child_with_a_child_still_running_keeps_its_place() {
        let nodes = [
            node("lead", None, false),
            node("gone", Some("lead"), true),
            node("deep", Some("gone"), false),
            node("old", Some("lead"), true),
            node("older", Some("old"), true),
        ];
        let open: HashSet<String> = [fold_key("gone")].into();
        assert_eq!(
            rail_rows(&nodes, &open),
            [
                agent_row("lead"),
                fold_row("gone", 1, true),
                agent_row("deep")
            ]
        );
    }

    #[test]
    fn an_ended_root_and_a_child_that_did_not_end_keep_their_place() {
        let nodes = [node("lead", None, true), node("c", Some("lead"), false)];
        assert_eq!(
            rail_rows(&nodes, &HashSet::new()),
            [agent_row("lead"), agent_row("c")]
        );
    }

    #[test]
    fn a_decided_card_folds_into_one_line() {
        let card = ApprovalCard {
            key: RequestKey::page(4),
            number: 4,
            tool: "fs_read".into(),
            base: false,
            judgement: None,
            kind: "call".into(),
            says: Vec::new(),
            asked: Some("Read .env".into()),
            call: None,
            why: None,
            source: None,
            asker: Some("lead".into()),
            needs: None,
            shares_about: None,
            missing: None,
            cut: false,
            words: None,
            shared: None,
            decision: Some("once".into()),
        };
        assert_eq!(card.record().as_deref(), Some("Allowed · Read .env · lead"));
        let pending = ApprovalCard {
            decision: None,
            ..card
        };
        assert_eq!(pending.record(), None);
        let shared = ApprovalCard {
            asked: Some("Start a session led by pc".into()),
            shared: Some(2),
            ..pending
        };
        let allowed = ApprovalCard {
            decision: Some("once".into()),
            ..shared
        };
        assert_eq!(
            allowed.record().as_deref(),
            Some("Allowed · 2 files shared · Start a session led by pc · lead")
        );
    }

    #[test]
    fn a_message_s_time_is_its_date_and_its_time_in_the_local_zone() {
        assert_eq!(said_at_offset(1_793_455_500_000, 0), "31 Oct 2026, 14:05");
        assert_eq!(
            said_at_offset(1_793_455_500_000, 3600),
            "31 Oct 2026, 15:05"
        );
        assert_eq!(said_at_offset(1_709_251_140_000, 0), "29 Feb 2024, 23:59");
        assert_eq!(said_at_offset(1_709_251_140_000, 60), "1 Mar 2024, 00:00");
        assert_eq!(said_at_offset(0, -60), "31 Dec 1969, 23:59");
    }

    #[test]
    fn a_banner_s_since_says_the_day_when_it_is_not_today() {
        let at = 1_793_455_500_000;
        // The same day: its time alone.
        assert_eq!(since_at_offset(at, at + 3_600_000, 0), "14:05");
        // Three days later: its day too.
        assert_eq!(
            since_at_offset(at, at + 3 * 86_400_000, 0),
            "31 Oct 2026, 14:05"
        );
        // Past midnight in the local zone, though not in UTC.
        assert_eq!(
            since_at_offset(at, at + 9 * 3_600_000, 3600),
            "31 Oct 2026, 15:05"
        );
    }

    #[test]
    fn durations_are_said_short() {
        assert_eq!(seconds(2_000), "2.0s");
        assert_eq!(seconds(38_400), "38s");
        assert_eq!(seconds(240_000), "4m");
    }

    #[test]
    fn a_long_reply_is_cut_where_a_block_starts_and_its_pieces_make_it_whole() {
        let paragraph = "word ".repeat(200) + "\n\n";
        let fence = format!("```\n{}\n\nnot a cut\n```\n\n", "code ".repeat(1000));
        let items: String = (0..400).map(|n| format!("- item {n}\n")).collect();
        let text = format!(
            "{}{fence}{}{items}  indented\n",
            paragraph.repeat(5),
            paragraph.repeat(5)
        );

        let pieces = markdown_pieces(&text);

        assert_eq!(pieces.concat(), text);
        assert!(pieces.len() > 2, "{}", pieces.len());
        for piece in &pieces[1..] {
            assert!(
                piece.starts_with("word")
                    || piece.starts_with("```")
                    || piece.starts_with("- item"),
                "{:?}",
                &piece[..20]
            );
        }
        // Inside a code block, after a blank line, nothing is cut.
        assert!(pieces.iter().all(|p| !p.starts_with("not a cut")));
        assert!(pieces.iter().any(|p| p.contains("\n\nnot a cut\n```")));
    }

    #[test]
    fn a_short_reply_is_one_piece() {
        assert_eq!(
            markdown_pieces("**a**\n\n- b\n- c\n"),
            ["**a**\n\n- b\n- c\n"]
        );
        assert_eq!(markdown_pieces(""), [""]);
    }

    /// A reply with `before`, then a block of code too long for one piece, holding `inside`:
    /// the block comes whole in one piece, and what follows it is still cut.
    fn keeps_the_block_whole(before: &str, inside: &str) {
        let block = format!(
            "```sh\n{inside}{}```\n",
            "make all\n\necho done\n\n".repeat(300)
        );
        let after = format!("{}\n\n", "word ".repeat(200)).repeat(10);
        let text = format!("{before}{block}\n{after}");

        let pieces = markdown_pieces(&text);

        assert_eq!(pieces.concat(), text);
        assert!(
            pieces.iter().any(|piece| piece.contains(&block)),
            "cut inside the block, after {before:?} with {inside:?} in it"
        );
        assert!(
            pieces.last().is_some_and(|last| last.len() < after.len()),
            "nothing cut after the block, after {before:?} with {inside:?} in it"
        );
    }

    #[test]
    fn a_line_starting_with_an_inline_code_span_opens_no_fence() {
        keeps_the_block_whole("```make``` is the command.\n\n", "");
    }

    #[test]
    fn a_shorter_fence_inside_a_longer_one_closes_nothing() {
        let code = "make all\n\necho done\n\n".repeat(300);
        let block = format!("````md\n```sh\n{code}```\n{code}````\n");
        let text = format!("{block}\nAfter.\n");

        let pieces = markdown_pieces(&text);

        assert_eq!(pieces, [format!("{block}\n"), "After.\n".to_owned()]);
    }

    #[test]
    fn a_fence_less_indented_than_its_item_s_text_is_not_the_item_s() {
        // The text of a `1. ` item starts three columns in.
        let code = "def f():\n    x\n\nmore_code()\n\n".repeat(300);
        let block = format!("  ```py\n{code}  ```\n");
        let text = format!("1. Step\n\n{block}\nAfter.\n");

        let pieces = markdown_pieces(&text);

        assert_eq!(
            pieces,
            [format!("1. Step\n\n{block}\n"), "After.\n".to_owned()]
        );
        // The outer item's text, not that of one nested in it, is what a fence is held to.
        keeps_the_block_whole("1. Step\n   - then\n\n   ```\n   never closed\n\n", "");
    }

    #[test]
    fn a_long_reply_is_never_cut_inside_a_code_block() {
        for before in [
            "~~~\n```\n~~~\n\n",
            "- ```sh\n  make\n  ```\n\n",
            "1. Run:\n\n    ```sh\n    make\n    ```\n\n",
            "Open a block with:\n\n    ```sh\n\n",
            "> ```\n> quoted, never closed\n\n",
            "- ```\n  in an item, never closed\n\n",
        ] {
            keeps_the_block_whole(before, "");
        }
        for inside in [
            "    ```\n\n",
            "> ```\n\n",
            "- ```\n\n",
            "``` not a close\n\n",
        ] {
            keeps_the_block_whole("", inside);
        }
    }

    #[test]
    fn an_image_in_a_reply_is_never_fetched() {
        let source = no_image(&SharedUri::from("https://example.com/x.png"));
        assert!(matches!(source, ImageSource::Custom(_)));
    }
}
