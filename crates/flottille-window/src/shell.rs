//! The window's frame: the list at the left, open or closed to its faces, and the main area
//! showing the open page. It follows the daemon through the [`link`](crate::link) and draws
//! again only the parts a change touches.

mod answers;
mod asked;
mod bell;
mod bot_sessions;
mod bots;
mod composing;
mod elsewhere;
mod folds;
mod forms;
mod groups;
mod hidden;
mod navigation;
mod opener;
mod over;
mod pages;
mod pieces;
mod project;
mod rows;
mod sessions;
mod settings;
mod snapshot;
pub mod switcher;
mod top_bar;
mod update;

pub use top_bar::TopBar;
pub(crate) use top_bar::places;

use crate::state::Status;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use gpui_design_system::{Palette, ToastStack, Type, dismiss_top_overlay, keys_held, palette};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement, IntoElement,
    KeyDownEvent, Modifiers, MouseButton, NavigationDirection, ParentElement, Pixels, Render,
    Styled, Subscription, Task, TestSupportExt as _, WeakEntity, Window, div,
};

use crate::actions::{Actions, Command, Pick};
use crate::add_project::AddProject;
use crate::arrange::{Arrangement, Change};
use crate::chosen::Chosen;
use crate::design;
use crate::extensions::Registry;
use crate::extensions::connection_request::ConnectionRequest;
use crate::extensions::connections::ConnectionsSection;
use crate::group_name::GroupName;
use crate::history::{History, Way};
use crate::kept::Folds;
use crate::link::{self, Connect, Seen, Update};
use crate::machines_page::{MachinesSection, RemovalDialog};
use crate::modals::Modals;
use crate::model::{LinkShown, Place, Snapshot};
use crate::page::MainArea;
use crate::project_settings::ProjectSettingsPage;
use crate::providers::Providers;
use crate::rename::RenameSession;
use crate::rules::RulesEditor;
use crate::session::{Follow, Reply, SessionPage};
use crate::session_link::PullRequest;
use crate::settings::SettingsPage;
use crate::slide::Slide;
use crate::tree::{EndedNode, MachineNode, ProjectNode, SessionRow, Sidebar};
use crate::update_bar::{RESTART_DIALOG, RestartAsk, UpdateBar};
use crate::vault::VaultSection;
use bell::Bell;
use bots::BotMarks;
use forms::Forms;
use hidden::GoneKey;
use pages::{Copied, Pages, Work};
use sessions::{JustStarted, QUOTE_KEYS};
use settings::{Shared, settings_of};
use top_bar::restart_flottille;

use switcher::Switcher;

/// Below this width the session page's rail becomes a drawer from the right.
pub const WIDE: f32 = 1240.;
/// Below this width a page has narrow sides.
pub const NARROW: f32 = 860.;
/// Below this width the list at the left closes to its faces by itself.
pub const CLOSES: f32 = 760.;
/// How often the times ago are looked at; a row is drawn again only when its text changes.
const CLOCK: Duration = Duration::from_secs(30);
/// How often at most an input at the window is told to the daemon: well within the 2 minutes the
/// phone waits for (`crate::machines::Remote::presence`).
const PRESENCE_EVERY: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Three columns.
    Wide,
    /// The rail is a drawer.
    Medium,
    /// The rail is a drawer, and the pages have narrow sides.
    Narrow,
}

impl Layout {
    pub fn of(width: Pixels) -> Self {
        let width = f32::from(width);
        if width >= WIDE {
            Self::Wide
        } else if width >= NARROW {
            Self::Medium
        } else {
            Self::Narrow
        }
    }

    /// The width of the list beside the page, while it is open.
    fn side(self) -> Pixels {
        match self {
            Self::Wide => design::list::WIDTH,
            Self::Medium | Self::Narrow => design::list::WIDTH_MEDIUM,
        }
    }
}

/// A session the user asked from a project's composer: its page opens at once, standing in for
/// it until the daemon answers (#1579).
#[derive(Clone, Debug, PartialEq)]
pub struct Starting {
    pub project: String,
    pub place: Place,
    pub message: String,
    pub pictures: Vec<Arc<gpui_kit::Image>>,
    /// The machine whose project it is (`None`: this one).
    pub machine: Option<String>,
    /// The stand-in's id, as [`Shell::stand_in`] gave it and the start carries it.
    pub id: String,
}

/// The stand-in's id prefix: no agent of the daemon has it.
pub const STARTING: &str = "starting:";

/// The toast of a session the daemon did not start.
pub const NOT_STARTED: &str = "The session did not start";

/// The top bar while the window cannot reach Flottille: the one place that says so, for every
/// page, whose conversation may be behind until the link caught up again (#2103).
pub const RECONNECTING: &str = "reconnecting… what is shown may be behind";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selection {
    Project(String),
    Session(String),
    /// A bot's page, its conversation (`docs/bots.md`).
    Bot(String),
    /// All the sessions of a bot, in the panel over its page (#2689).
    BotSessions(String),
    Settings,
    /// A project's own settings.
    ProjectSettings(String),
    /// The services of the machine.
    Services,
    /// What is new since the version last run: a dialog over the page, never a page of its own
    /// nor a place of the history (#1575).
    WhatsNew,
}

/// The links an agent shares in a row: the toast that says them is named by the agent and the
/// row's number, so that the next row is a toast of its own.
#[derive(Default)]
struct Sharing {
    row: u64,
    links: Vec<LinkShown>,
}

impl Sharing {
    /// The row ends: the next link starts another, and another toast.
    fn end(&mut self) {
        self.row += 1;
        self.links.clear();
    }
}

/// How a window starts again from the binary that replaced its own, given the page it shows
/// (`Shell::page_name`): false when there is no other file to start from.
pub type Reexec = Arc<dyn Fn(Option<String>) -> bool + Send + Sync>;

