//! A project's settings: everything that configures the project, once, on one page of tabs, one
//! section shown at a time (`docs/projects.md`). Its repositories (with their forge, `docs/projects.md`, "Forges
//! and tracker"), its tracker, then its Skills, Commands, Tasks and Setup (`docs/skills.md`,
//! `docs/commands.md`), then its rules. The project page only shows and runs.
//!
//! Every item is a row: a click opens its dialog, its "⋯" holds the rest, a removal asks in a
//! confirmation, and what a save did is said in a toast. Flottille never guesses a forge: a
//! repository whose remote is a known forge's address is offered that forge ("acme/api on
//! GitHub? Use"), and nothing is read nor written on a forge until it is declared. The window
//! never writes the project's file: a save asks the daemon (`project.set_settings`), which checks
//! each forge against its remote and keeps the file's comments.

use crate::a11y::Told as _;
use crate::design::{self, Scale as _, radius, step};
use crate::glyphs;
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;

use flottille_core::declared::{ProjectTracker, RepositoryForge};
use flottille_core::project::{branch_matches, cycle_sentence};
use gpui_design_system::motion::{ENTER, MAX_STAGGER, STAGGER};
use gpui_design_system::toast::uncovered;
use gpui_design_system::{
    Button, ChipOption, ChipPicker, EmptyLine, Field, Icon, ListCard, ListRow, Listing, Menu,
    Section, Select, SelectOption, Skeleton, Subpage, Switch, Tabs, Toast, Type, awaiting,
    changing, enter, follow_theme, hoverable, icon, palette, presence, presence_of, space, toast,
};
use gpui_kit::base::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Div, ElementId, Entity, Focusable as _,
    InteractiveElement, IntoElement, ParentElement, Point, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TestSupportExt as _, WeakEntity, Window, div,
    px, relative,
};
use serde_json::{Value, json};

use crate::actions::{Command, TrackerKey};
use crate::commands::{
    CommandsSection, boxed, boxed_short, menu_of, problem_line, section_blocks, spaced, stack,
};
use crate::commit_checks::CommitChecks;
use crate::conventions::{Convention, Kind};
use crate::message_checks::MessageChecks;
use crate::notification_settings::NotificationSettings;
use crate::opening::{For, Next, Opened, Unread, forget_edit, said_opening};
use crate::programs::{ProgramChecks, ProgramState, ProgramValue, program_block};
use crate::project::{only_at_root, repository_label};
use crate::project_removal::ProjectRemoval;
use crate::repositories::{ProjectRepositories, RepositoryInfo};
use crate::rules::RulesEditor;
use crate::sentences::say;
use crate::setup::SetupSection;
use crate::skills::SkillsSection;
use crate::tasks::TasksSection;
use crate::vault::{FeatureKeyRow, VaultEntry};
use crate::workspaces_folder::WorkspacesFolder;

mod page;
mod rare;
pub mod subjects;

pub use page::People;
pub use rare::{Rare, Typed};

/// A text field in Flottille's colours.
pub fn styled_input(
    placeholder: &str,
    window: &mut Window,
    cx: &mut Context<InputState>,
) -> InputState {
    let mut field = InputState::new(window, cx).placeholder(placeholder.to_owned());
    follow_theme(&mut field, cx);
    field
}

/// A value of a project's settings as its row says it, with Edit beside it (#1650): every edit
/// is a dialog, never a field typed on the page. Its words fade in where the former ones were
/// when they change; `empty` stands, faint, for a value that is not set.
pub(crate) fn value_row(
    id: impl Fn(&str) -> ElementId,
    value: &str,
    empty: &'static str,
    edit: Button,
    cx: &App,
) -> AnyElement {
    let p = palette(cx);
    let set = !value.trim().is_empty();
    let said = SharedString::from(if set {
        value.to_owned()
    } else {
        empty.to_owned()
    });
    let ink = if set { p.text } else { p.faint };
    let value_id = id("value");
    let words = changing(id("value-change"), said, move |said| {
        div()
            .id(value_id)
            .reads(said.clone())
            .mono_code()
            .text_color(ink)
            .line_clamp(4)
            .text_ellipsis()
            .child(said)
            .test_support()
            .into_any_element()
    });
    div()
        .flex()
        .items_center()
        .gap(space::SM)
        .child(
            div()
                .id(id("box"))
                .flex_1()
                .min_w_0()
                .min_h(design::FIELD)
                .px(space::MD)
                .py(space::XS)
                .rounded(radius::CONTROL)
                .border_1()
                .border_color(p.line2)
                .flex()
                .items_center()
                .child(words),
        )
        .child(div().flex_none().child(edit))
        .into_any_element()
}

/// A field's frame, `id` for the tests and the captures.
pub fn field_frame(
    id: impl Into<ElementId>,
    field: &Entity<InputState>,
    cx: &App,
) -> impl IntoElement {
    let p = palette(cx);
    div()
        .id(id.into())
        .h(design::FIELD)
        .px(space::MD)
        .rounded(radius::CONTROL)
        .bg(p.field)
        .border_1()
        .border_color(p.field_line)
        .flex()
        .items_center()
        .mono_code()
        .child(Input::new(field))
        .child(uncovered("uncovered"))
        .test_support()
}

/// The sections of the page, in order: each index entry's key and label.
pub const SECTIONS: [(&str, &str); 7] = [
    ("repositories", "Repositories"),
    ("workspaces", "Workspaces"),
    ("tasks", "Tasks"),
    ("instructions", "Instructions"),
    ("features", "Features"),
    ("vault", "Vault"),
    ("notifications", "Notifications"),
];

/// What *Agents may open windows on my screen* says: what a run is given.
pub const WINDOWS_HINT: &str = "In Ask and Auto, each run of its agents, a program it builds or \
     starts, gets a runtime folder of its own holding your session's Wayland socket alone: never \
     the session bus, the keyring nor your other sockets. Without Wayland it gets X11's display, \
     and with X11 a program can read the keys you type in other windows and type into them, a \
     terminal's included. On some Wayland compositors a client can capture the screen and the \
     clipboard, and on wlroots ones (Hyprland among them) type into other windows too; with X11 a \
     run can also reach the session's other abstract sockets, a session bus among them. Off, a \
     run gets no display, though a program that names X11's socket itself may still reach it. In \
     Full, this setting changes nothing: a command runs as yours, with your own display, session \
     bus and keyring.";

/// What the Vault tab says it lists.
pub const VAULT_SENTENCE: &str = "The secrets this project's agents can use: its own first, then \
                                  every project's. A secret is never shown.";

/// The sections of the Repositories tab, in order: the page's children, which a link scrolls to.
const REPOSITORIES_SECTIONS: [&str; 2] = ["repositories", "tracker"];

/// Which forge a repository is on, as the form chooses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForgeKind {
    None,
    Github,
    BitbucketCloud,
    BitbucketDataCenter,
}

impl ForgeKind {
    pub const ALL: [ForgeKind; 4] = [
        ForgeKind::None,
        ForgeKind::Github,
        ForgeKind::BitbucketCloud,
        ForgeKind::BitbucketDataCenter,
    ];

    pub fn of(forge: &RepositoryForge) -> ForgeKind {
        match forge {
            RepositoryForge::Github { .. } => ForgeKind::Github,
            RepositoryForge::BitbucketCloud { .. } => ForgeKind::BitbucketCloud,
            RepositoryForge::BitbucketDataCenter { .. } => ForgeKind::BitbucketDataCenter,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            ForgeKind::None => "none",
            ForgeKind::Github => "github",
            ForgeKind::BitbucketCloud => "bitbucket-cloud",
            ForgeKind::BitbucketDataCenter => "bitbucket-data-center",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ForgeKind::None => "None",
            ForgeKind::Github => "GitHub",
            ForgeKind::BitbucketCloud => "Bitbucket Cloud",
            ForgeKind::BitbucketDataCenter => "Bitbucket Data Center",
        }
    }

    /// The command line its pull requests are read and written with.
    fn program(self) -> Option<&'static str> {
        match self {
            ForgeKind::None => None,
            ForgeKind::Github => Some("gh"),
            ForgeKind::BitbucketCloud | ForgeKind::BitbucketDataCenter => Some("bkt"),
        }
    }

    fn line(self) -> &'static str {
        match self {
            ForgeKind::None => "Flottille reads and writes nothing for it",
            ForgeKind::Github => "Pull requests read and opened with gh",
            ForgeKind::BitbucketCloud => "Pull requests of bitbucket.org",
            ForgeKind::BitbucketDataCenter => "Pull requests of a server of your own",
        }
    }

    fn shape(self) -> &'static str {
        match self {
            ForgeKind::None => "",
            ForgeKind::Github => "owner/repo",
            ForgeKind::BitbucketCloud => "workspace/repo",
            ForgeKind::BitbucketDataCenter => "PROJ/repo",
        }
    }
}

/// Which tracker the project's tickets are on, as the form chooses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackerKind {
    None,
    Github,
    Jira,
}

impl TrackerKind {
    pub const ALL: [TrackerKind; 3] = [TrackerKind::Github, TrackerKind::Jira, TrackerKind::None];

    pub fn word(self) -> &'static str {
        match self {
            TrackerKind::None => "none",
            TrackerKind::Github => "github",
            TrackerKind::Jira => "jira",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TrackerKind::None => "Nowhere",
            TrackerKind::Github => "GitHub issues",
            TrackerKind::Jira => "Jira",
        }
    }

    /// The command line its tickets are read with.
    fn program(self) -> Option<&'static str> {
        match self {
            TrackerKind::None => None,
            TrackerKind::Github => Some("gh"),
            TrackerKind::Jira => Some("acli"),
        }
    }

    fn line(self) -> &'static str {
        match self {
            TrackerKind::None => "No ticket: workspaces are not linked to one",
            TrackerKind::Github => "Issues of a repository of the project, read with gh",
            TrackerKind::Jira => "Issues of a Jira site, read with acli, read only",
        }
    }

    fn of(tracker: Option<&ProjectTracker>) -> TrackerKind {
        match tracker {
            None => TrackerKind::None,
            Some(ProjectTracker::Github { .. }) => TrackerKind::Github,
            Some(ProjectTracker::Jira { .. }) => TrackerKind::Jira,
        }
    }
}

/// What the daemon says of one repository's forge (`project.settings`).
#[derive(Clone, Debug, PartialEq)]
pub struct RepositoryForm {
    pub path: String,
    pub remote: String,
    /// Its base branches, in order of preference.
    pub base: Vec<String>,
    /// The paths of the repositories it depends on.
    pub depends_on: Vec<String>,
    /// "Delete the branch on merge": its file says so.
    pub delete_branch_on_merge: bool,
    /// Its remote's address, credentials taken out; none without that remote.
    pub url: Option<String>,
    /// What the project's file declares now.
    pub declared: Option<RepositoryForge>,
    /// What the remote's address proposes.
    pub proposal: Option<RepositoryForge>,
    /// Why the declared forge is not the one the remote leads to.
    pub disagrees: Option<String>,
}

impl RepositoryForm {
    /// Whether the row offers the remote's forge, not declared yet.
    pub fn proposed(&self) -> bool {
        self.declared.is_none() && self.proposal.is_some()
    }
}

/// A remote's address in its short form: `github.com/acme/api` for a forge's, a path relative to
/// the project folder for a local one (`../atlas.git`).
pub fn short_remote(url: &str, folder: &str) -> String {
    let local = url.strip_prefix("file://").unwrap_or(url);
    if local.starts_with('/') {
        return relative_to(local, folder);
    }
    let rest = ["ssh://", "https://", "http://", "git://"]
        .iter()
        .find_map(|scheme| url.strip_prefix(scheme));
    let (rest, scp) = match rest {
        Some(rest) => (rest, false),
        None => (url, true),
    };
    let rest = rest.rsplit_once('@').map_or(rest, |(_, after)| after);
    let rest = match rest.split_once(if scp { ':' } else { '/' }) {
        Some((host, path)) => {
            let host = host.split(':').next().unwrap_or(host);
            format!("{host}/{}", path.trim_start_matches('/'))
        }
        None => rest.to_owned(),
    };
    rest.trim_end_matches('/')
        .trim_end_matches(".git")
        .to_owned()
}

