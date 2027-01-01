//! The settings of a project (`docs/projects.md`): what the page of its ten subjects shows
//! (`project_settings/page.rs`, `subjects/`). It holds what the daemon said of the project and what was
//! asked of it, and the dialogs of what is typed. Flottille never guesses a forge: a repository whose
//! remote is a known forge's address is offered that forge, and nothing is read nor written on a
//! forge until it is declared. The window never writes the project's file: a save asks the daemon
//! (`project.set_settings`), which checks each forge against its remote and keeps the file's comments.

use crate::a11y::Told as _;
use crate::design::{self, Scale as _, radius};
use std::cell::RefCell;

use flottille_core::declared::{ProjectTracker, RepositoryForge};
use flottille_core::project::branch_matches;
use gpui_design_system::toast::uncovered;
use gpui_design_system::{
    Button, EmptyLine, Field, Icon, ListCard, ListRow, Listing, Section, Select, SelectOption,
    Toast, Type, follow_theme, hoverable, icon, palette, presence, presence_of, space, toast,
};
use gpui_kit::base::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Div, ElementId, Entity, Focusable as _,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TestSupportExt as _, WeakEntity, Window, div,
    px,
};
use serde_json::{Value, json};

use crate::actions::{Command, TrackerKey};
use crate::commands::{CommandsSection, boxed, boxed_short, problem_line, spaced, stack};
use crate::commit_checks::CommitChecks;
use crate::conventions::{Convention, Kind};
use crate::message_checks::MessageChecks;
use crate::notification_settings::NotificationSettings;
use crate::opening::{For, Next, Opened, Unread};
use crate::programs::ProgramChecks;
use crate::project::repository_label;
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

impl Reveal {}

pub struct ProjectSettingsPage {
    shell: crate::commands::ShellOf,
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
    dialog: Opened<Dialog>,
    /// What the dialog chooses.
    forge_kind: ForgeKind,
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
    /// The subject drawn.
    subject: &'static str,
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
        let removal = cx.new(|_| ProjectRemoval::new(shell.clone(), name.clone()));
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
            dialog: Opened::default(),
            forge_kind: ForgeKind::None,
            tracker_key: None,
            lend_open: false,
            lend_use: 0,
            vault: Vec::new(),
            vault_rows: Listing::default(),
            vault_read: false,
            bases: Vec::new(),
            base_rows: RefCell::default(),
            base_error: None,
            fields: None,
            dialog_error: None,
            unread,
            key_unread: false,
            next: Next::default(),
            removal,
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
            subject: "",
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
        let saving = Saving::Forge {
            path: path.to_owned(),
        };
        let keys = json!({"forge": proposal});
        self.save_repository(path, keys, For::no_form(saving), cx);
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
        self.forge_kind = shown.as_ref().map_or(ForgeKind::None, ForgeKind::of);
        self.bases = form.base.clone();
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

    /// The branch field's refusal, under its field.
    pub fn base_error(&self) -> Option<&str> {
        self.base_error.as_deref()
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
                let keys = json!({"forge": forge, "base": self.bases});
                let asked = self.dialog.ask(Saving::Forge { path: path.clone() });
                self.save_repository(&path, keys, asked, cx);
            }
            Some(Dialog::Tracker) => {
                let projects = value(&fields.keys);
                let projects = projects.split([',', ' ']).map(str::trim);
                let tracker = ProjectTracker::Jira {
                    site: value(&fields.site),
                    projects: projects
                        .filter(|key| !key.is_empty())
                        .map(str::to_owned)
                        .collect(),
                    worklog_token: None,
                };
                let key = self.key_change(&fields, cx);
                // The key leaves the field as it is sent: nothing of the window keeps it.
                if key.as_ref().is_some_and(|key| key.secret.is_some()) {
                    fields
                        .key
                        .update(cx, |field, cx| field.set_value("", window, cx));
                }
                let settings = json!({"name": self.name, "tracker": tracker});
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
                say!("project_settings.tickets.jira_title").to_owned(),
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
        let bases = s.base_field(section.downgrade(), &fields.branch, cx);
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
                modal
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(space::LG)
                            .child(
                                Section::new("settings-section-branches", "Branches")
                                    .sentence(
                                        "Where a workspace starts from.",
                                    )
                                    .child(
                                        bases,
                                    ),
                            )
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
                let site = boxed("tracker-site", Input::new(&fields.site), cx);
                let keys = boxed_short("tracker-keys", Input::new(&fields.keys), cx);
                let jira = div()
                    .flex()
                    .flex_col()
                    .gap(space::LG)
                    .child(Field::new("tracker-site-field", "Site", site))
                    .child(Field::new("tracker-keys-field", "Project keys", keys).hint(
                        "A ticket is a key of one of these projects (ABC-123), read with acli \
                         when it is signed in to this site.",
                    ))
                    .child(worklog);
                modal.child(jira).kept(error).action(save)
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
        if !matches!(self.subject, "repositories" | "tickets") {
            return;
        }
        self.programs.update(cx, |checks, cx| checks.refresh(cx));
        self.repositories.update(cx, |section, cx| section.read(cx));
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
}

impl Render for ProjectSettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let subject = self.subject;
        crate::settings::frame::body(self, subject, window, cx)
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