pub struct Shell {
    /// How many times it was rendered: a scenario counts what a face that lives costs.
    renders: usize,
    /// Where the window writes its log (`window_log.rs`): its links say their connections there.
    log: crate::window_log::Log,
    /// What the bell link of each other machine heard there, the number of its last event: a
    /// page of that machine whose follow stays behind it starts again (#2143).
    heard_there: HashMap<String, Arc<Seen>>,
    /// What the window tells the daemon of itself: focused or not, and the session it shows.
    presence: crate::presence::Presence,
    /// Whether this machine's events are followed: until then what rings here would not be drawn, and
    /// the daemon is not told that the window is focused.
    following: bool,
    seen: Arc<Seen>,
    /// What "Restart Flottille" runs, off the UI's thread: `flottille daemon stop`, after which
    /// the link starts Flottille again.
    restart: Arc<dyn Fn() + Send + Sync>,
    /// This window's own build, and how it starts again from the binary that replaced it: once
    /// the daemon says another build, the window becomes that one, on the page it shows.
    build: Option<(String, Reexec)>,
    /// Set once the window asked to start again: it asks once.
    reexecuted: bool,
    /// This machine's update held back while a dialog is open (`dialogs`), and when it was last
    /// taken: one whose connection was lost is taken again, at most every `HOLD_AGAIN`.
    update_hold: Option<(crate::actions::UpdateHold, std::time::Instant)>,
    /// How that hold reaches the daemon: connecting only, never starting one (`Build::hold`);
    /// `local` when the binary gave none (a test's connection connects only).
    hold_connect: Option<Connect>,
    /// The page to open once the daemon's first read is in: the one shown before a re-exec.
    reopen: Option<(Selection, Option<usize>)>,
    /// The Version section of Settings, General.
    version: Entity<crate::version::VersionSection>,
    snapshot: Snapshot,
    layout: Layout,
    selected: Option<Selection>,
    /// The pages shown in this window, for the mouse's back and forward buttons.
    history: History,
    /// Held by the window's root when nothing inside has the focus (a click anywhere gives it),
    /// so that Alt+Left and Alt+Right reach the root: a key goes to the focused element's path.
    focus: FocusHandle,
    top: Entity<TopBar>,
    sidebar: Entity<Sidebar>,
    main: Entity<MainArea>,
    /// How far the list is closed to its faces, which each of its parts reads.
    slide: Entity<Slide>,
    /// The user closed it, whatever room the window has: what the daemon keeps.
    list_closed: bool,
    /// The results of the user's actions, at the bottom right, above everything.
    toasts: Entity<ToastStack>,
    /// The dialog of an agent's request to write a connection, opened from its card.
    connection_request: Entity<ConnectionRequest>,
    /// The host of the dialogs, drawn over whatever page is shown.
    modals: Entity<Modals>,
    /// The requests for a vault entry whose answer was sent, by machine (`None`: this one) and
    /// number there: their buttons wait for that machine's answer.
    dismissing: HashSet<(Option<String>, u64)>,
    projects: HashMap<String, Entity<ProjectNode>>,
    /// The projects' rows in a machine's section, by project then machine, while the projects are
    /// shown by machine.
    machine_projects: HashMap<(String, String), Entity<ProjectNode>>,
    /// The rows of this machine's projects with no settings file, by name (and by this machine's
    /// section when the projects are shown by machine): never in `projects` nor `machine_projects`,
    /// which are the projects' of any machine, so that one never takes the other's place.
    gone: HashMap<GoneKey, Entity<ProjectNode>>,
    /// The machines' sections, by name.
    sections: HashMap<String, Entity<MachineNode>>,
    /// The user's choice (`window.get`): the projects are shown by machine.
    by_machine: bool,
    /// Each shared project's machine the user chose its sessions start on, by the project's name:
    /// this machine by its name (`window.get`, #1266).
    starts: HashMap<String, String>,
    /// Each bot's rail, by the bot's id: whether it is open (`window.get`, #2124); open when left
    /// unsaid.
    rails: HashMap<String, bool>,
    /// Whether each section of each bot's rail is unfolded, by the bot's id and the section's name;
    /// one that is not in it is (#2251).
    rail_sections: HashMap<(String, String), bool>,
    /// The questions that wait whose card the user folded, by the agent that asks and the ask's
    /// number (`window.get`, #2329).
    folded_asks: HashSet<(String, u64)>,
    /// The rows this machine hides (`project.hidden`, #1526): the user's view of this machine
    /// alone, which hides a project from the sidebar and the pickers and nothing else, in the
    /// order they were hidden.
    hidden: Vec<String>,
    /// The bots this machine hides, by their ids (`bot.hidden`, #2101), as the projects.
    hidden_bots: Vec<String>,
    /// How many hides and shows of a bot wait for their answer: the daemon's list an answer
    /// carries is taken once none does, or an older answer would undo a newer hide.
    bot_hides_pending: usize,
    /// The same for the projects.
    project_hides_pending: usize,
    /// "Show its work" of each bot as the user just chose it, by the bot's id, until a read says
    /// it: an older read never undoes it (#2517).
    work_chosen: HashMap<String, Chosen>,
    /// How many times the user showed or hid a project or a bot: a read of `hidden` asked before
    /// the last one may answer after it, with the list as it was.
    hidden_serial: u64,
    /// They are shown by machine now: the choice, and another machine to group by.
    grouped: bool,
    /// The "Ended" group at the bottom of the tree, made when a session first ends.
    ended: Option<Entity<EndedNode>>,
    /// What the daemon keeps of what the sidebar has folded: read once at opening, which makes
    /// the nodes as they were left, then what was last written. `None` until it is read: nothing
    /// is written before, which would replace it with the defaults.
    kept: Folds,
    kept_read: bool,
    /// What was last asked of the daemon to keep and it did not answer yet (or refused): the same
    /// state is not asked twice.
    kept_asked: Option<Folds>,
    /// How many writes of the sidebar's state in a row the daemon did not take, and the wait that
    /// ends with the next try.
    kept_failures: u32,
    kept_retry: Option<Task<()>>,
    /// The user's order and groups of projects: one key of the daemon's window state, apart from
    /// the sidebar's folds, written only when the user arranges (`arranged`), so that a window
    /// that only folds a project never writes over what another made. This is what the daemon
    /// held when it last said so (as the window opened, then with each change it kept).
    arrangement_kept: Arrangement,
    /// What the user did that the daemon has not kept yet, and whether it was asked: the daemon
    /// applies each to the arrangement it holds, which another window may have changed since this
    /// one read it. One is asked at a time, the oldest, and the next once it is answered.
    arrangement_queue: VecDeque<(Change, bool)>,
    /// How many asks in a row the daemon did not take, and the wait that ends with the next try.
    arrangement_failures: u32,
    arrangement_retry: Option<Task<()>>,
    arrangement_waiting: bool,
    /// The sessions the daemon kept a draft of when the window opened: their rows say it before
    /// their pages are opened.
    listed_drafts: HashSet<String>,
    /// What the composers hold went to the daemon already (the window closes once).
    closed: bool,
    sessions: HashMap<String, Entity<SessionRow>>,
    /// The pull request of each workspace (its machine, `None` for this one, its project and
    /// name) as a project page last read it: a session's row says it on its second line. The
    /// sidebar asks the forge for none of them.
    pulls: HashMap<(Option<String>, String, String), PullRequest>,
    /// The notifications the window has asked the daemon to mark read: it asks once for each,
    /// whatever the answer takes.
    marked: HashSet<u64>,
    /// What is new in each session since it was last opened, the last of it in words: an agent
    /// said something, reported, was woken, or changed a ticket or a pull request. A session's
    /// row says it with one dot, unless a state mark takes its place; they live as long as the
    /// window.
    news: HashMap<String, String>,
    /// The links each agent shared in a row, while the toast that says them is on screen: the
    /// toast counts them, and the agent's next words start a new row.
    sharing: HashMap<String, Sharing>,
    /// Each project's composer and new workspace form, made when its page first opens: a draft,
    /// a send and a name asked belong to their project.
    forms: HashMap<String, Forms>,
    actions: Actions,
    /// The open page's project and its work when its details were last asked for: they are asked
    /// again only when that work changed.
    details_of: Option<(String, Work)>,
    details_asked: usize,
    /// What a session page needs to follow its session.
    follow: Follow,
    /// The open session's page; it follows its session while it is open.
    session_page: Option<Entity<SessionPage>>,
    /// The page of the bot that launched it, under it (`shell/over.rs`).
    under_page: Option<Entity<SessionPage>>,
    /// The page of who asks something for the piece of a project's work open: its card is there.
    asker: Option<Entity<SessionPage>>,
    /// What had the focus as the session opened over it: it has it again once the panel closes.
    panel_from: Option<FocusHandle>,
    /// What tells the daemon that the bot's page is in front too, once one was under a session.
    under_presence: Option<crate::presence::Presence>,
    /// The agent the user chooses in the open session's page, for the history.
    _chose: Option<Subscription>,
    /// Each session's composer, made when its page first opens: a draft and a send belong to
    /// their session.
    replies: HashMap<String, Entity<Reply>>,
    /// Each session's dock of the asks that wait, kept like its composer: what the user chose
    /// and wrote on a card stays when the page is left and opened again.
    docks: HashMap<String, Entity<crate::ask_dock::AskDock>>,
    /// Each composer's changes, which the session's row says as a pencil while it is left.
    _drafts: Vec<Subscription>,
    /// The providers as the daemon last listed them, and the number of that read.
    providers: Providers,
    providers_read: u64,
    /// What the last session started from a composer started on, for this run of the window:
    /// a composer with no project default starts there.
    last_pick: Option<Pick>,
    settings: Entity<SettingsPage>,
    /// The services page, one for the window's life.
    services: Entity<crate::services::ServicesPage>,
    /// What's new, one dialog for the window's life: it follows the daemon while closed too.
    whats_new: Entity<crate::whats_new::WhatsNew>,
    /// The editor of the user's rules, on the settings page.
    rules: Entity<RulesEditor>,
    /// The notice of the Auto judge Flottille picked was dismissed here, before the daemon says
    /// it was seen.
    judge_noticed: bool,
    /// The compactor Flottille picked has not been seen yet (`compaction.show`).
    compaction_picked: bool,
    /// The user saw the notice of the compactor picked.
    compaction_noticed: bool,
    /// The compactor's provider and model, as `compaction.show` last said them.
    compactor_shown: Option<(String, Option<String>)>,
    /// The last texts of the judge's and the compactor's notices, drawn while they fold away.
    notices: [Option<String>; 2],
    /// The number of the latest request about the appearance (see [`Shell::ask_appearance`]).
    appearance_asked: u64,
    /// Whether the texts the pages edit are to be read again when the link next reads the shell:
    /// an edit made elsewhere while the link did not listen is no event of its.
    texts_due: bool,
    /// The open project's settings page; made again for another project.
    project_settings: Option<Entity<ProjectSettingsPage>>,
    /// Where a project's settings were asked to open at while their page could not be made yet
    /// (the project not read yet): given to the page once it is (#2036).
    reveal_asked: Option<(String, crate::project_settings::Reveal)>,
    /// The form that adds a project, one for the window's life.
    add_project: Entity<AddProject>,
    /// The dialog that starts a session.
    new_session: Entity<crate::new_session::NewSession>,
    /// The dialog that renames a session.
    rename: Entity<RenameSession>,
    /// The dialog that asks the values of a task's parameters before it runs.
    run_params: Entity<crate::run_params::RunParams>,
    /// The dialog that makes a group of projects.
    group_form: Entity<GroupName>,
    /// The bots of the list, the dialog that makes a bot, a bot's settings and its notebook.
    bots_section: Entity<crate::bots::BotsSection>,
    new_bot: Entity<crate::bots::NewBot>,
    bot_settings: Entity<crate::bots::BotSettings>,
    bot_notebook: Entity<crate::bots::BotNotebook>,
    bot_memory: Entity<crate::bots::BotMemory>,
    bot_done: Entity<crate::done::BotDone>,
    /// Each bot's state, as its page reads it, and its picture once read.
    bot_statuses: HashMap<String, Entity<Status>>,
    bot_pictures: HashMap<String, Arc<gpui_kit::Image>>,
    /// The ⋯ menu of each bot's page, and the menu of its row, each with the count of routines
    /// it says: a new count builds it again.
    bot_menus: HashMap<String, ((usize, bool), Entity<gpui_design_system::Menu>)>,
    bot_row_menus: HashMap<String, ((usize, bool), Entity<gpui_design_system::Menu>)>,
    /// The sessions each bot launched, as its page lists them.
    bot_sessions: HashMap<String, Entity<crate::bots::BotSessions>>,
    /// All the sessions of the bot whose list was opened last: one led back to is as it was left.
    all_sessions: Option<Entity<crate::bots::all_sessions::AllSessions>>,
    /// The sessions of other machines one opened that no list of theirs says any more, by machine.
    wanted_there: HashMap<String, std::collections::BTreeSet<String>>,
    /// The projects of each bot's routines, as its machine listed them: their count is its
    /// menus' (#2042).
    bot_routines: HashMap<String, Vec<String>>,
    /// Each bot's status as its row and its page's header mark it, and their two icons.
    bot_marks: HashMap<String, BotMarks>,
    /// Each removal asked, by the bot's id: what opens after it, taken as it was asked, so that a
    /// read of the bots in between does not change it.
    bot_removals: HashMap<String, Option<Selection>>,
    /// Whether the default bot was opened, as the window opens: once.
    default_bot_opened: bool,
    /// The bots whose picture, or role, was asked for.
    bots_asked: HashSet<String>,
    /// The role of each bot of another machine, which its light list leaves out, read there: the
    /// switcher finds the bot by it.
    bot_roles: HashMap<String, String>,
    /// Where the bots of other machines work, which no list says: `None` for every project.
    bot_scopes: HashMap<String, Option<Vec<String>>>,
    /// The bot just made, opened once the list has it.
    bot_to_open: Option<String>,
    /// The session of a routine's run and the routine's name, its toast clicked before the session
    /// was read: its result opens with the read that has it.
    run_to_open: Option<(String, String)>,
    /// The bot whose page is to bring its first card that waits in sight, once it is there.
    seeking: Option<String>,
    /// The user's order and groups of projects.
    arrangement: Arrangement,
    /// The quick switcher (Ctrl K): bots, sessions, projects, settings and actions found by what is
    /// typed.
    switcher: Entity<Switcher>,
    /// What the window knows of the parts of Flottille it draws in its places.
    extensions: Entity<Registry>,
    /// The user's machines, read from this machine whichever one is shown.
    remote: crate::machines::Remote,
    machines: Entity<MachinesSection>,
    /// Who works on each of them.
    pub(crate) fleet: Entity<crate::fleet::FleetNow>,
    /// What every machine's Settings shares.
    shared: Shared,
    /// This machine's daemon, and where every connection's updates go.
    local: Connect,
    sender: UnboundedSender<Update>,
    /// The machine of the page shown, when it is not this one: what the pages' actions, its
    /// Settings and its providers are now ([`Pages`]). Nothing switches with it: every machine's
    /// connections stay open, and the list is this machine's (#1271).
    front: Option<String>,
    /// How this window signs what only the user's device may ask, when it was given its own: every
    /// machine's actions sign with it.
    sign: Option<crate::link::Sign>,
    /// The device key, read once for the window: it signs every request to another machine.
    key: Option<Arc<flottille_link::DeviceKey>>,
    /// What the pages of each machine not in front hold, kept as it was: brought back at once.
    sides: HashMap<Option<String>, Pages>,
    /// What was read of each other machine whose project pages were shown, kept current by its
    /// own link: a project's page there reads that machine's projects and sessions.
    copies: HashMap<String, Copied>,
    /// Each other machine's bell link and what it last read of that machine's notification
    /// centre: the window says what waits on every machine (#1280).
    bells: HashMap<String, Bell>,
    /// The device key read for the bells, while it is read.
    key_reading: Option<Task<()>>,
    /// Whether the device key could not be read for the bells, which was said once.
    key_failed: bool,
    /// Whether the device key could not be read for a page's link: not read again for it until
    /// the next news of the machines.
    key_refused: bool,
    /// The sessions that ended on each other machine, as it last answered (#1280).
    ended_there: HashMap<String, Vec<crate::model::Session>>,
    /// Why a machine's ended sessions are not listed, by machine: "Ended" says it once.
    unlisted: std::collections::BTreeMap<String, String>,
    /// The notifications of other machines asked to be marked read, once each.
    marked_there: HashSet<(String, u64)>,
    /// The notifications a toast alone says ([`crate::model::said_by_a_toast`]) which it said, until
    /// they are read.
    noticed: HashSet<(Option<String>, u64)>,
    /// Whether the user is in this window, where a toast is seen.
    active: bool,
    /// Whether nothing rings now, as the daemon last said it, or until it says it: a toast waits
    /// for its end.
    muted: bool,
    /// How many connections each other machine's bell links made, and how many reads of its
    /// ended sessions were started: what a test counts of what is asked there.
    asked_there: HashMap<String, (Arc<std::sync::atomic::AtomicUsize>, usize)>,
    /// The pages of the sessions last shown, the one shown and the one left before it on each
    /// machine, still following their session: coming back shows it at once.
    kept_pages: HashMap<String, Entity<SessionPage>>,
    /// The connections a page shows a launch of another machine through, by machine (`None`:
    /// this one), made the first time one is shown (#1537).
    reaches: HashMap<Option<String>, (Actions, Follow)>,
    /// Whether the machine of the page shown said anything since it was shown, and the wait past
    /// which its page says it does not answer.
    heard: bool,
    silent: Option<Task<()>>,
    /// The front machine's Settings, Features and connections were read once.
    pages_read: bool,
    /// What a page of another machine reads before anything of it was.
    nothing: Snapshot,
    /// The machine in front when the page was last shown, and the tab of its Settings then.
    selected_on: Option<(Option<String>, usize)>,
    /// While Settings or a project's settings are open as a modal, the page under it and its
    /// machine: closing the modal goes back to it as it was (#1145).
    behind: Option<(Option<String>, Option<Selection>)>,
    /// The reads of a machine (`None`: this one) that failed alone, said once each.
    not_read_said: HashSet<(Option<String>, String)>,
    /// The pages in the shell's fields are not those of the page shown: a machine's that is not
    /// in front, taking what it was answered ([`Shell::on_pages`]).
    aside: bool,
    /// The rows of other machines' sessions whose close was asked: gone from the list at once.
    closing: HashSet<String>,
    /// The daemon's last read as it gave it, before the sessions on other machines are added
    /// under their pilots.
    read: Option<Snapshot>,
    /// A project made for a new session and its machine: the dialog goes to it once it is read.
    awaited: Option<crate::new_session::On>,
    /// The machine chosen while its key is read.
    choosing: Option<Task<()>>,
    /// The machine whose answer is being taken (`None`: this one's): what it answered goes to its
    /// own pages, whichever machine's are shown.
    answering: Option<String>,
    /// The sessions started from another machine's project page, until that machine lists them:
    /// their rows, and so their pages, are there at once.
    started_there: Vec<(String, crate::machines::Listed)>,
    /// How many pages of a session being started were made: each stand-in has its own id.
    starts_made: u64,
    /// The session the daemon just started, until the list has it: its page stays meanwhile.
    just_started: Option<JustStarted>,
    /// The pages that stand in for the sessions asked and not started yet, oldest first: each is
    /// found again when the user comes back to it, and whichever machine's pages are in front
    /// when the daemon answers, the answer is its own.
    standing: Vec<Entity<SessionPage>>,
    /// The link's updates, until a task takes them.
    updates: Option<UnboundedReceiver<Update>>,
    _link: Task<()>,
    _clock: Task<()>,
    /// The day it is, counted since 1970, as the clock last looked.
    day: i64,
    /// What this window last told of the user (`client.presence`): whether it was focused, and
    /// when it last told an input, which is told again past `PRESENCE_EVERY` only.
    told_focus: Option<bool>,
    told_input: Option<std::time::Instant>,
}