/// `path` relative to `folder`, both absolute: `../atlas.git`.
fn relative_to(path: &str, folder: &str) -> String {
    let parts = |text: &str| -> Vec<String> {
        text.split('/')
            .filter(|part| !part.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let (path, folder) = (parts(path), parts(folder));
    let common = path.iter().zip(&folder).take_while(|(a, b)| a == b).count();
    let mut out: Vec<String> = vec!["..".to_owned(); folder.len() - common];
    out.extend(path[common..].iter().cloned());
    if out.is_empty() {
        ".".to_owned()
    } else {
        out.join("/")
    }
}

/// A forge in words: `GitHub · acme/api`.
pub fn forge_said(forge: &RepositoryForge) -> String {
    match forge {
        RepositoryForge::BitbucketDataCenter { host, repository } => {
            format!("Bitbucket Data Center · {host} · {repository}")
        }
        other => format!("{} · {}", ForgeKind::of(other).label(), other.repository()),
    }
}

/// A base rule in words: `develop, then main`.
fn base_rule(base: &[String]) -> String {
    match base {
        [one] => one.clone(),
        many => many.join(", then "),
    }
}

fn base_said(info: &RepositoryInfo) -> String {
    match info.base.as_slice() {
        [] => info.branch.clone().unwrap_or_else(|| "none".to_owned()),
        base => base_rule(base),
    }
}

/// What the daemon last answered of the project's own Remove.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    Fine(String),
    Refused(String),
}

/// The dialog open over the page.
#[derive(Clone, Debug, PartialEq)]
pub enum Dialog {
    Repository(String),
    Tracker,
}

/// The tracker, the branch prefix and a repository as the page's [`Unread`] names them.
const TRACKER_SAVED: &str = "tracker";
const PREFIX_SAVED: &str = "branch_prefix";
fn repository_saved(path: &str) -> String {
    format!("repository/{path}")
}

/// What a save of `project.set_settings` is for, said in its toast.
#[derive(Clone, Debug, PartialEq)]
pub enum Saving {
    Forge {
        path: String,
    },
    Tracker,
    BranchPrefix,
    Windows,
    /// Another key of `project.set_settings`.
    Key(&'static str),
}

impl Saving {
    /// What it is of, for the page's [`Unread`].
    fn on(&self) -> String {
        match self {
            Saving::Forge { path } => repository_saved(path),
            Saving::Tracker => TRACKER_SAVED.to_owned(),
            Saving::BranchPrefix => PREFIX_SAVED.to_owned(),
            Saving::Windows => "windows".to_owned(),
            Saving::Key(key) => (*key).to_owned(),
        }
    }

    /// What says it was refused, in a toast: no form of the project `name` is there to say it.
    pub fn refused(&self, name: &str) -> String {
        match self {
            Saving::Forge { path } => {
                format!("Repository {} was not saved", repository_label(name, path))
            }
            Saving::Tracker => "The tracker was not saved".to_owned(),
            Saving::BranchPrefix => "The branch prefix was not saved".to_owned(),
            Saving::Windows => "The switch of the windows was not saved".to_owned(),
            Saving::Key(_) => say!("project_settings.not_saved", project = name),
        }
    }
}

/// The dialogs' fields, made once a window is at hand.
#[derive(Clone)]
struct Fields {
    host: Entity<InputState>,
    repository: Entity<InputState>,
    site: Entity<InputState>,
    keys: Entity<InputState>,
    /// The tracker key's account, the key itself (masked, emptied as soon as it is sent) and the
    /// name of the vault entry it is lent as.
    account: Entity<InputState>,
    key: Entity<InputState>,
    lend_name: Entity<InputState>,
    /// The base branch to add.
    branch: Entity<InputState>,
    /// What the picker of dependencies searches the other repositories with.
    depends: Entity<InputState>,
}

/// What "Lend it to agents too" says of the entry it makes.
pub const LEND_NOTE: &str = "It becomes a vault entry of its own, with the same secret: changing \
                             the key later does not change the entry, nor the entry the key.";

/// What it says when no connection can be given the entry.
pub const NO_CONNECTION: &str = "No connection yet: declare one, then lend the key to it.";

/// A row of the Repositories section: a repository of the project, or one found in its folder.
#[derive(Clone, Debug, PartialEq)]
enum RepositoryRow {
    Known(RepositoryInfo),
    Found(String),
}

/// Where the settings were opened at, from the project page or a link: a repository's row (its
/// chip), the tracker (the tickets' "Open Settings"), the tasks ("Edit in Settings") or the page
/// of a feature, by its name, in the Features tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reveal {
    Repository(String),
    Tracker,
    Tasks,
    Feature(String),
    Vault,
}

impl Reveal {
    /// The index entry of its section.
    fn entry(&self) -> usize {
        let key = match self {
            Reveal::Repository(_) | Reveal::Tracker => "repositories",
            Reveal::Tasks => "tasks",
            Reveal::Feature(_) => "features",
            Reveal::Vault => "vault",
        };
        SECTIONS
            .iter()
            .position(|(k, _)| *k == key)
            .expect("a section of the page")
    }
}

pub struct ProjectSettingsPage {
    shell: crate::commands::ShellOf,
    /// Where it was opened at, when it was.
    revealed: Option<Reveal>,
    /// The tab chosen: the index of its section in [`SECTIONS`]. Kept while the page is open.
    tab: usize,
    /// The row of Features whose page is open, by its name: kept while another tab is shown.
    feature: Option<String>,
    /// The scroll of the tab shown, to bring a section in view from a link.
    scroll: ScrollHandle,
    /// The section a link scrolls to (its place in the tab) and until when it is held there: the
    /// rows of a tab that was not shown enter one after the other above it, and the section keeps
    /// its place at the top meanwhile.
    scroll_to: Option<(usize, Instant)>,
    /// The views of the pages of Features, made once.
    feature_pages: HashMap<String, Entity<FeaturePage>>,
    name: String,
    folder: String,
    /// The daemon answered once.
    loaded: bool,
    /// Why the settings cannot be read.
    error: Option<String>,
    forms: Vec<RepositoryForm>,
    tracker: Option<ProjectTracker>,
    obsolete: Vec<String>,
    /// Why no push an agent asks for is run, as the daemon judges it now.
    pushes_unlifted: Option<String>,
    /// Why the user's SSH agent is lent to no push, as the daemon judges it now.
    pushes_unlent: Option<String>,
    /// The repositories as their checkouts stand, added, removed and detected again.
    repositories: Entity<ProjectRepositories>,
    /// The command lines its forges and tracker need, checked (`docs/protocol.md`).
    programs: Entity<ProgramChecks>,
    repository_rows: Listing<RepositoryRow>,
    menus: HashMap<String, Entity<Menu>>,
    more: Entity<Menu>,
    dialog: Opened<Dialog>,
    /// What the dialog chooses.
    forge_kind: ForgeKind,
    tracker_kind: TrackerKind,
    tracker_repository: Option<String>,
    /// The tracker's key as the daemon lists it (`docs/vault.md`, "Feature keys"), its state
    /// said beside its field; `None` until listed.
    tracker_key: Option<FeatureKeyRow>,
    /// "Lend it to agents too" is open, and the connection it lends the key to, by its index.
    lend_open: bool,
    lend_use: usize,
    /// The vault's entries as last listed (their metadata, never a secret): the project sees some.
    vault: Vec<VaultEntry>,
    /// The Vault tab's rows as drawn: an entry added or removed unfolds or folds away.
    vault_rows: Listing<VaultEntry>,
    /// The daemon listed the vault once: before, the tab says nothing of an empty list.
    vault_read: bool,
    /// The repository dialog's base branches and dependencies, as edited and not yet saved.
    bases: Vec<String>,
    /// What the base branches' list drew: brought up to date as the dialog draws, the page read,
    /// never updated (#2019).
    base_rows: RefCell<Listing<String>>,
    base_error: Option<SharedString>,
    depends: Vec<String>,
    /// The dialog's "Delete the branch on merge", as edited and not yet saved.
    delete_branch: bool,
    fields: Option<Fields>,
    dialog_error: Option<SharedString>,
    /// What is saved and not read again, on which Edit waits: one save at a time, as each sends
    /// the settings whole.
    unread: Unread,
    /// The tracker was saved and its key not listed again since.
    key_unread: bool,
    /// A dialog asked again while what it shows is being saved: opened once it is known, never
    /// filled with what it was, which its Save would write back.
    next: Next<Dialog>,
    /// The confirmation of its removal, which reads what the removal would do.
    removal: Entity<ProjectRemoval>,
    narrow: bool,
    /// The switch of the machines that have the project is open.
    machine_menu: bool,
    /// This project's own rules (`docs/projects.md`, "Rules").
    rules: Entity<RulesEditor>,
    /// The checks of its agents' messages, under its rules (`docs/projects.md`, "Message checks").
    message_checks: Entity<MessageChecks>,
    /// The project's switch of the memory, and its private words (`docs/memory.md`).
    memory: Entity<crate::memory::ProjectMemory>,
    /// Each repository's commit checks, under the message checks (`docs/projects.md`, "Commit
    /// checks").
    commit_checks: Entity<CommitChecks>,
    /// The regular expression its branches match, under the setup.
    branch_format: Entity<Convention>,
    /// The description of a pull request opened without one, beside the message checks.
    pull_request_template: Entity<Convention>,
    /// How the project's sessions are titled, in place of the global rule.
    title_rule: Entity<Convention>,
    skills: Entity<SkillsSection>,
    commands: Entity<CommandsSection>,
    tasks: Entity<TasksSection>,
    setup: Entity<SetupSection>,
    /// The Teardown part, under the setup.
    teardown: Entity<SetupSection>,
    /// Where its workspaces are made, above the setup that prepares them.
    workspaces: Entity<WorkspacesFolder>,
    /// What rings in it, kind by kind (`notifications.set_settings`).
    notifications: Entity<NotificationSettings>,
    /// The branch prefix as the file has it, empty for none; none until read.
    branch_prefix: Option<String>,
    /// Made when its dialog first opens, since a text field needs a window.
    prefix_field: Option<Entity<InputState>>,
    /// The branch prefix's dialog.
    prefix_form: Opened,
    /// Why the daemon refused the prefix, under its field until it is typed again.
    prefix_error: Option<SharedString>,
    /// Its agents' runs may open windows on the user's screen: what the file says, or what the
    /// switch asks while it is saved.
    windows: bool,
    /// What few projects set; none for a machine of a version that does not say it.
    rare: Option<Rare>,
    /// The dialog of what is typed of it.
    typed: rare::Form,
    /// Who has the project: its machines, its bots, and what a model is chosen among.
    people: People,
    /// The folds open, by their subject.
    unfolded: std::collections::BTreeSet<&'static str>,
    /// The subject drawn, while the settings are a page (`settings/frame.rs`).
    subject: Option<&'static str>,
    _subscriptions: Vec<Subscription>,
}

impl ProjectSettingsPage {
    pub fn new(
        shell: crate::commands::ShellOf,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let unread = Unread::of(&shell, format!("{name}/settings"));
        let rules = {
            let (shell, project) = (shell.clone(), name.clone());
            cx.new(|_| RulesEditor::new(shell, Some(project)))
        };
        let message_checks = cx.new(|_| MessageChecks::new(shell.clone(), name.clone()));
        let memory = cx.new(|_| crate::memory::ProjectMemory::new(shell.clone(), name.clone()));
        let commit_checks = cx.new(|_| CommitChecks::new(shell.clone(), name.clone()));
        let convention = |kind, cx: &mut Context<Self>| {
            cx.new(|_| Convention::new(shell.clone(), name.clone(), kind))
        };
        let branch_format = convention(Kind::BranchFormat, cx);
        let pull_request_template = convention(Kind::PullRequestTemplate, cx);
        let title_rule = convention(Kind::TitleRule, cx);
        let skills = cx.new(|_| SkillsSection::new(shell.clone(), name.clone()));
        let commands = cx.new(|_| CommandsSection::new(shell.clone(), name.clone()));
        let tasks = cx.new(|_| TasksSection::new(shell.clone(), name.clone()));
        let setup = cx.new(|_| SetupSection::new(shell.clone(), name.clone()));
        let teardown = cx.new(|_| SetupSection::teardown(shell.clone(), name.clone()));
        let workspaces = cx.new(|_| WorkspacesFolder::new(shell.clone(), Some(name.clone())));
        let notifications =
            cx.new(|_| NotificationSettings::new(shell.clone(), Some(name.clone())));
        let repositories = cx.new(|_| ProjectRepositories::new(shell.clone(), name.clone()));
        let programs = cx.new(|_| ProgramChecks::new(shell.clone(), name.clone()));
        // Asked once the shell, which is making this page, is no longer being updated.
        let (listing, skilling, tasking, setting, reading) = (
            commands.clone(),
            skills.clone(),
            tasks.clone(),
            setup.clone(),
            repositories.clone(),
        );
        let checking = programs.clone();
        let committing = commit_checks.clone();
        let remembering = memory.clone();
        cx.defer(move |cx| {
            remembering.update(cx, |section, cx| section.read(cx));
            committing.update(cx, |section, cx| section.read(cx));
            checking.update(cx, |checks, cx| checks.refresh(cx));
            listing.update(cx, |section, cx| section.read(cx));
            skilling.update(cx, |section, cx| section.read(cx));
            tasking.update(cx, |section, cx| section.read(cx));
            setting.update(cx, |section, cx| section.read(cx));
            reading.update(cx, |section, cx| section.read(cx));
        });
        let this = cx.entity().downgrade();
        let removal = cx.new(|_| ProjectRemoval::new(shell.clone(), name.clone()));
        let more = cx.new(|cx| {
            Menu::new("project-more", "More", cx).danger(
                "remove-project",
                "Remove project…",
                move |_, cx| {
                    this.update(cx, |this, cx| this.ask_removal(cx)).ok();
                },
            )
        });
        // A count in the tabs follows its list.
        let observed = cx.observe(&repositories, |_, _, cx| cx.notify());
        let checked = cx.observe(&programs, |_, _, cx| cx.notify());
        // The window taking the focus back while the Repositories tab is shown: the programs and
        // the repositories are read again, in silence. GPUI says it on activation and on
        // deactivation alike.
        let focused = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.read_again(cx);
            }
        });
        let counted = [
            cx.observe(&skills, |_, _, cx| cx.notify()),
            cx.observe(&commands, |_, _, cx| cx.notify()),
            cx.observe(&tasks, |_, _, cx| cx.notify()),
            cx.observe(&setup, |_, _, cx| cx.notify()),
            cx.observe(&teardown, |_, _, cx| cx.notify()),
            // The prefix warns when the format refuses it.
            cx.observe(&branch_format, |_, _, cx| cx.notify()),
            // Drawn by the subjects of the page.
            cx.observe(&title_rule, |_, _, cx| cx.notify()),
            cx.observe(&pull_request_template, |_, _, cx| cx.notify()),
            cx.observe(&workspaces, |_, _, cx| cx.notify()),
            cx.observe(&notifications, |_, _, cx| cx.notify()),
            cx.observe(&memory, |_, _, cx| cx.notify()),
        ];
        Self {
            shell,
            revealed: None,
            tab: 0,
            feature: None,
            scroll: ScrollHandle::new(),
            scroll_to: None,
            feature_pages: HashMap::new(),
            name,
            folder: String::new(),
            loaded: false,
            error: None,
            forms: Vec::new(),
            tracker: None,
            obsolete: Vec::new(),
            pushes_unlifted: None,
            pushes_unlent: None,
            repositories,
            programs,
            repository_rows: Listing::default(),
            menus: HashMap::new(),
            more,
            dialog: Opened::default(),
            forge_kind: ForgeKind::None,
            tracker_kind: TrackerKind::None,
            tracker_repository: None,
            tracker_key: None,
            lend_open: false,
            lend_use: 0,
            vault: Vec::new(),
            vault_rows: Listing::default(),
            vault_read: false,
            bases: Vec::new(),
            base_rows: RefCell::default(),
            base_error: None,
            depends: Vec::new(),
            delete_branch: false,
            fields: None,
            dialog_error: None,
            unread,
            key_unread: false,
            next: Next::default(),
            removal,
            narrow: false,
            machine_menu: false,
            rules,
            message_checks,
            memory,
            commit_checks,
            branch_format,
            pull_request_template,
            title_rule,
            skills,
            commands,
            tasks,
            setup,
            teardown,
            workspaces,
            notifications,
            branch_prefix: None,
            prefix_field: None,
            prefix_form: Opened::default(),
            prefix_error: None,
            windows: false,
            rare: None,
            typed: rare::Form::default(),
            people: People::default(),
            unfolded: Default::default(),
            subject: None,
            _subscriptions: [observed, checked, focused]
                .into_iter()
                .chain(counted)
                .collect(),
        }
    }

    pub fn rules(&self) -> &Entity<RulesEditor> {
        &self.rules
    }

    pub fn message_checks(&self) -> &Entity<MessageChecks> {
        &self.message_checks
    }

    pub fn commit_checks(&self) -> &Entity<CommitChecks> {
        &self.commit_checks
    }

    /// The section of the convention whose key is `key`: the branch format, the pull request
    /// template or the title rule.
    pub fn convention(&self, key: &str) -> &Entity<Convention> {
        match key {
            "branch_format" => &self.branch_format,
            "title_rule" => &self.title_rule,
            _ => &self.pull_request_template,
        }
    }

    pub fn skills(&self) -> &Entity<SkillsSection> {
        &self.skills
    }

    pub fn commands(&self) -> &Entity<CommandsSection> {
        &self.commands
    }

    pub fn tasks(&self) -> &Entity<TasksSection> {
        &self.tasks
    }

    /// What rings in this project.
    pub fn notifications(&self) -> &Entity<NotificationSettings> {
        &self.notifications
    }

    pub fn workspaces_folder(&self) -> &Entity<WorkspacesFolder> {
        &self.workspaces
    }

    /// The branch prefix the file has, empty for none.
    pub fn branch_prefix(&self) -> Option<&str> {
        self.branch_prefix.as_deref()
    }

    pub fn branch_prefix_field(&self) -> Option<&Entity<InputState>> {
        self.prefix_field.as_ref()
    }

    /// The text in the branch prefix field.
    pub fn branch_prefix_typed(&self, cx: &App) -> String {
        self.prefix_field
            .as_ref()
            .map(|field| field.read(cx).value().to_string())
            .unwrap_or_default()
    }

    /// Whether Save has something to write: the field differs from what is kept. Empty is a
    /// prefix like another (`docs/projects.md`).
    pub fn branch_prefix_savable(&self, cx: &App) -> bool {
        !self.unread.is_saving(cx)
            && self
                .branch_prefix
                .as_deref()
                .is_some_and(|kept| kept != self.branch_prefix_typed(cx).trim())
    }

    /// Opens the branch prefix's dialog, its field holding the prefix kept.
    pub fn edit_branch_prefix(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.prefix_field(window, cx);
        let kept = self.branch_prefix.clone().unwrap_or_default();
        field.update(cx, |field, cx| field.set_value(kept, window, cx));
        // Its field takes the focus, as every form's dialog gives it.
        let focus = field.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.prefix_error = None;
        self.prefix_form.open(());
        self.next.take(cx);
        cx.notify();
    }

    /// The branch prefix's dialog closed by Cancel, Escape or its scrim: what was typed is
    /// dropped as it opens again.
    pub fn close_branch_prefix(&mut self, cx: &mut Context<Self>) {
        if self.prefix_form.is_open() {
            self.prefix_form.close();
            cx.notify();
        }
    }

    /// Whether the branch prefix's dialog is open.
    pub fn is_editing_branch_prefix(&self) -> bool {
        self.prefix_form.is_open()
    }

    fn prefix_field(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some(field) = self.prefix_field.clone() {
            return field;
        }
        let field =
            cx.new(|cx| styled_input("none: the branch is the workspace's name", window, cx));
        if let Some(kept) = self.branch_prefix.clone() {
            field.update(cx, |field, cx| field.set_value(kept, window, cx));
        }
        self._subscriptions
            .push(cx.subscribe(&field, |this, _, event, cx| match event {
                // Save follows what is typed, and a refusal leaves once the text changes.
                InputEvent::Change => {
                    this.prefix_error = None;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.save_branch_prefix(cx),
                _ => {}
            }));
        self.prefix_field = Some(field.clone());
        field
    }

    pub fn save_branch_prefix(&mut self, cx: &mut Context<Self>) {
        if !self.branch_prefix_savable(cx) {
            return;
        }
        // Only the prefix: the forges are left out and the tracker is given as it stands, so the
        // save writes nothing else.
        let settings = json!({
            "name": self.name,
            "tracker": self.tracker,
            "branch_prefix": self.branch_prefix_typed(cx).trim(),
        });
        self.prefix_error = None;
        let asked = self.prefix_form.ask(Saving::BranchPrefix);
        self.send(settings, asked, cx);
    }

    pub fn setup(&self) -> &Entity<SetupSection> {
        &self.setup
    }

    /// The Teardown part, under the setup.
    pub fn teardown(&self) -> &Entity<SetupSection> {
        &self.teardown
    }

    /// Whether its agents' runs may open windows on the user's screen.
    pub fn allows_windows(&self) -> bool {
        self.windows
    }

    /// The switch of the windows: it moves at once and the file follows; a refused save puts it
    /// back.
    pub fn toggle_windows(&mut self, cx: &mut Context<Self>) {
        if self.unread.is_saving(cx) || !self.loaded {
            return;
        }
        self.windows = !self.windows;
        let keys = json!({"windows": self.windows});
        self.save_keys(keys, For::no_form(Saving::Windows), cx);
    }

    /// Saves `keys` of `project.set_settings` alone: the forges are left out and the tracker is given
    /// as it stands, so nothing else is written.
    fn save_keys(&mut self, keys: Value, asked: For<Saving>, cx: &mut Context<Self>) {
        let mut settings = json!({"name": self.name, "tracker": self.tracker});
        for (key, value) in keys.as_object().into_iter().flatten() {
            settings[key] = value.clone();
        }
        self.send(settings, asked, cx);
    }

    /// Saves `keys` of the repository at `path` alone, its forge as it is declared.
    fn save_repository(
        &mut self,
        path: &str,
        keys: Value,
        asked: For<Saving>,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.forms.iter().find(|form| form.path == path) else {
            return;
        };
        let mut repository = json!({"path": path, "forge": form.declared});
        for (key, value) in keys.as_object().into_iter().flatten() {
            repository[key] = value.clone();
        }
        self.save_keys(json!({"repositories": [repository]}), asked, cx);
    }

    /// The command lines its forges and tracker need, checked.
    pub fn programs(&self) -> &Entity<ProgramChecks> {
        &self.programs
    }

    /// The repositories as their checkouts stand: the Repositories section's rows.
    pub fn repositories(&self) -> &Entity<ProjectRepositories> {
        &self.repositories
    }

    /// Whether the daemon has answered the read of the settings themselves (the forms), with
    /// them or with a problem.
    fn has_read_settings(&self) -> bool {
        self.loaded || self.error.is_some()
    }

    /// Whether the daemon has answered the reads the page asks for as it opens (the lists, the
    /// commit checks, the programs), with an answer or with a problem: an answer redraws the page,
    /// so the tests wait for it.
    pub fn has_read(&self, cx: &App) -> bool {
        let commands = self.commands.read(cx);
        let skills = self.skills.read(cx);
        let tasks = self.tasks.read(cx);
        let setup = self.setup.read(cx);
        let repositories = self.repositories.read(cx);
        self.has_read_settings()
            && self.commit_checks.read(cx).has_read()
            && self.programs.read(cx).has_read()
            && (commands.commands().is_some() || commands.problem().is_some())
            && (skills.skills().is_some() || skills.problem().is_some())
            && (tasks.tasks().is_some() || tasks.problem().is_some())
            && (setup.steps().is_some() || setup.problem().is_some())
            && (repositories.repositories().is_some() || repositories.problem().is_some())
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    /// What the daemon says of each repository's forge.
    pub fn forms(&self) -> &[RepositoryForm] {
        &self.forms
    }

    /// The tracker the project's file declares.
    pub fn tracker(&self) -> TrackerKind {
        TrackerKind::of(self.tracker.as_ref())
    }

    pub fn dialog(&self) -> Option<&Dialog> {
        self.dialog.on()
    }

    pub fn dialog_error(&self) -> Option<&str> {
        self.dialog_error.as_deref()
    }

    /// The tracker the dialog chooses.
    pub fn tracker_choice(&self) -> TrackerKind {
        self.tracker_kind
    }

    /// The forge the dialog chooses.
    pub fn forge_choice(&self) -> ForgeKind {
        self.forge_kind
    }

    pub fn is_confirming_removal(&self, cx: &App) -> bool {
        self.removal.read(cx).is_open()
    }

    pub fn removal_refused<'a>(&self, cx: &'a App) -> Option<&'a str> {
        self.removal.read(cx).refused()
    }

    /// The project's switch of the memory and its private words.
    pub fn memory(&self) -> &Entity<crate::memory::ProjectMemory> {
        &self.memory
    }

    /// The confirmation of the project's removal.
    pub fn removal(&self) -> &Entity<ProjectRemoval> {
        &self.removal
    }

    pub fn site_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.site)
    }

    pub fn keys_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.keys)
    }

    pub fn forge_repository_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.repository)
    }

    pub fn forge_host_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.host)
    }

    pub fn set_narrow(&mut self, narrow: bool, cx: &mut Context<Self>) {
        if self.narrow != narrow {
            self.narrow = narrow;
            cx.notify();
        }
    }

    /// The daemon's answer to the read `asked_at` or to a save: the repositories' forges and the
    /// tracker as the file declares them now. What a save did (`saved`, what it was for) is in
    /// the page; its refusal stays in the dialog it was asked from, and another opened since is left
    /// as it is.
    pub fn answered(
        &mut self,
        asked_at: u64,
        read: Result<Value, String>,
        saved: Option<For<Saving>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let saves = saved.is_some();
        let mut wrote_prefix = false;
        if let Some(asked) = saved {
            if asked.what == Saving::Tracker {
                // Its account and state are listed apart, by the keys.
                self.key_unread = true;
                crate::commands::perform_later(&self.shell, Command::FeatureKeys, cx);
            }
            if asked.what == Saving::Windows && read.is_err() {
                self.windows = !self.windows;
            }
            // A new forge or tracker may need another program: read them anew.
            if read.is_ok() {
                self.programs.update(cx, |checks, cx| checks.reread(cx));
            }
            let dialog = self.dialog.answered(&asked, read.is_ok());
            let prefix = self.prefix_form.answered(&asked, read.is_ok());
            let typed = self.typed.opened.answered(&asked, read.is_ok());
            match &read {
                Ok(_) => wrote_prefix = prefix,
                Err(why) if dialog => self.dialog_error = Some(why.clone().into()),
                // A prefix refused is said under its field, and its dialog stays (rule 3).
                Err(why) if prefix => self.prefix_error = Some(why.clone().into()),
                Err(why) if typed => self.typed.error = Some(why.clone().into()),
                Err(why) => toast(
                    Toast::failure(asked.what.refused(&self.name)).detail(why.clone()),
                    cx,
                ),
            }
        }
        let settings = match read {
            Ok(settings) => settings,
            Err(why) => {
                match saves {
                    // Read again: a machine that stopped answering may have saved it.
                    true => {
                        let read = Command::ReadProjectSettings(self.name.clone());
                        crate::commands::perform_later(&self.shell, read, cx);
                    }
                    false => self.error = Some(why),
                }
                cx.notify();
                return;
            }
        };
        // Each saves apart: a read too old for the page may be the one a section waits for.
        for kind in [
            Kind::BranchFormat,
            Kind::PullRequestTemplate,
            Kind::TitleRule,
        ] {
            let value = settings[kind.key()].as_str().unwrap_or_default().to_owned();
            self.convention(kind.key())
                .clone()
                .update(cx, |section, cx| section.read(asked_at, value, window, cx));
        }
        let checks = strings(&settings["message_checks"]);
        self.message_checks
            .update(cx, |section, cx| section.read(asked_at, checks, window, cx));
        if !saves && self.unread.is_old(asked_at) {
            cx.notify();
            return;
        }
        match saves {
            true => self.unread.known(cx),
            false => self.unread.read(asked_at, cx),
        };
        self.loaded = true;
        self.error = None;
        self.folder = settings["folder"].as_str().unwrap_or_default().to_owned();
        let folder = self.folder.clone();
        self.skills
            .update(cx, |section, _| section.set_folder(&folder));
        self.obsolete = strings(&settings["obsolete"]);
        self.pushes_unlifted = settings["pushes_unlifted"].as_str().map(str::to_owned);
        self.pushes_unlent = settings["pushes_unlent"].as_str().map(str::to_owned);
        let forge = |value: &Value| serde_json::from_value::<RepositoryForge>(value.clone()).ok();
        self.forms = settings["repositories"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|repository| RepositoryForm {
                path: repository["path"].as_str().unwrap_or_default().to_owned(),
                remote: repository["remote"].as_str().unwrap_or("origin").to_owned(),
                base: strings(&repository["base"]),
                depends_on: strings(&repository["depends_on"]),
                delete_branch_on_merge: repository["delete_branch_on_merge"] == true,
                url: repository["url"].as_str().map(str::to_owned),
                declared: forge(&repository["forge"]),
                proposal: forge(&repository["proposal"]),
                disagrees: repository["disagrees"].as_str().map(str::to_owned),
            })
            .collect();
        let paths: Vec<String> = self.forms.iter().map(|row| row.path.clone()).collect();
        self.setup.update(cx, |section, cx| {
            section.set_repositories(paths.clone(), cx)
        });
        self.teardown.update(cx, |section, cx| {
            section.set_repositories(paths.clone(), cx)
        });
        self.tasks
            .update(cx, |section, cx| section.set_repositories(paths, cx));
        self.tracker = serde_json::from_value::<ProjectTracker>(settings["tracker"].clone()).ok();
        let kept = settings["branch_prefix"].as_str().map(str::to_owned);
        // What was typed stays unless it was only the former value, or a save just wrote it.
        let untouched =
            self.branch_prefix_typed(cx) == self.branch_prefix.clone().unwrap_or_default();
        if let (Some(field), Some(kept)) = (self.prefix_field.clone(), &kept)
            && (wrote_prefix || untouched)
        {
            field.update(cx, |field, cx| field.set_value(kept, window, cx));
        }
        self.branch_prefix = kept;
        self.windows = settings["windows"] == true;
        self.rare = Rare::of(&settings);
        self.open_next(window, cx);
        cx.notify();
    }

    /// Whether what `dialog` shows is saved and not read again.
    fn is_saving(&self, dialog: &Dialog, cx: &App) -> bool {
        match dialog {
            Dialog::Repository(path) => self.unread.holds(&repository_saved(path), cx),
            Dialog::Tracker => self.key_unread || self.unread.holds(TRACKER_SAVED, cx),
        }
    }

    /// `dialog` is asked: whether it waits for what it shows to be saved, which its row says.
    fn waits(&mut self, dialog: Dialog, cx: &mut Context<Self>) -> bool {
        let waits = self.is_saving(&dialog, cx);
        match waits {
            true => self.next.wait(dialog, cx),
            false => {
                self.next.take(cx);
            }
        }
        waits
    }

    /// The dialog asked again during a save opens, once what it shows is known.
    fn open_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .next
            .on(cx)
            .is_some_and(|next| self.is_saving(next, cx))
        {
            return;
        }
        match self.next.take(cx) {
            Some(Dialog::Repository(path)) => self.open_repository(&path, window, cx),
            Some(Dialog::Tracker) => self.open_tracker(window, cx),
            None => {}
        }
    }

    /// What a save sends: `project.set_settings`'s parameters, every forge and the tracker as
    /// the file declares them, but for `forge` (a repository's) or `tracker` given.
    fn params(
        &self,
        forge: Option<(&str, Option<RepositoryForge>)>,
        lists: Option<(&str, &[String], &[String], bool)>,
        tracker: Option<Option<ProjectTracker>>,
    ) -> Value {
        let repositories: Vec<Value> = self
            .forms
            .iter()
            .map(|form| {
                let declared = match forge {
                    Some((path, ref chosen)) if path == form.path => chosen.clone(),
                    _ => form.declared.clone(),
                };
                match lists {
                    Some((path, base, depends_on, delete_branch)) if path == form.path => {
                        json!({"path": form.path, "forge": declared, "base": base,
                            "depends_on": depends_on, "delete_branch_on_merge": delete_branch})
                    }
                    _ => json!({"path": form.path, "forge": declared}),
                }
            })
            .collect();
        json!({
            "name": self.name,
            "repositories": repositories,
            "tracker": tracker.unwrap_or_else(|| self.tracker.clone()),
        })
    }

    fn send(&mut self, settings: Value, asked: For<Saving>, cx: &mut Context<Self>) {
        if self.unread.is_saving(cx) || !self.loaded {
            return;
        }
        let on = asked.what.on();
        self.unread.saving(&on, &on, &asked, cx);
        self.dialog_error = None;
        let command = Command::SaveProjectSettings {
            project: self.name.clone(),
            settings,
            asked,
        };
        crate::commands::perform_later(&self.shell, command, cx);
        cx.notify();
    }

    /// "Use" on a repository's row: declares the forge its remote proposes.
    pub fn use_proposal(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some(proposal) = self
            .forms
            .iter()
            .find(|form| form.path == path)
            .and_then(|form| form.proposal.clone())
        else {
            return;
        };
        let settings = self.params(Some((path, Some(proposal))), None, None);
        let saving = Saving::Forge {
            path: path.to_owned(),
        };
        self.send(settings, For::no_form(saving), cx);
    }

    fn fields(&mut self, window: &mut Window, cx: &mut Context<Self>) -> &Fields {
        if self.fields.is_none() {
            let line = |placeholder: &'static str, window: &mut Window, cx: &mut Context<Self>| {
                cx.new(|cx| styled_input(placeholder, window, cx))
            };
            let fields = Fields {
                host: line("bitbucket.example.com", window, cx),
                repository: line("acme/api", window, cx),
                site: line("acme.atlassian.net", window, cx),
                keys: line("ABC, DEF", window, cx),
                account: line("me@example.com", window, cx),
                key: cx.new(|cx| {
                    let mut field = InputState::new(window, cx).masked(true);
                    follow_theme(&mut field, cx);
                    field
                }),
                lend_name: line("jira-api", window, cx),
                branch: line("develop", window, cx),
                depends: line("Add a repository…", window, cx),
            };
            self._subscriptions.push(cx.subscribe_in(
                &fields.branch,
                window,
                |this, _, event, window, cx| match event {
                    InputEvent::Change => {
                        if this.base_error.take().is_some() | this.dialog_error.take().is_some() {
                            cx.notify();
                        }
                    }
                    InputEvent::PressEnter { .. } => this.add_base(window, cx),
                    _ => {}
                },
            ));
            for field in [
                &fields.host,
                &fields.repository,
                &fields.site,
                &fields.keys,
                &fields.account,
                &fields.key,
                &fields.lend_name,
            ] {
                self._subscriptions
                    .push(cx.subscribe(field, |this, _, event, cx| {
                        if matches!(event, InputEvent::Change) && this.dialog_error.take().is_some()
                        {
                            cx.notify();
                        }
                    }));
            }
            self.fields = Some(fields);
        }
        self.fields.as_ref().expect("made above")
    }

    /// A click on a repository's row: its dialog, on the forge declared, or the one its remote
    /// proposes.
    pub fn open_repository(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.waits(Dialog::Repository(path.to_owned()), cx) {
            return;
        }
        let Some(form) = self.forms.iter().find(|form| form.path == path).cloned() else {
            return;
        };
        let shown = form.declared.clone().or_else(|| form.proposal.clone());
        let (host, repository) = match &shown {
            Some(RepositoryForge::BitbucketDataCenter { host, repository }) => {
                (host.clone(), repository.clone())
            }
            Some(other) => (String::new(), other.repository().to_owned()),
            None => (String::new(), String::new()),
        };
        let fields = self.fields(window, cx);
        let (host_field, repository_field) = (fields.host.clone(), fields.repository.clone());
        host_field.update(cx, |f, cx| f.set_value(host, window, cx));
        repository_field.update(cx, |f, cx| f.set_value(repository, window, cx));
        let branch_field = self.fields(window, cx).branch.clone();
        branch_field.update(cx, |f, cx| f.set_value("", window, cx));
        let depends_field = self.fields(window, cx).depends.clone();
        depends_field.update(cx, |f, cx| f.set_value("", window, cx));
        self.forge_kind = shown.as_ref().map_or(ForgeKind::None, ForgeKind::of);
        self.bases = form.base.clone();
        self.depends = form.depends_on.clone();
        self.delete_branch = form.delete_branch_on_merge;
        // The rows of another repository's dialog are not this one's to fold away.
        self.base_rows = RefCell::default();
        self.base_error = None;
        self.dialog.open(Dialog::Repository(path.to_owned()));
        self.dialog_error = None;
        cx.notify();
    }

    /// The branch typed, added last to the base branches.
    pub fn add_base(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.fields.as_ref().map(|f| f.branch.clone()) else {
            return;
        };
        let branch = field.read(cx).value().trim().to_owned();
        self.base_error = if branch.is_empty() {
            Some("Type the name of a branch first.".into())
        } else if branch.contains(char::is_whitespace) {
            Some("A branch name has no space.".into())
        } else if self.bases.contains(&branch) {
            Some(format!("{branch} is already in the list.").into())
        } else {
            None
        };
        if self.base_error.is_none() {
            self.bases.push(branch);
            self.dialog_error = None;
            field.update(cx, |f, cx| f.set_value("", window, cx));
        }
        cx.notify();
    }

    /// The base branch at `from`, moved to `to`.
    pub fn move_base(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if from < self.bases.len() && to < self.bases.len() && from != to {
            let branch = self.bases.remove(from);
            self.bases.insert(to, branch);
            self.dialog_error = None;
            cx.notify();
        }
    }

    pub fn remove_base(&mut self, at: usize, cx: &mut Context<Self>) {
        if at < self.bases.len() {
            self.bases.remove(at);
            self.dialog_error = None;
            cx.notify();
        }
    }

    /// The base branches the dialog holds, in order.
    pub fn bases(&self) -> &[String] {
        &self.bases
    }

    /// The repositories the dialog's repository depends on.
    pub fn depends(&self) -> &[String] {
        &self.depends
    }

    /// Whether the dialog's repository deletes the branch of a pull request it merges.
    pub fn deletes_branch_on_merge(&self) -> bool {
        self.delete_branch
    }

    /// "Delete the branch on merge", flipped.
    pub fn toggle_delete_branch(&mut self, cx: &mut Context<Self>) {
        self.delete_branch = !self.delete_branch;
        self.dialog_error = None;
        cx.notify();
    }

    /// The branch field's refusal, under its field.
    pub fn base_error(&self) -> Option<&str> {
        self.base_error.as_deref()
    }

    /// The repositories the dialog's repository depends on, as the picker gives them: in the order
    /// they were added.
    pub fn set_dependencies(&mut self, depends: Vec<String>, cx: &mut Context<Self>) {
        self.depends = depends;
        self.dialog_error = None;
        cx.notify();
    }

    /// The field the picker of dependencies searches the other repositories with.
    pub fn depends_search(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.depends)
    }

    pub fn branch_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.branch)
    }

    /// A click on the tracker's row: its dialog, on what the file declares.
    pub fn open_tracker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.waits(Dialog::Tracker, cx) {
            if self.key_unread {
                crate::commands::perform_later(&self.shell, Command::FeatureKeys, cx);
            }
            return;
        }
        let (site, keys) = match &self.tracker {
            Some(ProjectTracker::Jira { site, projects, .. }) => {
                (site.clone(), projects.join(", "))
            }
            _ => (String::new(), String::new()),
        };
        let account = self
            .tracker_key
            .as_ref()
            .and_then(|key| key.account.clone())
            .unwrap_or_default();
        let lend_name = format!("{}-jira", self.name);
        let fields = self.fields(window, cx);
        let (site_field, keys_field) = (fields.site.clone(), fields.keys.clone());
        let (account_field, key_field, lend_field) = (
            fields.account.clone(),
            fields.key.clone(),
            fields.lend_name.clone(),
        );
        site_field.update(cx, |f, cx| f.set_value(site, window, cx));
        keys_field.update(cx, |f, cx| f.set_value(keys, window, cx));
        account_field.update(cx, |f, cx| f.set_value(account, window, cx));
        key_field.update(cx, |f, cx| f.set_value("", window, cx));
        lend_field.update(cx, |f, cx| f.set_value(lend_name, window, cx));
        self.lend_open = false;
        self.lend_use = 0;
        // On the page the others are chosen there: only Jira has a dialog.
        self.tracker_kind = match self.subject {
            Some(_) => TrackerKind::Jira,
            None => TrackerKind::of(self.tracker.as_ref()),
        };
        self.tracker_repository = match &self.tracker {
            Some(ProjectTracker::Github { repository }) => Some(repository.clone()),
            _ => None,
        };
        self.dialog.open(Dialog::Tracker);
        self.dialog_error = None;
        cx.notify();
    }

    pub fn close_dialog(&mut self, cx: &mut Context<Self>) {
        self.dialog.close();
        self.dialog_error = None;
        cx.notify();
    }

    pub fn choose_forge(&mut self, kind: ForgeKind, cx: &mut Context<Self>) {
        self.forge_kind = kind;
        self.dialog_error = None;
        cx.notify();
    }

    pub fn choose_tracker(&mut self, kind: TrackerKind, cx: &mut Context<Self>) {
        self.tracker_kind = kind;
        self.dialog_error = None;
        cx.notify();
    }

    pub fn choose_tracker_repository(&mut self, path: String, cx: &mut Context<Self>) {
        self.tracker_repository = Some(path);
        cx.notify();
    }

    /// The tracker dialog's Account, its masked Key, and the name of the entry it lends.
    pub fn account_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.account)
    }

    pub fn key_input(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.key)
    }

    pub fn lend_name_field(&self) -> Option<&Entity<InputState>> {
        self.fields.as_ref().map(|f| &f.lend_name)
    }

    /// The keys of the features, as the daemon lists them: the dialog says its tracker's. Not
    /// listed (`None`), its account is not known: left as it shows, its Save changes nothing of it.
    pub fn keys_listed(
        &mut self,
        keys: Option<&[FeatureKeyRow]>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let feature = flottille_core::vault::tracker(&self.name);
        self.tracker_key = keys
            .iter()
            .copied()
            .flatten()
            .find(|key| key.feature == feature)
            .cloned();
        self.key_unread = false;
        self.open_next(window, cx);
        cx.notify();
    }

    /// The state of the tracker's key: `set`, `missing` or `refused`.
    pub fn tracker_key_state(&self) -> &str {
        self.tracker_key
            .as_ref()
            .map_or("missing", |key| key.state.as_str())
    }

    /// "Lend it to agents too": the entry's name and the connection to pick unfold or fold away.
    pub fn toggle_lend(&mut self, cx: &mut Context<Self>) {
        self.lend_open = !self.lend_open;
        cx.notify();
    }

    pub fn lend_is_open(&self) -> bool {
        self.lend_open
    }

    /// The connection the key is lent to, by its index among those offered.
    pub fn choose_lend_use(&mut self, index: usize, cx: &mut Context<Self>) {
        self.lend_use = index;
        cx.notify();
    }

    /// The connections a lent key may be given to, each as its use: those the window knows.
    pub fn lend_uses(&self, cx: &App) -> Vec<String> {
        let Some(shell) = self.shell.upgrade() else {
            return Vec::new();
        };
        let connections = shell.read(cx).connections(cx);
        connections
            .read(cx)
            .servers()
            .unwrap_or_default()
            .iter()
            .map(|server| flottille_core::vault::connection(&server.name))
            .collect()
    }

    /// The vault's entries, as the daemon lists them: the select offers those the project sees.
    pub fn vault_listed(&mut self, entries: &[VaultEntry], cx: &mut Context<Self>) {
        self.vault = entries.to_vec();
        self.vault_read = true;
        cx.notify();
    }

    /// The entries the project sees, as its Vault tab lists them: its own by name, then every
    /// project's by name.
    pub fn vault_seen(&self) -> Vec<VaultEntry> {
        let mut seen: Vec<VaultEntry> = self
            .vault
            .iter()
            .filter(|entry| entry.project.as_deref().is_none_or(|p| p == self.name))
            .cloned()
            .collect();
        seen.sort_by(|a, b| {
            a.project
                .is_none()
                .cmp(&b.project.is_none())
                .then_with(|| a.name.cmp(&b.name))
        });
        seen
    }

    /// The repositories whose forge is GitHub: those whose issues can be the tracker.
    pub fn github_paths(&self) -> Vec<String> {
        self.forms
            .iter()
            .filter(|form| {
                form.declared
                    .as_ref()
                    .is_some_and(|forge| ForgeKind::of(forge) == ForgeKind::Github)
            })
            .map(|form| form.path.clone())
            .collect()
    }

    /// Save in the open dialog.
    /// What the tracker's dialog changes of its key: an account changed, a key typed, a loan
    /// asked; `None` when it changes nothing of it.
    fn key_change(&self, fields: &Fields, cx: &App) -> Option<TrackerKey> {
        let value = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        let account = value(&fields.account);
        let secret = Some(fields.key.read(cx).value().to_string()).filter(|key| !key.is_empty());
        let lend = self
            .lend_open
            .then(|| self.lend_uses(cx).get(self.lend_use).cloned())
            .flatten()
            .map(|bound| (value(&fields.lend_name), bound));
        let account_was = self
            .tracker_key
            .as_ref()
            .and_then(|key| key.account.clone())
            .unwrap_or_default();
        (secret.is_some() || lend.is_some() || account != account_was).then_some(TrackerKey {
            account,
            secret,
            lend,
        })
    }

    pub fn save_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(fields) = self.fields.clone() else {
            return;
        };
        let value = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        match self.dialog.on().cloned() {
            Some(Dialog::Repository(path)) => {
                let repository = value(&fields.repository);
                let forge = match self.forge_kind {
                    ForgeKind::None => None,
                    ForgeKind::Github => Some(RepositoryForge::Github { repository }),
                    ForgeKind::BitbucketCloud => {
                        Some(RepositoryForge::BitbucketCloud { repository })
                    }
                    ForgeKind::BitbucketDataCenter => Some(RepositoryForge::BitbucketDataCenter {
                        host: value(&fields.host),
                        repository,
                    }),
                };
                // Said here as a sentence: the daemon would refuse the same cycle in the file's
                // words, which are for the command line.
                let graph: Vec<(String, Vec<String>)> = self
                    .forms
                    .iter()
                    .map(|form| match form.path == path {
                        true => (path.clone(), self.depends.clone()),
                        false => (form.path.clone(), form.depends_on.clone()),
                    })
                    .collect();
                if let Some(sentence) = cycle_sentence(&graph, &path) {
                    self.dialog_error = Some(sentence.into());
                    cx.notify();
                    return;
                }
                let lists = (
                    &path[..],
                    &self.bases[..],
                    &self.depends[..],
                    self.delete_branch,
                );
                let settings = self.params(Some((&path, forge)), Some(lists), None);
                let asked = self.dialog.ask(Saving::Forge { path });
                self.send(settings, asked, cx);
            }
            Some(Dialog::Tracker) => {
                let tracker = match self.tracker_kind {
                    TrackerKind::None => None,
                    TrackerKind::Github => {
                        let paths = self.github_paths();
                        let repository = self
                            .tracker_repository
                            .clone()
                            .filter(|path| paths.contains(path))
                            .or_else(|| paths.first().cloned());
                        match repository {
                            Some(repository) => Some(ProjectTracker::Github { repository }),
                            None => {
                                self.dialog_error = Some(
                                    "No repository of the project is on GitHub: give one its \
                                     forge first."
                                        .into(),
                                );
                                cx.notify();
                                return;
                            }
                        }
                    }
                    TrackerKind::Jira => Some(ProjectTracker::Jira {
                        site: value(&fields.site),
                        projects: value(&fields.keys)
                            .split([',', ' '])
                            .map(str::trim)
                            .filter(|key| !key.is_empty())
                            .map(str::to_owned)
                            .collect(),
                        worklog_token: None,
                    }),
                };
                let key = match &tracker {
                    Some(ProjectTracker::Jira { .. }) => self.key_change(&fields, cx),
                    _ => None,
                };
                // The key leaves the field as it is sent: nothing of the window keeps it.
                if key.as_ref().is_some_and(|key| key.secret.is_some()) {
                    fields
                        .key
                        .update(cx, |field, cx| field.set_value("", window, cx));
                }
                let settings = self.params(None, None, Some(tracker));
                if self.unread.is_saving(cx) || !self.loaded {
                    return;
                }
                let asked = self.dialog.ask(Saving::Tracker);
                let on = asked.what.on();
                self.unread.saving(&on, &on, &asked, cx);
                self.dialog_error = None;
                let command = Command::SaveTracker {
                    project: self.name.clone(),
                    settings,
                    key,
                    asked,
                };
                crate::commands::perform_later(&self.shell, command, cx);
                cx.notify();
            }
            None => {}
        }
    }

    /// Asks to remove the project, in a confirmation that says what the removal would do.
    pub fn ask_removal(&mut self, cx: &mut Context<Self>) {
        self.removal.update(cx, |removal, cx| removal.ask(cx));
    }

    fn repository_menu(&mut self, path: &str, cx: &mut Context<Self>) -> Entity<Menu> {
        let this = cx.entity().downgrade();
        let repositories = self.repositories.downgrade();
        menu_of(
            &mut self.menus,
            "repository",
            path,
            cx,
            move |path, menu| {
                let (edit, path_edit, path_remove) =
                    (this.clone(), path.to_owned(), path.to_owned());
                menu.entry(
                    format!("edit-repository-{path}"),
                    "Edit",
                    None,
                    move |window, cx| {
                        edit.update(cx, |this, cx| this.open_repository(&path_edit, window, cx))
                            .ok();
                    },
                )
                .danger(
                    format!("remove-repository-{path}"),
                    "Remove from the project…",
                    move |_, cx| {
                        repositories
                            .update(cx, |section, cx| section.remove(&path_remove, cx))
                            .ok();
                    },
                )
            },
        )
    }

    /// The labelled values of a repository's row: where it starts from, its remote, its forge.
    fn values(&self, info: &RepositoryInfo, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let path = info.path.clone();
        let form = self.forms.iter().find(|form| form.path == path);
        let id = |part: &str| ElementId::Name(format!("repository-{part}-{path}").into());
        let value =
            |id: ElementId, label_id: ElementId, label: &'static str, text: String, width: f32| {
                div()
                    .w(relative(width))
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id(label_id)
                            .reads(label)
                            .text_small()
                            .text_color(p.faint)
                            .child(label)
                            .test_support(),
                    )
                    .child(
                        div()
                            .id(id)
                            .reads(SharedString::from(text.clone()))
                            .mono_code()
                            .text_color(p.mute)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(SharedString::from(text))
                            .test_support(),
                    )
            };
        let remote = match &info.url {
            Some(url) => format!("{} · {}", info.remote, short_remote(url, &self.folder)),
            None => "local only".to_owned(),
        };
        // The form holds what was saved last; the repository's reading may be older.
        let declared = form
            .and_then(|form| form.declared.as_ref())
            .or(info.forge.as_ref());
        let forge: gpui_kit::AnyElement = match form {
            Some(form) if form.proposed() => {
                let proposal = form.proposal.clone().expect("proposed");
                let said = format!(
                    "{} on {}?",
                    proposal.repository(),
                    ForgeKind::of(&proposal).label()
                );
                let used = path.clone();
                div()
                    .w(relative(0.41))
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().text_small().text_color(p.faint).child("Forge"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(space::SM)
                            .child(
                                div()
                                    .id(id("forge"))
                                    .reads(SharedString::from(said.clone()))
                                    .flex_1()
                                    .min_w_0()
                                    .mono_code()
                                    .text_color(p.run)
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(SharedString::from(said))
                                    .test_support(),
                            )
                            .child(hoverable(
                                div()
                                    .id(id("use"))
                                    .aria_label("Use")
                                    .flex_none()
                                    .px(space::SM)
                                    .rounded(radius::SMALL)
                                    .border_1()
                                    .border_color(p.line2)
                                    .text_small()
                                    .medium()
                                    .text_color(p.text)
                                    .cursor_pointer()
                                    .child("Use")
                                    .presses(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                        cx.stop_propagation();
                                        this.use_proposal(&used, cx)
                                    })),
                                move |d, t| d.bg(p.hover.opacity(t)),
                            )),
                    )
                    .into_any_element()
            }
            Some(RepositoryForm {
                declared: Some(forge),
                disagrees: Some(why),
                ..
            }) => div()
                .w(relative(0.41))
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().text_small().text_color(p.faint).child("Forge"))
                .child(
                    div()
                        .id(id("forge"))
                        .reads(SharedString::from(forge_said(forge)))
                        .mono_code()
                        .text_color(p.fail)
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(SharedString::from(format!("{} · {why}", forge_said(forge))))
                        .test_support(),
                )
                .into_any_element(),
            _ => {
                match declared {
                    None => value(
                        id("forge"),
                        id("forge-label"),
                        "Forge",
                        "None".to_owned(),
                        0.41,
                    )
                    .into_any_element(),
                    Some(forge) => {
                        // The repository on the forge is said only when the remote does not
                        // lead to it already.
                        let from_remote = form
                            .and_then(|form| form.proposal.as_ref())
                            .is_some_and(|proposal| proposal == forge);
                        let head = if from_remote {
                            ForgeKind::of(forge).label().to_owned()
                        } else {
                            forge_said(forge)
                        };
                        let kind = ForgeKind::of(forge);
                        ProgramValue::new(
                            id("forge"),
                            id("forge-label"),
                            "Forge",
                            Some(head),
                            kind.program().unwrap_or_default(),
                            self.programs.read(cx).repository(&path),
                        )
                        .width(0.41)
                        .into_any_element()
                    }
                }
            }
        };
        let programs = self.programs.read(cx);
        // A read that never succeeded is said on the line of each program the page needs.
        let state = programs.repository(&path).cloned().or_else(|| {
            let program = ForgeKind::of(declared?).program()?;
            programs.is_unread().then(|| ProgramState::unread(program))
        });
        let block = program_block(
            &format!("repository-program-{path}"),
            state.as_ref(),
            &self.shell,
            &self.programs,
            cx,
        );
        div()
            .mt(step::TIGHT)
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .gap(space::LG)
                    .child(value(
                        id("base"),
                        id("base-label"),
                        "Starts from",
                        base_said(info),
                        0.22,
                    ))
                    .child(value(
                        id("remote"),
                        id("remote-label"),
                        "Remote",
                        remote,
                        0.37,
                    ))
                    .child(forge),
            )
            .child(block)
    }

    fn repository_row(&mut self, row: &RepositoryRow, cx: &mut Context<Self>) -> ListRow {
        let p = palette(cx);
        match row {
            RepositoryRow::Known(info) => {
                let label = repository_label(&self.name, &info.path);
                let menu = self.repository_menu(&info.path, cx);
                let path = info.path.clone();
                let mut row = ListRow::new(
                    ElementId::Name(format!("repository-{}", info.path).into()),
                    SharedString::from(label),
                )
                .mono()
                .leading(icon(Icon::Folder).size(px(15.)).text_color(p.faint))
                .below(self.values(info, cx))
                .more(menu)
                .on_click(
                    cx.listener(move |this, _, window, cx| this.open_repository(&path, window, cx)),
                );
                let depends_on = self
                    .forms
                    .iter()
                    .find(|form| form.path == info.path)
                    .map(|form| {
                        let labels: Vec<_> = form
                            .depends_on
                            .iter()
                            .map(|path| repository_label(&self.name, path))
                            .collect();
                        labels.join(", ")
                    })
                    .unwrap_or_default();
                if !depends_on.is_empty() {
                    row = row.detail(SharedString::from(format!("depends on {depends_on}")));
                }
                if !info.found {
                    row = row.tag("not in the folder");
                }
                let shown = Dialog::Repository(info.path.clone());
                said_opening(row, self.next.on(cx) == Some(&shown))
            }
            RepositoryRow::Found(path) => {
                let label = repository_label(&self.name, path);
                let adding = self.repositories.read(cx).is_adding(path);
                let busy = self.repositories.read(cx).is_busy();
                let (added, repositories) = (path.clone(), self.repositories.downgrade());
                ListRow::new(
                    ElementId::Name(format!("found-repository-{path}").into()),
                    SharedString::from(format!("{label}/")),
                )
                .mono()
                .leading(icon(Icon::Folder).size(px(15.)).text_color(p.line2))
                .detail("found in the folder")
                .trailing(
                    Button::secondary(
                        ElementId::Name(format!("add-repository-{path}").into()),
                        if adding { "Adding…" } else { "Add" },
                    )
                    .leading(Icon::Plus)
                    .disabled(busy)
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        repositories
                            .update(cx, |section, cx| section.add(&added, cx))
                            .ok();
                    }),
                )
            }
        }
    }

    /// The rows follow the repositories as they were last read.
    fn sync_repositories(&mut self, cx: &mut Context<Self>) {
        let read = self.repositories.read(cx).repositories().cloned();
        // A row says its forge, which only the settings' read knows: the list waits for it.
        if let Some(read) = read.as_ref().filter(|_| self.has_read_settings()) {
            let now = cx.background_executor().now();
            let rows = read
                .listed
                .iter()
                .map(|info| (info.path.clone(), RepositoryRow::Known(info.clone())))
                .chain(
                    read.new
                        .iter()
                        .map(|path| (format!("found:{path}"), RepositoryRow::Found(path.clone()))),
                );
            self.repository_rows.sync(rows, now, cx.reduce_motion());
        }
    }

    fn repositories_section(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_repositories(cx);
        let read = self.repositories.read(cx).repositories().cloned();
        let drawn: Vec<_> = self
            .repository_rows
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        let mut list = ListCard::new("repository-list");
        for (key, placement, row) in drawn {
            let row = self.repository_row(&row, cx);
            list = list.item(
                ElementId::Name(format!("repository-item-{key}").into()),
                placement,
                row,
            );
        }
        let count = read.as_ref().map_or(0, |read| read.listed.len());
        let problem = self
            .repositories
            .read(cx)
            .problem()
            .map(|why| SharedString::from(why.to_owned()));
        // The folder is the only repository: the section does not read as a list of one.
        let alone = read.as_ref().is_some_and(|read| {
            let paths: Vec<_> = read.listed.iter().map(|info| info.path.clone()).collect();
            only_at_root(&paths)
        });
        let none = read
            .as_ref()
            .is_some_and(|read| read.listed.is_empty() && read.new.is_empty());
        let section = Section::new("repositories", "Repositories")
            .when(!alone, |section| section.count(count.to_string()))
            .sentence(if alone {
                "The project folder is the repository."
            } else {
                "The git repositories of the project. Each workspace gets its own copy of each."
            })
            .child(section_blocks(
                "repositories-blocks",
                !self.repository_rows.is_empty() || none || problem.is_some(),
                space::MD,
                stack(space::MD)
                    .child(
                        presence(
                            "repository-list-block",
                            !self.repository_rows.is_empty(),
                            list,
                        )
                        .space(space::MD),
                    )
                    .child(
                        presence(
                            "no-repositories-block",
                            none,
                            EmptyLine::new(
                                "no-repositories",
                                Icon::Folder,
                                "No git repository in this folder yet. Flottille looks again \
                                 when you come back.",
                            ),
                        )
                        .space(space::MD),
                    )
                    .child(problem_line("repositories-problem", problem, space::MD, cx)),
            ));
        // Adding a second repository (or removing the last other) changes the section's words:
        // it fades back in rather than swapping them at once.
        changing(
            "repositories-framing",
            if alone { "alone" } else { "several" },
            move |_| section.into_any_element(),
        )
    }

    /// The branches of the project's workspaces: the prefix, a field with its Save, empty
    /// allowed, then the format every branch must match.
    fn branches_section(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let id = |part: &str| ElementId::Name(format!("branch-prefix-{part}-{}", self.name).into());
        let kept = self.branch_prefix.clone().unwrap_or_default();
        let warning = Self::refused_by_format(kept.trim(), &self.branch_format, cx);
        let edit = Button::secondary(id("edit"), "Edit")
            .disabled(self.branch_prefix.is_none() || self.unread.holds(PREFIX_SAVED, cx))
            .on_click(cx.listener(|this, _, window, cx| this.edit_branch_prefix(window, cx)));
        Section::new(format!("branches-section-{}", self.name), "Branches")
            .sentence("How new workspaces name their branch.")
            .child(
                Field::new(
                    id("field"),
                    "Prefix",
                    value_row(id, &kept, "None", edit, cx),
                )
                .hint(Self::prefix_said(&kept))
                .warning(warning),
            )
            .child(self.branch_format.clone())
    }

    /// What a prefix gives a new workspace's branch.
    fn prefix_said(prefix: &str) -> String {
        match prefix.trim() {
            "" => "New workspaces get <name>.".to_owned(),
            prefix => format!("New workspaces get {prefix}/<name>."),
        }
    }

    /// The branch prefix's dialog, drawn beside the settings' modal: open while editing.
    fn branch_prefix_dialog(this: &Entity<Self>, window: &mut Window, cx: &mut App) -> AnyElement {
        let s = this.read(cx);
        let name = s.name.clone();
        let id = |part: &str| ElementId::Name(format!("branch-prefix-{part}-{name}").into());
        let open = s.prefix_form.is_open();
        let closed = this.downgrade();
        let modal = crate::dialogs::modal_of(id("dialog"), "Branch prefix", open, this, cx)
            .on_close(move |_, cx| {
                closed
                    .update(cx, |this, cx| this.close_branch_prefix(cx))
                    .ok();
            })
            .sentence("How new workspaces name their branch.");
        let s = this.read(cx);
        // Made as it opens (`edit_branch_prefix`): a dialog never opened has nothing to show.
        let Some(field) = s.prefix_field.clone() else {
            return modal.into_any_element();
        };
        let typed = s.branch_prefix_typed(cx);
        let warning = Self::refused_by_format(typed.trim(), &s.branch_format, cx);
        modal
            .child(
                Field::new(
                    id("input-field"),
                    "Prefix",
                    field_frame(id("input"), &field, cx),
                )
                .optional()
                .hint(Self::prefix_said(&typed))
                .warning(warning)
                .error(s.prefix_error.clone()),
            )
            .action(
                Button::primary(id("save"), "Save")
                    .disabled(!s.branch_prefix_savable(cx))
                    .on_click(
                        window.listener_for(this, |this, _, _, cx| this.save_branch_prefix(cx)),
                    ),
            )
            .into_any_element()
    }

    /// The warning of a prefix the saved branch format refuses: the branch a new workspace gets
    /// by default, `<prefix>/` and a ticket's name, does not match it.
    fn refused_by_format(
        prefix: &str,
        format: &Entity<Convention>,
        cx: &App,
    ) -> Option<SharedString> {
        let format = format.read(cx).saved().unwrap_or_default();
        (!prefix.is_empty()
            && !format.is_empty()
            && !branch_matches(format, &format!("{prefix}/ABC-1-example")))
        .then(|| {
            SharedString::from(format!(
                "New workspaces get {prefix}/…, which the branch format refuses."
            ))
        })
    }

    fn tracker_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let kind = TrackerKind::of(self.tracker.as_ref());
        let detail = match &self.tracker {
            None => "workspaces are not linked to a ticket".to_owned(),
            Some(ProjectTracker::Github { repository }) => format!(
                "of {} · a ticket is #123",
                repository_label(&self.name, repository)
            ),
            Some(ProjectTracker::Jira { site, projects, .. }) => {
                let key = projects.first().map_or("ABC", String::as_str);
                format!("{site} · {} · a ticket is {key}-123", projects.join(", "))
            }
        };
        let programs = self.programs.read(cx);
        let state = programs.tracker().cloned().or_else(|| {
            let program = kind.program()?;
            programs.is_unread().then(|| ProgramState::unread(program))
        });
        let block = program_block(
            "tracker-program",
            state.as_ref(),
            &self.shell,
            &self.programs,
            cx,
        );
        // The program its tickets are read with, said as a repository's forge says it.
        let reads_with = kind.program().map(|program| {
            ProgramValue::new(
                "tracker-program-value",
                "tracker-program-value-label",
                "Reads with",
                None,
                program,
                programs.tracker(),
            )
        });
        let row = ListRow::new("tracker-row", kind.label())
            .leading(icon(glyphs::TICKET).size(px(15.)).text_color(p.faint))
            .detail(SharedString::from(detail))
            .below(
                div()
                    .mt(step::TIGHT)
                    .flex()
                    .flex_col()
                    .children(reads_with)
                    .child(block),
            )
            .on_click(cx.listener(|this, _, window, cx| this.open_tracker(window, cx)));
        let row = said_opening(row, self.next.on(cx) == Some(&Dialog::Tracker));
        Section::new("tracker", "Tracker")
            .sentence("Where the project's tickets come from.")
            // A skeleton stands for the row until the project's file is read.
            .child(awaiting(
                "tracker-waiting",
                !self.loaded && self.error.is_none(),
                Skeleton::new("tracker-skeleton").h(px(56.)),
                Field::new(
                    "tracker-tickets-from",
                    "Tickets from",
                    ListCard::new("tracker-list").row(row),
                ),
            ))
    }

    /// The base branches of the repository's dialog: a list of branches in order of preference
    /// (moved, removed, and added from the line under it).
    fn base_field(&self, this: WeakEntity<Self>, branch: &Entity<InputState>, cx: &App) -> Field {
        let now = cx.background_executor().now();
        self.base_rows.borrow_mut().sync(
            self.bases.iter().map(|base| (base.clone(), base.clone())),
            now,
            cx.reduce_motion(),
        );
        let drawn: Vec<_> = self
            .base_rows
            .borrow()
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        let p = palette(cx);
        let last = self.bases.len().saturating_sub(1);
        let mut list = ListCard::new("base-list");
        for (key, placement, branch_name) in drawn {
            let at = self.bases.iter().position(|base| *base == key);
            let button = |id: &str, glyph: Icon, tooltip: &'static str, enabled: bool| {
                Button::icon(format!("base-{id}-{branch_name}"), glyph, tooltip).disabled(!enabled)
            };
            let (up, down, remove) = (this.clone(), this.clone(), this.clone());
            let buttons = div()
                .flex()
                .items_center()
                .gap(space::XS)
                .child(
                    button(
                        "up",
                        Icon::ChevronUp,
                        "Move up",
                        at.is_some_and(|at| at > 0),
                    )
                    .on_click(move |_, _, cx| {
                        up.update(cx, |this, cx| {
                            if let Some(at) = at {
                                this.move_base(at, at.saturating_sub(1), cx)
                            }
                        })
                        .ok();
                    }),
                )
                .child(
                    button(
                        "down",
                        Icon::Chevron,
                        "Move down",
                        at.is_some_and(|at| at < last),
                    )
                    .on_click(move |_, _, cx| {
                        down.update(cx, |this, cx| {
                            if let Some(at) = at {
                                this.move_base(at, at + 1, cx)
                            }
                        })
                        .ok();
                    }),
                )
                .child(
                    button("remove", Icon::Close, "Remove", at.is_some()).on_click(
                        move |_, _, cx| {
                            remove
                                .update(cx, |this, cx| {
                                    if let Some(at) = at {
                                        this.remove_base(at, cx)
                                    }
                                })
                                .ok();
                        },
                    ),
                );
            let row = ListRow::new(
                ElementId::Name(format!("base-row-{branch_name}").into()),
                SharedString::from(branch_name.clone()),
            )
            .mono()
            .leading(icon(Icon::Branch).size(px(15.)).text_color(p.faint))
            .detail(if at == Some(0) {
                "first choice"
            } else {
                "if none above"
            })
            .trailing(buttons);
            list = list.item(
                ElementId::Name(format!("base-item-{key}").into()),
                placement,
                row,
            );
        }
        let add = Button::secondary("base-add", "Add")
            .leading(Icon::Plus)
            .on_click(move |_, window, cx| {
                this.update(cx, |this, cx| this.add_base(window, cx)).ok();
            });
        let control = stack(space::SM)
            .child(presence("base-list-block", !self.bases.is_empty(), list).space(space::SM))
            .child(
                presence(
                    "base-empty-block",
                    self.bases.is_empty(),
                    EmptyLine::new(
                        "base-empty",
                        Icon::Branch,
                        "No base branch: add one, a workspace starts from it.",
                    ),
                )
                .space(space::SM),
            )
            .child(spaced(
                space::SM,
                div()
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    // A branch's name is a few words: its field as wide as what it holds (#1689).
                    .child(div().flex_1().max_w(space::SHORT_FIELD).child(boxed(
                        "base-branch",
                        Input::new(branch),
                        cx,
                    )))
                    .child(add),
            ));
        Field::new("base-field", "Base branches", control)
            .hint("A new workspace starts from the first of these branches the remote has.")
            .error(self.base_error.clone())
    }

    /// The other repositories of the project, in a picker of chips: the ones this repository
    /// depends on, in the order they were added.
    fn depends_picker(
        &self,
        path: &str,
        search: &Entity<InputState>,
        this: WeakEntity<Self>,
        cx: &App,
    ) -> gpui_kit::AnyElement {
        let p = palette(cx);
        let others: Vec<_> = self.forms.iter().filter(|form| form.path != path).collect();
        let options: Vec<ChipOption> = others
            .iter()
            .map(|form| {
                let remote = match &form.url {
                    Some(url) => short_remote(url, &self.folder),
                    None => "local only".to_owned(),
                };
                ChipOption::new(form.path.clone(), repository_label(&self.name, &form.path))
                    .detail(remote)
            })
            .collect();
        let hint = match others.is_empty() {
            true => "The project has no other repository.",
            false => {
                "Prepared and merged first. A repository never depends on itself or on one \
                      that depends on it."
            }
        };
        let picker = ChipPicker::new(
            "depends-on",
            "Depends on",
            search,
            options,
            self.depends.iter().cloned().map(SharedString::from),
        )
        .placeholder("Add a repository…")
        .on_change(move |keys, _, cx| {
            let depends = keys.iter().map(ToString::to_string).collect();
            this.update(cx, |this, cx| this.set_dependencies(depends, cx))
                .ok();
        });
        div()
            .id("depends-field")
            .flex()
            .flex_col()
            .gap(space::SM)
            .child(picker)
            .child(
                div()
                    .id("depends-field-hint")
                    .text_detail()
                    .text_color(p.faint)
                    .child(hint)
                    .test_support(),
            )
            .test_support()
            .into_any_element()
    }

    /// Whether its agents' runs may open windows on the user's screen: the user's alone.
    fn windows_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        Section::new(format!("windows-section-{}", self.name), "Windows")
            .sentence("What its agents' runs may show on your screen.")
            .child(
                Switch::new(
                    "project-windows",
                    self.windows,
                    "Agents may open windows on my screen",
                )
                .hint(WINDOWS_HINT)
                .on_click(move |_, _, cx| {
                    this.update(cx, |this, cx| this.toggle_windows(cx)).ok();
                }),
            )
    }

    /// What a merge of this repository's pull requests does with their branch.
    fn delete_branch_switch(&self, this: WeakEntity<Self>) -> Switch {
        Switch::new(
            "delete-branch-on-merge",
            self.delete_branch,
            "Delete the branch after merging",
        )
        .hint(
            "A merge by an agent deletes the pull request's branch on the forge, unless the \
             workspace resumed a branch that already existed.",
        )
        .on_click(move |_, _, cx| {
            this.update(cx, |this, cx| this.toggle_delete_branch(cx))
                .ok();
        })
    }

    /// The dialog of a repository or of the tracker, made from the page read: it writes nothing
    /// of it (#2019).
    fn dialog_modal(section: &Entity<Self>, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let s = section.read(cx);
        let (title, sentence) = match s.dialog.on() {
            Some(Dialog::Repository(path)) => {
                let label = repository_label(&s.name, path);
                let form = s.forms.iter().find(|form| &form.path == path);
                let place = if path == "." {
                    "The project folder itself".to_owned()
                } else {
                    format!("{path}/ in the project folder")
                };
                let remote = match form {
                    Some(RepositoryForm {
                        url: Some(url),
                        remote,
                        ..
                    }) => format!("; its remote {remote} is {}", short_remote(url, &s.folder)),
                    Some(form) => format!("; it has no remote {}", form.remote),
                    None => String::new(),
                };
                (format!("Repository {label}"), format!("{place}{remote}."))
            }
            Some(Dialog::Tracker) | None => (
                "Tracker".to_owned(),
                "Where the project's tickets are.".to_owned(),
            ),
        };
        let open = s.dialog.is_open();
        let closed = section.downgrade();
        let modal = crate::dialogs::modal_of("settings-modal", title, open, section, cx)
            .sentence(sentence)
            .on_close(move |_, cx| {
                closed.update(cx, |this, cx| this.close_dialog(cx)).ok();
            });
        let s = section.read(cx);
        let p = palette(cx);
        let Some(fields) = s.fields.clone() else {
            return modal;
        };
        // Made before the lines that borrow `cx` for as long as they live.
        let lists = match s.dialog.on().cloned() {
            Some(Dialog::Repository(path)) => {
                let bases = s.base_field(section.downgrade(), &fields.branch, cx);
                Some((
                    bases,
                    s.depends_picker(&path, &fields.depends, section.downgrade(), cx),
                    s.delete_branch_switch(section.downgrade()),
                ))
            }
            _ => None,
        };
        let worklog = s.key_field(section.downgrade(), &fields, cx);
        let error = problem_line("settings-modal-error", s.dialog_error.clone(), px(0.), cx);
        let save = Button::primary("save-settings-modal", "Save")
            .disabled(s.unread.is_saving(cx))
            .on_click(
                window.listener_for(section, |this, _, window, cx| this.save_dialog(window, cx)),
            );
        match s.dialog.on().cloned() {
            None => modal,
            Some(Dialog::Repository(path)) => {
                let form = s.forms.iter().find(|form| form.path == path).cloned();
                let options = ForgeKind::ALL
                    .into_iter()
                    .map(|kind| SelectOption::new(kind.word(), kind.label()).line(kind.line()));
                let chosen = ForgeKind::ALL
                    .iter()
                    .position(|kind| *kind == s.forge_kind)
                    .unwrap_or(0);
                let this = section.downgrade();
                let select =
                    Select::new("forge-kind", options, chosen).on_choose(move |index, _, cx| {
                        this.update(cx, |this, cx| this.choose_forge(ForgeKind::ALL[index], cx))
                            .ok();
                    });
                let from_remote = form.as_ref().is_some_and(|form| {
                    form.declared.is_none()
                        && form
                            .proposal
                            .as_ref()
                            .is_some_and(|proposal| ForgeKind::of(proposal) == s.forge_kind)
                });
                let hint = if from_remote {
                    format!(
                        "From the remote {}: saved only once you save.",
                        form.as_ref().map_or("origin", |form| form.remote.as_str())
                    )
                } else {
                    format!("As {}.", s.forge_kind.shape())
                };
                let disagrees = form.as_ref().and_then(|form| form.disagrees.clone());
                let (bases, depends, delete_branch) =
                    lists.expect("made for a repository's dialog");
                modal
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(space::LG)
                            .child(
                                Section::new("settings-section-branches", "Branches")
                                    .sentence(
                                        "Where a workspace starts from, and what a merge does \
                                         with the branch.",
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(space::LG)
                                            .child(bases)
                                            .child(delete_branch),
                                    ),
                            )
                            .child(depends)
                            .child(
                                Section::new("settings-section-forge", "Pull requests")
                                    .sentence(
                                        "Where the repository's pull requests are read and \
                                         opened.",
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .child(Field::new("forge-kind-field", "Forge", select))
                                            .child(
                                presence(
                                    "forge-host-block",
                                    s.forge_kind == ForgeKind::BitbucketDataCenter,
                                    Field::new(
                                        "forge-host-field",
                                        "Host",
                                        boxed("forge-host", Input::new(&fields.host), cx),
                                    ),
                                )
                                .space(space::LG),
                            )
                            .child(
                                presence(
                                    "forge-repository-block",
                                    s.forge_kind != ForgeKind::None,
                                    Field::new(
                                        "forge-repository-field",
                                        "Repository on the forge",
                                        boxed(
                                            "forge-repository",
                                            Input::new(&fields.repository),
                                            cx,
                                        ),
                                    )
                                    .hint(hint),
                                )
                                .space(space::LG),
                            )
                            .child(
                                presence_of(
                                    "forge-disagrees-block",
                                    disagrees.map(|why| {
                                        SharedString::from(format!(
                                            "The forge declared is refused until it agrees: {why}."
                                        ))
                                    }),
                                    move |said| {
                                        div()
                                            .id("forge-disagrees")
                                            .text_detail()
                                            .text_color(p.wait_ink())
                                            .child(said)
                                            .test_support()
                                            .into_any_element()
                                    },
                                )
                                .space(space::LG),
                            ),
                                    ),
                            ),
                    )
                    .kept(error)
                    .action(save)
            }
            Some(Dialog::Tracker) => {
                let options = TrackerKind::ALL
                    .into_iter()
                    .map(|kind| SelectOption::new(kind.word(), kind.label()).line(kind.line()));
                let chosen = TrackerKind::ALL
                    .iter()
                    .position(|kind| *kind == s.tracker_kind)
                    .unwrap_or(0);
                let this = section.downgrade();
                let select =
                    Select::new("tracker-kind", options, chosen).on_choose(move |index, _, cx| {
                        this.update(cx, |this, cx| {
                            this.choose_tracker(TrackerKind::ALL[index], cx)
                        })
                        .ok();
                    });
                let paths = s.github_paths();
                let chosen_path = s
                    .tracker_repository
                    .as_ref()
                    .and_then(|path| paths.iter().position(|p| p == path))
                    .unwrap_or(0);
                let forges: HashMap<String, String> = s
                    .forms
                    .iter()
                    .filter_map(|form| {
                        Some((
                            form.path.clone(),
                            form.declared.as_ref()?.repository().to_owned(),
                        ))
                    })
                    .collect();
                let repositories = paths.iter().map(|path| {
                    SelectOption::new(
                        SharedString::from(path.clone()),
                        SharedString::from(format!(
                            "{} · {}",
                            repository_label(&s.name, path),
                            forges.get(path).cloned().unwrap_or_default()
                        )),
                    )
                });
                let this = section.downgrade();
                let picked = paths.clone();
                let repository = Select::new("tracker-repository", repositories, chosen_path)
                    .on_choose(move |index, _, cx| {
                        let path = picked[index].clone();
                        this.update(cx, |this, cx| this.choose_tracker_repository(path, cx))
                            .ok();
                    });
                let github = if paths.is_empty() {
                    div()
                        .id("tracker-no-github")
                        .text_detail()
                        .text_color(p.wait_ink())
                        .child(
                            "No repository of the project is on GitHub: give one its forge in \
                             Repositories first.",
                        )
                        .test_support()
                        .into_any_element()
                } else {
                    Field::new("tracker-repository-field", "Of the repository", repository)
                        .hint("A ticket is an issue number: #123.")
                        .into_any_element()
                };
                modal
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(Field::new("tracker-kind-field", "Tickets", select))
                            .child(
                                presence(
                                    "tracker-github-block",
                                    s.tracker_kind == TrackerKind::Github,
                                    github,
                                )
                                .space(space::LG),
                            )
                            .child(
                                presence(
                                    "tracker-jira-block",
                                    s.tracker_kind == TrackerKind::Jira,
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(space::LG)
                                        .child(Field::new(
                                            "tracker-site-field",
                                            "Site",
                                            boxed("tracker-site", Input::new(&fields.site), cx),
                                        ))
                                        .child(
                                            Field::new(
                                                "tracker-keys-field",
                                                "Project keys",
                                                boxed_short("tracker-keys", Input::new(&fields.keys), cx),
                                            )
                                            .hint(
                                                "A ticket is a key of one of these projects (ABC-123), read \
                                                 with acli when it is signed in to this site.",
                                            ),
                                        )
                                        .child(worklog),
                                )
                                .space(space::LG),
                            )
                    )
                    .kept(error)
                    .action(save)
            }
        }
    }

    /// The tracker's key (`docs/vault.md`, "Feature keys"): the account and the masked key, the
    /// key's state beside them, and "Lend it to agents too", which makes a vault entry of it.
    fn key_field(
        &self,
        this: WeakEntity<Self>,
        fields: &Fields,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let p = palette(cx);
        let state = self.tracker_key_state().to_owned();
        let set = state != "missing";
        let states = [
            ("set", "Set", p.ok),
            ("missing", "Missing", p.mute),
            ("refused", "Refused by Jira", p.fail),
        ];
        let mut said = div().flex().flex_col();
        for (name, text, ink) in states {
            said = said.child(presence(
                SharedString::from(format!("tracker-key-state-{name}")),
                state == name,
                div()
                    .id(SharedString::from(format!("tracker-key-{name}")))
                    .reads(SharedString::from(format!("Key: {text}")))
                    .text_detail()
                    .text_color(ink)
                    .child(format!("Key: {text}"))
                    .test_support(),
            ));
        }
        let uses = self.lend_uses(cx);
        let lend_use = self.lend_use.min(uses.len().saturating_sub(1));
        let chosen = this.clone();
        let lend_for = match uses.is_empty() {
            true => div()
                .id("tracker-lend-none")
                .reads(NO_CONNECTION)
                .text_detail()
                .text_color(p.mute)
                .child(NO_CONNECTION)
                .test_support()
                .into_any_element(),
            false => Field::new(
                "tracker-lend-use-field",
                "For",
                Select::new(
                    "tracker-lend-use",
                    uses.iter().map(|bound| {
                        let said =
                            flottille_core::vault::use_said(bound).unwrap_or_else(|| bound.clone());
                        SelectOption::new(SharedString::from(bound.clone()), said)
                    }),
                    lend_use,
                )
                .on_choose(move |index, _, cx| {
                    chosen
                        .update(cx, |this, cx| this.choose_lend_use(index, cx))
                        .ok();
                }),
            )
            .into_any_element(),
        };
        let lend = div()
            .flex()
            .flex_col()
            .gap(space::SM)
            .child(Field::new(
                "tracker-lend-name-field",
                "Entry name",
                boxed("tracker-lend-name", Input::new(&fields.lend_name), cx),
            ))
            .child(lend_for)
            .child(
                div()
                    .id("tracker-lend-note")
                    .reads(LEND_NOTE)
                    .text_detail()
                    .text_color(p.mute)
                    .child(LEND_NOTE)
                    .test_support(),
            );
        let key_hint = match set {
            true => "Leave empty to keep the current key. Kept by your keyring, never shown again.",
            false => "A Jira API token. Kept by your keyring, never shown again.",
        };
        // The block that comes and goes holds its own space: its parent column has no gap, so
        // what is always there is spaced by the column inside it.
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space::SM)
                    .child(
                        Field::new(
                            "tracker-account-field",
                            "Account",
                            boxed("tracker-account", Input::new(&fields.account), cx),
                        )
                        .hint("Your Jira account's e-mail: Jira's API takes it with the key."),
                    )
                    .child(
                        Field::new(
                            "tracker-key-field",
                            "Key",
                            boxed("tracker-key", Input::new(&fields.key), cx),
                        )
                        .hint(key_hint),
                    )
                    .child(said)
                    .child(
                        div().flex().child(hoverable(
                            div()
                                .id("tracker-lend")
                                .aria_label("Lend it to agents too")
                                .aria_expanded(self.lend_open)
                                .text_detail()
                                .text_color(p.run)
                                .cursor_pointer()
                                .child("Lend it to agents too")
                                .presses(move |_: &ClickEvent, _, cx| {
                                    this.update(cx, |this, cx| this.toggle_lend(cx)).ok();
                                }),
                            move |link, t| link.bg(p.hover.opacity(t)),
                        )),
                    ),
            )
            .child(presence("tracker-lend-block", self.lend_open, lend).space(space::LG))
    }

    /// Where it was opened at, from the project page.
    pub fn revealed(&self) -> Option<&Reveal> {
        self.revealed.as_ref()
    }

    /// The machine whose page this is (`None`: this one).
    pub fn machine(&self) -> Option<&str> {
        self.shell.machine()
    }

    /// Its file was edited, by hand or from elsewhere: all it says is read again. What is typed in a
    /// dialog open stays.
    pub(crate) fn read_all(&mut self, cx: &mut Context<Self>) {
        let read = Command::ReadProjectSettings(self.name.clone());
        crate::commands::perform_later(&self.shell, read, cx);
        self.repositories.update(cx, |section, cx| section.read(cx));
        self.programs.update(cx, |checks, cx| checks.reread(cx));
        self.commands.update(cx, |section, cx| section.read(cx));
        self.skills.update(cx, |section, cx| section.read(cx));
        self.tasks.update(cx, |section, cx| section.read(cx));
        self.setup.update(cx, |section, cx| section.read(cx));
        self.commit_checks
            .update(cx, |section, cx| section.read(cx));
        self.memory.update(cx, |section, cx| section.read(cx));
        self.rules.update(cx, |rules, cx| rules.read(cx));
        self.workspaces.update(cx, |section, cx| section.read(cx));
    }

    /// Reads what the Repositories tab shows again, in silence: the programs its forges and
    /// tracker need and the repositories of the folder. Asked when the tab opens and each time
    /// the window takes the focus back while it is shown; nothing while another tab is.
    fn read_again(&mut self, cx: &mut Context<Self>) {
        let shown = match self.subject {
            Some(subject) => matches!(subject, "repositories" | "tickets"),
            None => SECTIONS[self.tab.min(SECTIONS.len() - 1)].0 == "repositories",
        };
        if !shown {
            return;
        }
        self.programs.update(cx, |checks, cx| checks.refresh(cx));
        self.repositories.update(cx, |section, cx| section.read(cx));
    }

    /// Opened at a repository, the tracker, the tasks or a feature: their tab is the one chosen.
    pub fn reveal(&mut self, at: Reveal, cx: &mut Context<Self>) {
        let shown = self.tab;
        self.tab = at.entry();
        if self.tab != shown {
            self.read_again(cx);
        }
        if let Reveal::Feature(name) = &at {
            self.feature = Some(name.clone());
        }
        // The tab may already be shown, scrolled: the link says where it starts, or the section
        // it is about.
        match &at {
            Reveal::Tracker => {
                let at = REPOSITORIES_SECTIONS
                    .iter()
                    .position(|part| *part == "tracker")
                    .expect("a section of the tab");
                self.scroll_to = Some((
                    at,
                    cx.background_executor().now() + STAGGER * MAX_STAGGER as u32 + ENTER,
                ));
            }
            // A scroll to the tracker still under way is dropped: this tab starts at its top.
            _ => {
                self.scroll_to = None;
                self.scroll.set_offset(Point::default());
            }
        }
        self.revealed = Some(at);
        cx.notify();
    }

    /// What each tab counts, once its list is read: the repositories and the tasks.
    fn counts(&self, cx: &App) -> [Option<usize>; 7] {
        [
            self.repositories
                .read(cx)
                .repositories()
                .map(|read| read.listed.len()),
            None,
            self.tasks.read(cx).tasks().map(<[_]>::len),
            None,
            None,
            None,
            None,
        ]
    }

    /// The tab chosen: the index of its section in [`SECTIONS`].
    pub fn tab(&self) -> usize {
        self.tab
    }

    /// Chooses the tab of that section: it shows alone.
    pub fn choose(&mut self, entry: usize, cx: &mut Context<Self>) {
        // The section a link held is not the one of another tab.
        self.scroll_to = None;
        let entry = entry.min(SECTIONS.len() - 1);
        if self.tab != entry {
            self.tab = entry;
            forget_edit(cx);
            // A tab starts at its top, not where the former one was scrolled to.
            self.scroll.set_offset(Point::default());
            self.read_again(cx);
            cx.notify();
        }
    }

    /// The row of Features whose page is open.
    pub fn open_feature(&self) -> Option<&str> {
        self.feature.as_deref()
    }

    /// Opens the page of a row of Features, or goes back to the list.
    pub fn set_feature(&mut self, key: Option<String>, cx: &mut Context<Self>) {
        if self.feature != key {
            self.feature = key;
            forget_edit(cx);
            cx.notify();
        }
    }

    /// The rows follow the keys the project sees, once the vault was read.
    fn sync_vault(&mut self, cx: &mut Context<Self>) {
        if self.vault_read {
            let now = cx.background_executor().now();
            self.vault_rows.sync(
                self.vault_seen().into_iter().map(|e| (e.name.clone(), e)),
                now,
                cx.reduce_motion(),
            );
        }
    }

    /// The row of a key opens the vault's own form on it.
    fn opens_key(&self, key: &str, row: ListRow) -> ListRow {
        let (shell, name) = (self.shell.clone(), key.to_owned());
        row.on_click(move |_, window, cx| {
            shell
                .update(cx, |shell, cx| {
                    shell.replace_vault_entry_for(&name, window, cx)
                })
                .ok();
        })
    }

    /// The Vault tab: the entries the project sees, its own first, then every project's, each
    /// the row of Settings' Vault (never a value). "New entry" and a row open that page's own
    /// dialog, and the list follows the vault's changes as the daemon announces them.
    fn vault_tab(&mut self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        self.sync_vault(cx);
        let drawn: Vec<_> = self
            .vault_rows
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        let mut list = ListCard::new("project-vault-list");
        let vault = self.shell.upgrade().map(|shell| shell.read(cx).vault(cx));
        for (key, placement, entry) in drawn {
            let waits = vault
                .as_ref()
                .is_some_and(|vault| vault.read(cx).is_opening(&key, cx));
            let id = ElementId::Name(format!("project-vault-{key}").into());
            let row = crate::vault::entry_row(id, &entry, true, cx);
            let row = said_opening(self.opens_key(&key, row), waits);
            list = list.item(
                ElementId::Name(format!("project-vault-item-{key}").into()),
                placement,
                row,
            );
        }
        let (shell, project) = (self.shell.clone(), self.name.clone());
        Section::new("project-vault", "Vault")
            .when(self.vault_read, |section| {
                section.count(self.vault_rows.len().to_string())
            })
            .sentence(VAULT_SENTENCE)
            .action(
                Button::secondary("project-vault-add", "New entry")
                    .leading(Icon::Plus)
                    .on_click(move |_, window, cx| {
                        shell
                            .update(cx, |shell, cx| {
                                let prefill = VaultEntry {
                                    project: Some(project.clone()),
                                    ..VaultEntry::default()
                                };
                                shell.add_vault_entry(&prefill, None, window, cx)
                            })
                            .ok();
                    }),
            )
            .child(section_blocks(
                "project-vault-blocks",
                self.vault_read || !self.vault_rows.is_empty(),
                space::MD,
                stack(space::MD)
                    .child(
                        presence(
                            "project-vault-list-block",
                            !self.vault_rows.is_empty(),
                            list,
                        )
                        .space(space::MD),
                    )
                    .child(
                        presence(
                            "no-project-vault-block",
                            self.vault_read && self.vault_rows.is_empty(),
                            EmptyLine::new(
                                "no-project-vault",
                                Icon::Key,
                                "No entry this project sees yet. Add a secret its agents need, \
                                 such as a test account's login. In Ask and Auto they use it through \
                                 Flottille's tools without seeing it. In Full, a command they run \
                                 can read it.",
                            ),
                        )
                        .space(space::MD),
                    ),
            ))
            .into_any_element()
    }

    /// The Features tab: the parts that touch a project, each a row that opens its page in place
    /// of the list (`Subpage`); one that is off in Settings is a faded row in its place, its line
    /// a link to where it is turned on.
    fn features_tab(&mut self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let registry = self
            .shell
            .upgrade()
            .map(|shell| shell.read(cx).extensions().clone());
        let known = registry
            .as_ref()
            .is_none_or(|registry| registry.read(cx).is_known());
        let project = self.name.clone();
        let mut rows = Vec::new();
        if let Some(registry) = &registry {
            let registry = registry.read(cx);
            for listed in registry.project_rows() {
                rows.push((
                    listed.name.clone(),
                    crate::extensions::icon_named(&listed.icon),
                    listed.title.clone(),
                    if registry.switch_on(&listed.name, Some(&project)) {
                        "On"
                    } else {
                        "Off"
                    },
                    listed.line.clone(),
                    listed.enabled,
                ));
            }
        }
        let open = self
            .feature
            .clone()
            .filter(|key| rows.iter().any(|row| &row.0 == key && row.5));
        let this = cx.entity().downgrade();
        let shell = self.shell.clone();
        let mut subpage = Subpage::new("project-features", "Features")
            .open(open.as_deref())
            .on_open(move |key, _, cx| {
                this.update(cx, |this, cx| {
                    this.set_feature(key.map(|key| key.to_string()), cx)
                })
                .ok();
            })
            // A feature that is off in Settings is turned on there.
            .on_link(move |key, window, cx| {
                let at = crate::settings::Reveal::Feature(key.to_string());
                shell
                    .update(cx, |shell, cx| shell.open_settings_at(at, window, cx))
                    .ok();
            });
        for (key, icon, title, tag, line, enabled) in rows {
            subpage = subpage.entry(key.clone(), icon, title, tag, line);
            if !enabled {
                subpage = subpage.faded(key, "Off in Settings");
            }
        }
        if let Some(key) = open.clone() {
            subpage = subpage.page(self.feature_page(key, cx));
        }
        awaiting(
            "project-features-waiting",
            !known,
            Skeleton::new("project-features-skeleton").h(px(120.)),
            subpage,
        )
        .into_any_element()
    }

    /// The view of the page of a feature, made once; it observes this page and the registry.
    fn feature_page(&mut self, name: String, cx: &mut Context<Self>) -> Entity<FeaturePage> {
        if let Some(view) = self.feature_pages.get(&name) {
            return view.clone();
        }
        let page = cx.entity();
        let registry = self
            .shell
            .upgrade()
            .map(|shell| shell.read(cx).extensions().clone());
        let view = cx.new({
            let (weak, name) = (page.downgrade(), name.clone());
            move |cx| {
                cx.observe(&page, |_, _, cx| cx.notify()).detach();
                if let Some(registry) = &registry {
                    cx.observe(registry, |_, _, cx| cx.notify()).detach();
                }
                FeaturePage { page: weak, name }
            }
        });
        self.feature_pages.insert(name, view.clone());
        view
    }
}