pub fn now_ms() -> u64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    #[cfg(feature = "test-support")]
    let now = now + CLOCK_AHEAD_HERE.with(std::cell::Cell::get);
    now
}

#[cfg(feature = "test-support")]
thread_local! {
    static CLOCK_AHEAD_HERE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// For a scenario of the window: the clock the windows opened on this thread read runs `by` ahead
/// of the wall's, so that a time ago moves on without the scenario waiting for it. A thread of its
/// own, so that the scenarios that run beside it keep the wall's.
#[cfg(feature = "test-support")]
pub fn move_clock_on_this_thread(by: Duration) {
    CLOCK_AHEAD_HERE.with(|ahead| ahead.set(ahead.get() + by.as_millis() as u64));
}

impl Shell {
    /// The shell, its updates taken as the link sends them.
    pub fn new(
        connect: Connect,
        device: Option<crate::device::Device>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut shell = Self::new_polled_with(connect, device, window, cx);
        if let Some(mut updates) = shell.updates.take() {
            shell._link = cx.spawn_in(window, async move |this: WeakEntity<Shell>, cx| {
                while let Some(update) = updates.next().await {
                    if this
                        .update_in(cx, |shell, window, cx| shell.apply(update, window, cx))
                        .is_err()
                    {
                        break;
                    }
                }
            });
        }
        shell
    }

    /// The shell, its updates taken only by [`Shell::poll`]: on GPUI's test platform, another
    /// thread may not wake the UI's tasks.
    pub fn new_polled(connect: Connect, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_polled_with(connect, None, window, cx)
    }

    /// [`Shell::new_polled`], with the device key of this session's clients, which signs what
    /// the user does to the hub's list and each request to another machine.
    pub fn new_polled_with(
        connect: Connect,
        device: Option<crate::device::Device>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // For the desktop as for an accessibility client, which finds the window by it.
        window.set_window_title(crate::TITLE);
        let (sender, updates) = unbounded();
        // Every connection the window dials says it is this window's (`timings::dialling`).
        let connect = crate::timings::dialling(connect, crate::timings::window(cx));
        // Its links write what happens to their connections to the window's log (#2143), and each
        // connection the first refusal of each kind (#2508).
        let log = crate::window_log::of(cx);
        let connect = crate::window_log::dialling(connect, log.clone());
        let logged = link::Updates::from(sender.clone()).logging(log.clone());
        // The machines are this machine's to say, and so is the link: the window's list is this
        // machine's, whichever machine a page shows.
        let remote = crate::machines::Remote::spawn_logged(
            connect.clone(),
            device,
            sender.clone(),
            crate::window_log::of(cx),
        );
        let local = connect.clone();
        let seen = link::spawn_into(local.clone(), logged.clone());
        let follow = Follow {
            connect: local.clone(),
            updates: logged,
            opener: crate::open::system(),
            reveal: crate::open::system_reveal(),
            ghost: None,
            heard: Some(seen.clone()),
        };
        // What the window tells of itself goes to this machine's daemon, whichever machine is shown.
        let presence = crate::presence::Presence::spawn(local.clone());
        let actions = Actions::spawn(local.clone(), sender.clone());
        let this = cx.entity().downgrade();
        cx.set_global(crate::tunnels::Tunnels::new(this.clone()));
        cx.set_global(crate::shown_files::ShownFiles::new(
            local.clone(),
            this.clone(),
        ));
        let slide = cx.new(|_| Slide::default());
        let modals = cx.new(|_| Modals::new());
        {
            let (this, host) = (this.clone(), modals.downgrade());
            let panels = this.clone();
            let handle = window.window_handle();
            crate::dialogs::on_change(
                std::rc::Rc::new(move |change, cx| {
                    let open = crate::dialogs::any_open(cx);
                    let opened = change.open;
                    let Ok(page) = this.update(cx, |shell, _| {
                        shell.hold_update(open);
                        shell.place()
                    }) else {
                        return;
                    };
                    // One that went with its page: there is no closing of its own to give the
                    // focus back after.
                    if change.view.upgrade().is_none() {
                        return;
                    }
                    handle
                        .update(cx, |_, window, cx| {
                            // A dialog asked from a panel of the closed list takes its place.
                            if opened {
                                panels
                                    .update(cx, |shell, cx| shell.leave_panels(window, cx))
                                    .ok();
                            }
                            host.update(cx, |host, cx| host.changed(change, page, window, cx))
                        })
                        .ok();
                }),
                cx,
            );
        }
        let version = cx.new(|_| crate::version::VersionSection::new(this.clone()));
        let machines = {
            let (modals, remote) = (modals.clone(), remote.clone());
            cx.new(|cx| {
                let mut section = MachinesSection::new(modals, remote);
                section.fields(window, cx);
                section
            })
        };
        let removal = {
            let machines = machines.clone();
            cx.new(|cx| RemovalDialog::new(machines, cx))
        };
        let shared = Shared {
            modals: modals.clone(),
            machines: machines.clone(),
            version: version.clone(),
        };
        let (settings, rules) = settings_of(&this, None, &shared, window, cx);
        {
            let reading = settings.clone();
            cx.defer(move |cx| {
                let connections = reading.read(cx).connections().clone();
                connections.update(cx, |section, cx| section.read(cx));
            });
        }
        // The services are this machine's (`docs/services.md`), whichever is in front.
        let services = settings.read(cx).services().clone();
        let whats_new = {
            let this = this.clone();
            cx.new(|_| crate::whats_new::WhatsNew::new(this))
        };
        let update = cx.new(|cx| UpdateBar::new(version.clone(), whats_new.clone(), cx));
        let top = cx.new(|cx| TopBar::new(this.clone(), update, slide.clone(), cx));
        let sidebar = cx.new(|cx| Sidebar::new(this.clone(), top.clone(), slide.clone(), cx));
        let restart_ask = cx.new(|cx| RestartAsk::new(version.clone(), cx));
        modals.update(cx, |modals, cx| {
            modals.add_view(RESTART_DIALOG, &restart_ask, RestartAsk::is_open, cx);
            modals.add_view_back(
                crate::whats_new::DIALOG,
                &whats_new,
                crate::whats_new::WhatsNew::is_open,
                crate::whats_new::WhatsNew::before,
                cx,
            );
        });
        let settings_frame = crate::settings::frame::as_page(cx).then(|| {
            let settings = settings.clone();
            let frame = cx.new(|cx| crate::settings::frame::Frame::new(settings, window, cx));
            cx.subscribe(
                &frame,
                |shell, _, went: &crate::settings::frame::Went, _| {
                    shell.history.show_subject(went.0)
                },
            )
            .detach();
            frame
        });
        let main = {
            let (this, settings, services) = (this.clone(), settings.clone(), services.clone());
            cx.new(|cx| MainArea::new(this, settings, services, settings_frame, cx))
        };
        let toasts = cx.new(ToastStack::new);
        let connection_request = cx.new(|_| ConnectionRequest::new(this.clone().into()));
        let run_params = cx.new(|_| crate::run_params::RunParams::new());
        // The dialogs of the window, in the order they are first drawn: each is the kit's modal,
        // and opens through the host over whichever page is shown.
        modals.update(cx, |modals, cx| {
            modals.add_view(
                crate::extensions::connection_request::MODAL,
                &connection_request,
                ConnectionRequest::is_open,
                cx,
            );
            modals.add(
                crate::machines_page::CONNECT_MODAL,
                &machines,
                MachinesSection::connect_dialog,
                MachinesSection::connect_is_open,
                MachinesSection::connect_focus,
                cx,
            );
            modals.add(
                crate::machines_page::RENAME_MODAL,
                &machines,
                MachinesSection::rename_dialog,
                MachinesSection::rename_is_open,
                MachinesSection::rename_focus,
                cx,
            );
            modals.add(
                crate::machines_page::LOOK_MODAL,
                &machines,
                MachinesSection::look_dialog,
                MachinesSection::look_is_open,
                |_, _| None,
                cx,
            );
            modals.add(
                crate::settings::subjects::machines::LOOK_MODAL,
                &machines,
                crate::settings::subjects::machines::look_dialog,
                crate::settings::subjects::machines::look_is_open,
                MachinesSection::rename_focus,
                cx,
            );
            modals.add(
                crate::settings::subjects::machines::GUIDE_MODAL,
                &machines,
                crate::settings::subjects::machines::guide_dialog,
                crate::settings::subjects::machines::guide_is_open,
                |_, _| None,
                cx,
            );
            modals.add_view(
                crate::machines_page::REMOVAL_DIALOG,
                &removal,
                RemovalDialog::is_open,
                cx,
            );
            modals.add_view(
                crate::run_params::MODAL,
                &run_params,
                crate::run_params::RunParams::is_open,
                cx,
            );
        });
        let add_project = {
            let this = this.clone();
            cx.new(|cx| AddProject::new(this, window, cx))
        };
        let rename = {
            let this = this.clone();
            cx.new(|cx| RenameSession::new(this.into(), window, cx))
        };
        let group_form = {
            let this = this.clone();
            cx.new(|cx| GroupName::new(this, window, cx))
        };
        let bots_section =
            cx.new(|cx| crate::bots::BotsSection::new(this.clone(), slide.clone(), cx));
        // A page that says there is no bot says it for the list too.
        cx.observe(&main, |shell, main, cx| {
            let said = main.read(cx).says_no_bot();
            if shell.bots_section.read(cx).said_by_the_page() != said {
                shell
                    .bots_section
                    .update(cx, |section, cx| section.set_said_by_the_page(said, cx));
            }
        })
        .detach();
        // The dot of the machines, in the list.
        cx.observe(&machines, |shell, machines, cx| {
            let older = machines.read(cx).to_update();
            (shell.sidebar).update(cx, |sidebar, cx| sidebar.set_older(older, cx));
        })
        .detach();
        let new_bot = {
            let this = this.clone();
            cx.new(|cx| crate::bots::NewBot::new(this, window, cx))
        };
        let bot_settings = {
            let this = this.clone();
            cx.new(|cx| crate::bots::BotSettings::new(this, window, cx))
        };
        let new_session = cx.new(|_| crate::new_session::NewSession::default());
        let focus = cx.focus_handle();
        modals.update(cx, |modals, _| {
            modals.fallback(focus.clone(), window.window_handle())
        });
        let switcher = {
            let this = this.clone();
            cx.new(|cx| Switcher::new(this, window, cx))
        };
        let bot_notebook = cx.new(|_| crate::bots::BotNotebook::new());
        let bot_memory = cx.new(|_| crate::bots::BotMemory::new());
        let bot_done = cx.new(|_| crate::done::BotDone::default());
        modals.update(cx, |modals, cx| {
            modals.add_view(
                crate::new_session::NEW_SESSION,
                &new_session,
                crate::new_session::NewSession::is_open,
                cx,
            );
            modals.add_view("add-project-modal", &add_project, AddProject::is_open, cx);
            modals.add_view(crate::rename::RENAME, &rename, RenameSession::is_open, cx);
            modals.add_view(
                crate::group_name::GROUP_NAME,
                &group_form,
                GroupName::is_open,
                cx,
            );
            modals.add_view("new-bot-dialog", &new_bot, crate::bots::NewBot::is_open, cx);
            modals.add_view(
                "bot-settings",
                &bot_settings,
                crate::bots::BotSettings::is_shown,
                cx,
            );
            modals.add_view(
                "bot-notebook",
                &bot_notebook,
                crate::bots::BotNotebook::is_open,
                cx,
            );
            modals.add_view(
                "bot-memory",
                &bot_memory,
                crate::bots::BotMemory::is_open,
                cx,
            );
            modals.add_view("bot-done", &bot_done, crate::done::BotDone::is_open, cx);
            modals.add_view(switcher::SWITCHER, &switcher, Switcher::is_open, cx);
        });
        let extensions = cx.new(|_| Registry::new(this.clone().into()));
        let reading = extensions.clone();
        cx.defer(move |cx| reading.update(cx, |registry, cx| registry.read(cx)));
        // What they list shows in many places: each is drawn again, and the page open is shown
        // as it is now.
        cx.observe_in(&extensions, window, |this, _, window, cx| {
            this.extensions_moved(window, cx)
        })
        .detach();
        let _clock = cx.spawn_in(window, async move |this: WeakEntity<Shell>, cx| {
            loop {
                cx.background_executor().timer(CLOCK).await;
                let ticked = this.update_in(cx, |shell, window, cx| shell.tick(window, cx));
                if ticked.is_err() {
                    break;
                }
            }
        });
        cx.observe_window_bounds(window, |this, window, cx| this.relayout(false, window, cx))
            .detach();
        // The daemon sends the desktop a notification only while nobody looks, and tells the
        // phone only while the user is away (`client.presence`): both are told when the window
        // gains or loses the focus.
        crate::text_scope::begin(window, cx);
        cx.observe_window_activation(window, |this, window, cx| {
            this.active = window.is_window_active();
            this.tell_notices(cx);
            // The quiet hours end with no word of the daemon's.
            if this.active && this.muted {
                this.actions.send(Command::NotificationSettingsRead);
            }
            this.tell_window_presence(window);
            this.tell_presence(window.is_window_active(), false)
        })
        .detach();
        // Hidden, it reads what an event says alone, and the rest once it is shown again.
        cx.observe_window_visibility(window, |this, visibility, _, _| {
            let hidden = !visibility.is_visible();
            this.seen.set_hidden(hidden);
            for copy in this.copies.values() {
                copy.seen.set_hidden(hidden);
            }
        })
        .detach();
        presence.tell(crate::presence::State {
            focused: false,
            session: None,
        });
        let mut shell = Self {
            renders: 0,
            presence,
            following: false,
            seen,
            restart: Arc::new(|| {
                restart_flottille(Err(std::io::Error::other(
                    "the window was given no program",
                )))
            }),
            build: None,
            reexecuted: false,
            update_hold: None,
            hold_connect: None,
            reopen: None,
            version,
            snapshot: Snapshot::default(),
            layout: Layout::Wide,
            selected: None,
            history: History::default(),
            focus,
            top,
            sidebar,
            main,
            slide,
            list_closed: false,
            toasts,
            connection_request,
            modals,
            dismissing: HashSet::new(),
            projects: HashMap::new(),
            machine_projects: HashMap::new(),
            gone: HashMap::new(),
            sections: HashMap::new(),
            by_machine: false,
            starts: HashMap::new(),
            rails: HashMap::new(),
            rail_sections: HashMap::new(),
            folded_asks: HashSet::new(),
            hidden: Vec::new(),
            hidden_bots: Vec::new(),
            bot_hides_pending: 0,
            project_hides_pending: 0,
            work_chosen: HashMap::new(),
            hidden_serial: 0,
            grouped: false,
            ended: None,
            kept: Folds::default(),
            kept_read: false,
            kept_asked: None,
            kept_failures: 0,
            kept_retry: None,
            arrangement_kept: Arrangement::default(),
            arrangement_queue: VecDeque::new(),
            arrangement_failures: 0,
            arrangement_retry: None,
            arrangement_waiting: false,
            listed_drafts: HashSet::new(),
            closed: false,
            sessions: HashMap::new(),
            pulls: HashMap::new(),
            marked: HashSet::new(),
            news: HashMap::new(),
            sharing: HashMap::new(),
            forms: HashMap::new(),
            actions,
            details_of: None,
            details_asked: 0,
            follow,
            log,
            heard_there: HashMap::new(),
            session_page: None,
            under_page: None,
            asker: None,
            panel_from: None,
            under_presence: None,
            _chose: None,
            replies: HashMap::new(),
            docks: HashMap::new(),
            // Whatever way the program ends (the window closed, the desktop's quit, a signal),
            // what the composers hold is with the daemon first.
            _drafts: vec![cx.on_app_quit(|shell, cx| {
                shell.closing(cx);
                async {}
            })],
            providers: Providers::default(),
            providers_read: 0,
            last_pick: None,
            settings,
            services,
            whats_new,
            rules,
            judge_noticed: false,
            compaction_picked: false,
            compaction_noticed: false,
            compactor_shown: None,
            notices: [None, None],
            appearance_asked: 0,
            texts_due: true,
            project_settings: None,
            reveal_asked: None,
            add_project,
            new_session,
            rename,
            run_params,
            group_form,
            bots_section,
            new_bot,
            bot_settings,
            bot_notebook,
            bot_memory,
            bot_done,
            bot_statuses: HashMap::new(),
            bot_pictures: HashMap::new(),
            bot_menus: HashMap::new(),
            bot_row_menus: HashMap::new(),
            bot_sessions: HashMap::new(),
            all_sessions: None,
            wanted_there: HashMap::new(),
            bot_routines: HashMap::new(),
            bot_marks: HashMap::new(),
            bot_removals: HashMap::new(),
            default_bot_opened: false,
            bots_asked: HashSet::new(),
            bot_roles: HashMap::new(),
            bot_scopes: HashMap::new(),
            bot_to_open: None,
            run_to_open: None,
            seeking: None,
            arrangement: Arrangement::default(),
            switcher,
            extensions,
            remote,
            machines,
            fleet: cx.new(|_| crate::fleet::FleetNow::default()),
            shared,
            local,
            sender,
            front: None,
            sign: None,
            key: None,
            sides: HashMap::new(),
            copies: HashMap::new(),
            bells: HashMap::new(),
            key_reading: None,
            key_failed: false,
            key_refused: false,
            ended_there: HashMap::new(),
            unlisted: std::collections::BTreeMap::new(),
            marked_there: HashSet::new(),
            noticed: HashSet::new(),
            active: window.is_window_active(),
            muted: true,
            asked_there: HashMap::new(),
            kept_pages: HashMap::new(),
            reaches: HashMap::new(),
            heard: true,
            silent: None,
            pages_read: true,
            nothing: Snapshot::default(),
            selected_on: None,
            behind: None,
            not_read_said: HashSet::new(),
            aside: false,
            closing: HashSet::new(),
            read: None,
            awaited: None,
            choosing: None,
            answering: None,
            started_there: Vec::new(),
            starts_made: 0,
            just_started: None,
            standing: Vec::new(),
            updates: Some(updates),
            _link: Task::ready(()),
            _clock,
            day: crate::message_times::day(now_ms()),
            told_focus: None,
            told_input: None,
        };
        shell.relayout(true, window, cx);
        // The colours the user chose, kept by the daemon for every window.
        shell.ask_appearance(None);
        // Given once the window is built: a root built after would take it back.
        cx.defer_in(window, |this, window, cx| window.focus(&this.focus, cx));
        shell
    }

    /// Whether `selection` is shown as a modal over the page: a project's settings, and Settings
    /// while they are no page of their own (`settings/frame.rs`).
    fn is_modal(&self, selection: &Selection, cx: &App) -> bool {
        match selection {
            Selection::Settings => self.main.read(cx).settings_frame().is_none(),
            Selection::ProjectSettings(_) => true,
            _ => false,
        }
    }

    /// Whether what is shown is a modal over the page.
    fn shows_modal(&self, cx: &App) -> bool {
        self.selected
            .as_ref()
            .is_some_and(|selection| self.is_modal(selection, cx))
    }

    /// The quick switcher.
    pub fn switcher(&self) -> &Entity<Switcher> {
        &self.switcher
    }

    /// What the window knows of the parts of Flottille it draws in its places.
    pub fn extensions(&self) -> &Entity<Registry> {
        &self.extensions
    }

    /// What the registry lists changed: the pages that draw it are drawn again, and the page open
    /// is shown as it is now.
    fn extensions_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.update(cx, |_, cx| cx.notify());
        if let Some(page) = self.project_settings.clone() {
            page.update(cx, |_, cx| cx.notify());
        }
        if let Some(selection) = self.selected.clone() {
            let page = self.page_of(&selection, cx);
            if self.main.read(cx).page() != &page {
                self.show_page(page, window, cx);
            }
        }
    }

    /// The window's own focus: what has it when nothing else does.
    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// Opens or closes the quick switcher: Ctrl K, or a click on the top bar's search. An open
    /// dialog or list (Add a project, a confirmation, a menu) keeps the keys: it is left first.
    pub fn toggle_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.switcher.read(cx).is_open() && keys_held(cx) {
            return;
        }
        self.switcher
            .update(cx, |switcher, cx| switcher.toggle(window, cx));
    }

    /// What the window shows now, as the daemon last gave it.
    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    pub fn seen(&self) -> &Arc<Seen> {
        &self.seen
    }

    /// The visit the history is at: the page shown, unless one is on its way.
    pub fn visit_shown(&self) -> Option<&crate::history::Visit> {
        self.history.current()
    }

    /// How many dialogs the window holds, open or not: each machine's Settings has its own.
    /// How many times the window's host drew the dialog `id` ([`Modals::draws`]).
    pub fn dialog_draws(&self, id: &str, cx: &App) -> usize {
        self.shared.modals.read(cx).draws(id)
    }

    pub fn dialogs_held(&self, cx: &App) -> usize {
        self.shared.modals.read(cx).held()
    }

    pub fn layout(&self) -> Layout {
        self.layout
    }

    pub fn selected(&self) -> Option<&Selection> {
        self.selected.as_ref()
    }

    pub fn top(&self) -> &Entity<TopBar> {
        &self.top
    }

    pub fn main(&self) -> &Entity<MainArea> {
        &self.main
    }

    pub fn sidebar(&self) -> &Entity<Sidebar> {
        &self.sidebar
    }

    /// The vault's section, whichever page is shown: its form is a dialog over that page.
    pub fn vault(&self, cx: &gpui_kit::App) -> Entity<VaultSection> {
        self.settings.read(cx).vault().clone()
    }

    /// The vault's section of `machine` (`None`: this one), in front or aside: none of a machine
    /// the window holds no pages of.
    pub fn vault_on(
        &self,
        machine: Option<&str>,
        cx: &gpui_kit::App,
    ) -> Option<Entity<VaultSection>> {
        self.settings_on(&machine.map(str::to_owned))
            .map(|page| page.read(cx).vault().clone())
    }

    /// The connections' section, whichever page is shown: its form and its review are dialogs
    /// over that page.
    pub fn connections(&self, cx: &gpui_kit::App) -> Entity<ConnectionsSection> {
        self.settings.read(cx).connections().clone()
    }

    /// The dialogs open over the page, the first opened first and the one on top last, by the
    /// id of their modal.
    pub fn modal_stack(&self, cx: &gpui_kit::App) -> Vec<&'static str> {
        self.modals.read(cx).stack(cx)
    }

    /// The window's toasts, at its bottom right.
    pub fn toasts(&self) -> &Entity<ToastStack> {
        &self.toasts
    }

    /// How far the list at the left is closed to its faces.
    pub fn slide(&self) -> &Entity<Slide> {
        &self.slide
    }

    pub fn project(&self, name: &str) -> Option<&Entity<ProjectNode>> {
        self.projects.get(name)
    }

    /// The name of this machine among the user's, once its daemon said it.
    pub fn this_machine(&self, cx: &App) -> Option<String> {
        self.machines.read(cx).machines()?.this.clone()
    }

    pub fn session(&self, id: &str) -> Option<&Entity<SessionRow>> {
        self.sessions.get(id)
    }

    /// The row of the project `name` in the section of `machine`, while the projects are shown by
    /// machine.
    pub fn project_on(&self, name: &str, machine: &str) -> Option<&Entity<ProjectNode>> {
        self.machine_projects
            .get(&(name.to_owned(), machine.to_owned()))
    }

    /// The section of `machine`, while the projects are shown by machine.
    pub fn section(&self, machine: &str) -> Option<&Entity<MachineNode>> {
        self.sections.get(machine)
    }

    /// The "Ended" group at the bottom of the tree, once a session ended.
    pub fn ended(&self) -> Option<&Entity<EndedNode>> {
        self.ended.as_ref()
    }

    fn relayout(&mut self, first: bool, window: &mut Window, cx: &mut Context<Self>) {
        let width = window.viewport_size().width;
        let layout = Layout::of(width);
        let closes = f32::from(width) < CLOSES;
        if self.slide.read(cx).can_open() == closes {
            self.leave_panels(window, cx);
        }
        self.slide
            .update(cx, |slide, cx| slide.fit(closes, layout.side(), first, cx));
        self.page_follows(window, cx);
        if layout == self.layout && !first {
            return;
        }
        self.layout = layout;
        self.main.update(cx, |main, cx| main.set_layout(layout, cx));
        cx.notify();
    }

    /// The page knows the width of its sheet, once the list is where it goes.
    pub(super) fn page_follows(&mut self, window: &Window, cx: &mut Context<Self>) {
        let beside = self.slide.read(cx).rests_at() + design::sheet::GAP;
        let width = window.viewport_size().width - beside;
        self.main.update(cx, |main, cx| main.set_width(width, cx));
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(timings) = crate::timings::of(cx) {
            timings.frames();
        }
        let now = now_ms();
        let day = crate::message_times::day(now);
        if std::mem::replace(&mut self.day, day) != day {
            self.new_day(window, cx);
        }
        for row in self.sessions.values() {
            if row.read(cx).ago_changes(now) {
                row.update(cx, |row, cx| row.tick(now, cx));
            }
        }
        if let Some(page) = self.main.read(cx).project_page().cloned() {
            crate::project::ProjectPage::tick(&page, now, cx);
        }
        if let Some(done) = self.bot_done.read(cx).tab() {
            done.update(cx, |done, cx| done.tick(now, cx));
        }
        for page in self.open_pages().cloned().collect::<Vec<_>>() {
            let conversation = page.read(cx).conversation().clone();
            let listens = page.read(cx).bot_listen_list().clone();
            let tasks = page.read(cx).bot_task_list().clone();
            let coming = page.read(cx).coming().clone();
            coming.update(cx, |list, cx| list.tick(now, cx));
            conversation.update(cx, |view, cx| view.tick(now, cx));
            tasks.update(cx, |list, cx| list.tick(now, cx));
            listens.update(cx, |list, cx| list.tick(now, cx));
        }
        if let Some(page) = self.project_settings.clone() {
            // The project's file is the user's to edit by hand too.
            let project = page.read(cx).name().to_owned();
            self.actions.send(Command::Commands {
                project: project.clone(),
            });
            self.actions.send(Command::Skills {
                project: project.clone(),
            });
            self.actions.send(Command::Tasks {
                project: project.clone(),
            });
            self.actions.send(Command::Setup { project });
        }
    }

    /// Another day began: what waits for a usage limit's reset says it again, tomorrow's being
    /// today's. Nothing is read, and nothing drawn when nothing waits.
    fn new_day(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut snapshot = self.snapshot.clone();
        snapshot.gather_limits(&crate::limit_bar::clock_now());
        if snapshot != self.snapshot {
            self.show(snapshot, window, cx);
        }
        // When each bot last spoke is said by its day once it is over.
        self.bots_section.update(cx, |_, cx| cx.notify());
        // A bot that waits alone says it on its row, which no field of the snapshot holds.
        if self.snapshot.bots.iter().any(|bot| bot.quota.is_some()) {
            self.mark_bots(cx);
        }
        for page in self.open_pages().cloned().collect::<Vec<_>>() {
            page.update(cx, |page, cx| page.new_day(cx));
        }
    }
}