/// A view that draws the page of a feature in this project, for the `Subpage` that holds it.
pub struct FeaturePage {
    page: WeakEntity<ProjectSettingsPage>,
    name: String,
}

impl Render for FeaturePage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(page) = self.page.upgrade() else {
            return div().into_any_element();
        };
        let project = page.read(cx).name.clone();
        page.read(cx)
            .shell
            .upgrade()
            .map(|shell| shell.read(cx).extensions().clone())
            .and_then(|registry| {
                crate::extensions::project_page(&registry, &self.name, &project, cx)
            })
            .unwrap_or_else(|| div().into_any_element())
    }
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// The folder as the header shows it: under the home folder, from `~`.
fn shown_folder(folder: &str) -> String {
    match std::env::var("HOME") {
        Ok(home) if !home.is_empty() => match folder.strip_prefix(&home) {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
            _ => folder.to_owned(),
        },
        _ => folder.to_owned(),
    }
}

/// What the settings say when no push an agent asks for is run: why, and what to do.
fn unlifted_said(why: &str) -> SharedString {
    SharedString::from(format!(
        "No push an agent asks for is run: it would run outside the sandbox, signed in as you, \
         and {why}. Push from a terminal of your own; flottille doctor says the same."
    ))
}

/// What the settings say when the user's SSH agent is lent to no push: why, and what to do.
fn unlent_said(why: &str) -> SharedString {
    SharedString::from(format!(
        "Pushes over SSH are refused: your SSH agent is lent to no push, since {why}. Fix that \
         and the next push is lent it again; flottille doctor says the same."
    ))
}