/// The sheet the page is on: a gap between it and the edges of the window, its corners round, a line
/// round it. What the page draws to its very corners is under a band of the window's ground, cut to
/// the sheet, rather than in a rounded clip: GPUI Fast copies all a rounded clip holds into a scene
/// of its own on each frame.
fn on_sheet(page: Entity<MainArea>, p: &Palette) -> impl IntoElement {
    use design::sheet::{CORNER, GAP, GROUND_CORNER, LINE, LINE_CORNER};
    div()
        .id("sheet")
        .absolute()
        .top(GAP - LINE)
        .right(GAP - LINE)
        .bottom(GAP - LINE)
        .left(-LINE)
        .overflow_hidden()
        .child(
            div()
                .absolute()
                .inset(LINE)
                .rounded(CORNER)
                .bg(p.bg)
                .child(page),
        )
        .child(
            div()
                .absolute()
                .inset(LINE - GAP)
                .rounded(GROUND_CORNER)
                .border(GAP)
                .border_color(p.side),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(LINE_CORNER)
                .border(LINE)
                .border_color(p.line),
        )
        .test_support()
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        crate::timings::built::<Self>(cx);
        let _frame = crate::timings::frame("shell", cx);
        // A hold whose connection was lost while its dialog stays open is taken again.
        self.hold_update(crate::dialogs::any_open(cx));
        // A notice keeps its last text while it folds away.
        let (judge_notice, compaction_notice) = (self.judge_notice(), self.compaction_notice());
        for (at, text) in [&judge_notice, &compaction_notice].into_iter().enumerate() {
            if let Some(text) = text {
                self.notices[at] = Some(text.clone());
            }
        }
        let notices = self.notices.clone();
        let (judge_notice, compaction_notice) =
            (judge_notice.is_some(), compaction_notice.is_some());
        let p = palette(cx);
        let body = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .relative()
            .flex()
            // The list has a width of its own, which moves as it closes.
            .child(div().flex_none().h_full().child(self.sidebar.clone()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .relative()
                    .child(on_sheet(self.main.clone(), &p)),
            );
        div()
            .id("shell")
            .track_focus(&self.focus)
            // Wherever a text selection ends (`text_scope.rs`).
            .capture_any_mouse_up(|_, _, cx| crate::text_scope::release(cx))
            // Any input, wherever it goes: the user is at this window.
            .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                this.tell_presence(window.is_window_active(), true);
                let page = this.place();
                this.modals
                    .update(cx, |modals, cx| modals.note(page, window, cx));
            }))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                // An Edit that waits is forgotten before Settings, which holds it, closes; a
                // dialog open over them closes all the same.
                if event.keystroke.key == "escape"
                    && event.keystroke.modifiers == Modifiers::default()
                    && crate::opening::forget_edit(cx)
                    && !crate::dialogs::any_open(cx)
                {
                    cx.stop_propagation();
                }
                this.tell_presence(window.is_window_active(), true);
                let page = this.place();
                this.modals
                    .update(cx, |modals, cx| modals.note(page, window, cx));
            }))
            // A block that keeps the wheel for itself says it too (`sight::scrolls_alone`).
            .on_scroll(cx.listener(|this, _, window, cx| this.wheel_turned(window, cx)))
            .size_full()
            .relative()
            .bg(p.side)
            .text_color(p.text)
            .ui_text()
            .flex()
            .flex_col()
            // An open list, modal or drawer takes the buttons first (`dismiss_on_navigate`): what
            // reaches here is a press with nothing open under the pointer.
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _, window, cx| this.go(Way::Back, window, cx)),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|this, _, window, cx| this.go(Way::Forward, window, cx)),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "k" && event.keystroke.modifiers == Modifiers::control() {
                    cx.stop_propagation();
                    this.toggle_switcher(window, cx);
                    return;
                }
                if event.keystroke.key == "b" && event.keystroke.modifiers == Modifiers::control() {
                    cx.stop_propagation();
                    this.toggle_list(window, cx);
                    return;
                }
                // What is selected in a session's conversation goes to its composer (#1933),
                // unless a dialog or a list holds the keys.
                if event.keystroke.key == "q"
                    && event.keystroke.modifiers == QUOTE_KEYS
                    && !keys_held(cx)
                    && let Some(page) = this.page_selected_in(cx)
                {
                    cx.stop_propagation();
                    page.update(cx, |page, cx| page.quote_selection(window, cx));
                    return;
                }
                // A key no field of an open dialog took: Escape closes the one on top, whichever
                // dialog it is and wherever the focus went when the one above it closed.
                if event.keystroke.key == "escape"
                    && event.keystroke.modifiers == Modifiers::default()
                    && dismiss_top_overlay(window, cx)
                {
                    cx.stop_propagation();
                    return;
                }
                // Settings, or a project's settings, open with nothing over them: Escape closes
                // them, wherever the focus is.
                if event.keystroke.key == "escape"
                    && event.keystroke.modifiers == Modifiers::default()
                    && this.shows_modal(cx)
                {
                    cx.stop_propagation();
                    this.close_modal(window, cx);
                    return;
                }
                // A session open over its bot's page, or all of them, or a piece of a project's work over
                // the project's: Escape closes its panel, wherever the focus is. A field whose agent
                // works took it first, to interrupt it.
                if event.keystroke.key == "escape"
                    && event.keystroke.modifiers == Modifiers::default()
                    && (this.panel_bot(cx).is_some() || this.piece_shown(cx).is_some())
                {
                    cx.stop_propagation();
                    this.close_panel(window, cx);
                    return;
                }
                let way = match event.keystroke.key.as_str() {
                    "left" => Way::Back,
                    "right" => Way::Forward,
                    _ => return,
                };
                if event.keystroke.modifiers == Modifiers::alt() {
                    cx.stop_propagation();
                    // Like the mouse's buttons: an open overlay closes first and that is all.
                    if dismiss_top_overlay(window, cx) {
                        // Whatever held the focus in it is going: the next key must still arrive.
                        window.focus(&this.focus, cx);
                    } else {
                        this.go(way, window, cx);
                    }
                }
            }))
            .child(body)
            .when_some(notices[0].clone(), |d, text| {
                d.child(self.notice_card(true, judge_notice, text, cx))
            })
            .when_some(notices[1].clone(), |d, text| {
                d.child(self.notice_card(false, compaction_notice, text, cx))
            })
            .child(self.modals.clone())
            .child(self.toasts.clone())
    }
}