impl ProjectSettingsPage {
    /// Whose settings of the project these are, on the title's line (#1266): the machines that
    /// have it, this one first, each with its state; choosing one shows its settings of the
    /// project (`Shell::choose_machine`). None while the project is on one machine only.
    fn machine_chooser(
        this: &Entity<Self>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let shown = crate::machines::shown_machine(cx);
        let (name, shell, machine_menu) = {
            let page = this.read(cx);
            (page.name.clone(), page.shell.clone(), page.machine_menu)
        };
        let choices = shell
            .upgrade()
            .and_then(|shell| {
                let shell = shell.read(cx);
                let homes = shell.project_homes(&name);
                let machines = shell.machines().read(cx).machines()?;
                Some(crate::machines::project_choices(
                    machines,
                    &homes,
                    shown.as_deref(),
                ))
            })
            .unwrap_or_default();
        let (choices, present) =
            crate::machines::kept("project-settings-machine-kept", choices, window, cx);
        let chosen = choices
            .iter()
            .position(|choice| choice.name == shown)
            .unwrap_or(0);
        let page = this.downgrade();
        let toggle = page.clone();
        let picker = (!choices.is_empty()).then(|| {
            crate::machines::picker(
                "project-settings-machine",
                "project-settings-machine",
                &choices,
                chosen,
                machine_menu,
                move |_, cx| {
                    toggle
                        .update(cx, |page, cx| {
                            page.machine_menu = !page.machine_menu;
                            cx.notify();
                        })
                        .ok();
                },
                move |name, window, cx| {
                    page.update(cx, |page, cx| {
                        page.machine_menu = false;
                        cx.notify();
                    })
                    .ok();
                    shell
                        .update(cx, |shell, cx| shell.choose_machine(name, window, cx))
                        .ok();
                },
            )
        });
        let picker = div()
            .id("project-settings-machine-field")
            .reads("Settings of")
            .flex_none()
            .pl(space::LG)
            .children(picker)
            .test_support();
        // It narrows and fades away once the project is on one machine only, and widens in when
        // another machine comes to have it.
        crate::machines::narrowing(
            "project-settings-machine-fold",
            present,
            picker.into_any_element(),
            window,
            cx,
        )
    }
}

impl ProjectSettingsPage {
    /// What the page says of its read, and of the pushes, before all else: each line with its space
    /// under it inside its fold, which holds none while it says nothing (#1890).
    fn notices(&self, cx: &App) -> Div {
        let p = palette(cx);
        div()
            .flex()
            .flex_col()
            .child(presence_of(
                "project-settings-unread-block",
                (!self.obsolete.is_empty()).then(|| {
                    SharedString::from(format!(
                        "Some settings were not read: {}",
                        self.obsolete.join(", ")
                    ))
                }),
                move |line| {
                    div()
                        .pb(space::LG)
                        .child(
                            div()
                                .id("project-settings-unread")
                                .reads(line.clone())
                                .text_detail()
                                .text_color(p.wait_ink())
                                .child(line)
                                .test_support(),
                        )
                        .into_any_element()
                },
            ))
            .child(presence_of(
                "project-settings-unlent-block",
                // Where no push is run, the agent's lending to one is moot.
                match self.pushes_unlifted.as_deref() {
                    Some(why) => Some(unlifted_said(why)),
                    None => self.pushes_unlent.as_deref().map(unlent_said),
                },
                move |line| {
                    div()
                        .pb(space::LG)
                        .child(
                            div()
                                .id("project-settings-unlent")
                                .reads(line.clone())
                                .text_detail()
                                .text_color(p.wait_ink())
                                .child(line)
                                .test_support(),
                        )
                        .into_any_element()
                },
            ))
            .child(presence_of(
                "project-settings-error-block",
                self.error.clone().map(SharedString::from),
                move |error| {
                    div()
                        .pb(space::LG)
                        .child(
                            div()
                                .id("project-settings-error")
                                .text_detail()
                                .text_color(p.fail)
                                .child(error)
                                .test_support(),
                        )
                        .into_any_element()
                },
            ))
    }

    /// What the modal's header holds beside the project's name: its folder under it, and its
    /// menu and the machine's picker on its right. Made with the page read: the main area draws
    /// it and writes nothing of the page (#2019).
    pub fn modal_header(
        this: &Entity<Self>,
        window: &mut Window,
        cx: &mut App,
    ) -> (AnyElement, Vec<AnyElement>) {
        let p = palette(cx);
        let page = this.read(cx);
        let (folder, more) = (shown_folder(&page.folder), page.more.clone());
        let folder = SharedString::from(folder);
        let path = div()
            .id("project-settings-header-path")
            .reads(folder.clone())
            .mono_code()
            .text_color(p.mute)
            .overflow_hidden()
            .text_ellipsis()
            .whitespace_nowrap()
            .child(folder)
            .test_support()
            .into_any_element();
        let actions = Self::machine_chooser(this, window, cx)
            .into_iter()
            .chain(std::iter::once(more.into_any_element()))
            .collect();
        (path, actions)
    }
}

impl Render for ProjectSettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(subject) = self.subject {
            return crate::settings::frame::body(self, subject, window, cx);
        }
        let p = palette(cx);
        // A project's settings are a modal (#1145): its title, folder, menu and machine's picker
        // are the modal's header; what the page says of its read stays above the tabs.
        let header = self.notices(cx);
        if let Some((at, until)) = self.scroll_to {
            self.scroll.scroll_to_top_of_item(at);
            if cx.background_executor().now() < until {
                window.request_animation_frame();
            } else {
                self.scroll_to = None;
            }
        }
        let counts = self.counts(cx);
        // Only the tab shown is built: what it holds enters again as it is shown, and what a
        // section keeps (its rows' places) is kept by its own view.
        let core = self.tab.min(SECTIONS.len() - 1);
        let blocks: Vec<(&str, gpui_kit::AnyElement)> = match SECTIONS[core].0 {
            "repositories" => vec![
                (
                    "repositories",
                    self.repositories_section(cx).into_any_element(),
                ),
                ("tracker", self.tracker_section(cx).into_any_element()),
            ],
            "workspaces" => vec![
                ("workspaces", self.workspaces.clone().into_any_element()),
                ("branches", self.branches_section(cx).into_any_element()),
                ("setup", self.setup.clone().into_any_element()),
                ("teardown", self.teardown.clone().into_any_element()),
            ],
            "tasks" => vec![
                ("tasks", self.tasks.clone().into_any_element()),
                ("windows", self.windows_section(cx).into_any_element()),
            ],
            "instructions" => vec![
                ("rules", self.rules.clone().into_any_element()),
                ("title-rule", self.title_rule.clone().into_any_element()),
                ("commands", self.commands.clone().into_any_element()),
                ("skills", self.skills.clone().into_any_element()),
                ("checks", self.message_checks.clone().into_any_element()),
                (
                    "commit-checks",
                    self.commit_checks.clone().into_any_element(),
                ),
                (
                    "template",
                    self.pull_request_template.clone().into_any_element(),
                ),
                ("memory", self.memory.clone().into_any_element()),
            ],
            "vault" => vec![("vault", self.vault_tab(cx))],
            "notifications" => {
                let this = self.notifications.downgrade();
                let view = self.notifications.read(cx);
                vec![(
                    "notifications",
                    crate::notification_settings::project_section(view, this, cx)
                        .into_any_element(),
                )]
            }
            _ => vec![("features", self.features_tab(cx))],
        };
        let this = cx.entity().downgrade();
        let tabs = SECTIONS.iter().zip(counts).fold(
            Tabs::new("project-settings-tabs", "Sections", core),
            |tabs, ((key, label), count)| match count {
                Some(count) => tabs.counted(*key, *label, count.to_string()),
                None => tabs.tab(*key, *label),
            },
        );
        let tabs = tabs.on_choose(move |entry, _, cx| {
            this.update(cx, |this, cx| this.choose(entry, cx)).ok();
        });
        let project = self.name.clone();
        let key = |part: &str| ElementId::Name(format!("enter-settings-{project}-{part}").into());
        let column = |element: gpui_kit::AnyElement| {
            div()
                .w_full()
                .max_w(space::COLUMN)
                .flex_none()
                .child(element)
        };
        // The header and the tabs stay in place; the section under them scrolls.
        let top = div()
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .child(column(enter(key("header"), 0, header).into_any_element()))
            .child(column(enter(key("tabs"), 1, tabs).into_any_element()));
        // Each section of the tab enters as it is shown (its state is dropped while it is not
        // drawn, so it plays again), one after the other, after the tabs.
        let page = div()
            .id("project-settings-page")
            .track_scroll(&self.scroll)
            // The user's own scroll ends the hold on a section: the page stays where they put it.
            .on_scroll(cx.listener(|this, _, _, _| this.scroll_to = None))
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .pt(space::XL)
            .pb(space::XXXL)
            .children(blocks.into_iter().enumerate().map(|(n, (part, section))| {
                column(enter(key(part), 2 + n, section).into_any_element())
                    .when(n > 0, |d| d.mt(space::XXL))
            }));
        // Held after its blocks: what it adds comes after them, and a block's place stays its own.
        let page = crate::machines::hold(page, window, cx).test_support();
        let page =
            gpui_design_system::FollowFocus::new("project-settings-page", &self.scroll, page);
        div()
            .size_full()
            .flex()
            .flex_col()
            .text_color(p.text)
            .child(top)
            .child(page)
            .into_any_element()
    }
}

impl ProjectSettingsPage {
    /// Its dialogs: drawn by the window beside its modal, after it, so that they open over it
    /// and under the dialogs of the window's host (a vault entry the tracker's dialog adds).
    pub fn dialogs(this: &Entity<Self>, window: &mut Window, cx: &mut App) -> Vec<AnyElement> {
        let page = this.read(cx);
        let (workspaces, message_checks, commit_checks) = (
            page.workspaces.clone(),
            page.message_checks.clone(),
            page.commit_checks.clone(),
        );
        let (repositories, removal) = (page.repositories.clone(), page.removal.clone());
        let conventions = [
            page.branch_format.clone(),
            page.pull_request_template.clone(),
            page.title_rule.clone(),
        ];
        // Each drawn from what it belongs to read, never updated (#2019).
        let workspaces = WorkspacesFolder::dialog(&workspaces, window, cx).into_any_element();
        let message_checks = MessageChecks::dialog(&message_checks, window, cx).into_any_element();
        let commit_checks = CommitChecks::dialog(&commit_checks, window, cx).into_any_element();
        let conventions = conventions
            .map(|convention| Convention::dialog(&convention, window, cx).into_any_element());
        vec![
            Self::dialog_modal(this, window, cx).into_any_element(),
            workspaces,
            Self::branch_prefix_dialog(this, window, cx),
            Self::typed_dialog(this, window, cx).into_any_element(),
            message_checks,
            commit_checks,
            repositories.into_any_element(),
            removal.into_any_element(),
        ]
        .into_iter()
        .chain(conventions)
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remote_is_shown_in_its_short_form() {
        let folder = "/home/user/work/harbor";
        assert_eq!(
            short_remote("git@github.com:acme/api.git", folder),
            "github.com/acme/api"
        );
        assert_eq!(
            short_remote("https://github.com/acme/api.git", folder),
            "github.com/acme/api"
        );
        assert_eq!(
            short_remote("ssh://git@bitbucket.example.com:7999/proj/api.git", folder),
            "bitbucket.example.com/proj/api"
        );
        assert_eq!(
            short_remote("/home/user/work/atlas.git", folder),
            "../atlas.git"
        );
        assert_eq!(
            short_remote("file:///home/user/work/harbor/remote.git", folder),
            "remote.git"
        );
    }
}
