//! The settings page, in nine tabs by subject (`docs/reference/gpui.md`, rule 13): Agents (the
//! providers, the rules for every project, the long tool results, the sessions), Approvals (the
//! Auto judge and what it is told), Features (a list of rows, each opening its page: the compaction
//! here, the others drawn from their declaration, `crate::extensions`), Memory (the memory of the
//! work: `crate::memory::settings`), Notifications (what rings,
//! the sound, the quiet hours), Vault, Machines (Remote:
//! whether it is on, where this machine is reached, the hub, the devices, the addresses) and
//! General (the appearance, the workspaces folder, the developer mode), then Usage (what the
//! agents used, and the cost per merged task: `crate::usage`). Every provider Flottille knows is
//! enabled or not with a switch, as the daemon says it (`provider.list`). The window never writes
//! `providers.toml` itself: a switch asks the daemon (`provider.enable`, `provider.disable`), and
//! the page follows what the daemon lists next. The Auto judge is chosen here too
//! (`provider.set_judge`), and its guidance edited (`judge.set`). The window's appearance is chosen
//! (`appearance.set`). The vault's entries are added, replaced and removed (`vault.*`,
//! `crate::vault`). The developer mode is switched (`developer.set`).

pub(crate) mod card;
mod compaction;
mod desktop;
mod developer;
mod features;
pub mod frame;
mod judge;
mod machine;
mod new_sessions;
pub(crate) mod own;
mod providers;
mod sessions;
pub mod subject;
pub mod subjects;
mod tool_results;
mod web;

pub use compaction::{COMPACTION, Compaction, KEPTS, MAXIMUMS, MINIMUMS, THRESHOLDS};
pub use developer::Developer;
pub use judge::{Judge, judge_quota};
pub use machine::{SettingsOfAll, of_all};
pub use sessions::{DAYS, REMIND_MINUTES};
pub use tool_results::LIMITS;
pub use web::{WEB, WEB_KEY, web_sentence};

use std::collections::HashMap;

use gpui_design_system::appearance::Appearance;
use gpui_design_system::{Fold, Listing, Menu, Tabs, enter, palette, presence, space};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, Entity, InteractiveElement, IntoElement,
    ParentElement, Point, Render, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    TestSupportExt as _, WeakEntity, Window, div,
};

use crate::about::AboutEditor;
use crate::all_settings::AllSettings;
use crate::commands::{spaced, stack};
use crate::extensions::Registry;
use crate::extensions::connections::{self, ConnectionsSection};
use crate::notification_settings::NotificationSettings;
use crate::providers::Providers;
use crate::rules::RulesEditor;
use crate::vault::VaultSection;
use crate::workspaces_folder::WorkspacesFolder;

/// The tabs of the page, in order (layout A, #1145): each one's key and label. A new part of
/// Flottille is a section of one of them until it grows sections of its own (rule 13).
pub const SECTIONS: [(&str, &str); 9] = [
    ("agents", "Agents"),
    ("approvals", "Approvals"),
    ("features", "Features"),
    ("memory", "Memory"),
    ("notifications", "Notifications"),
    ("vault", "Vault"),
    ("machines", "Machines"),
    ("usage", "Usage"),
    ("general", "General"),
];

/// What comes before the blocks among the children of what scrolls: the line of another
/// machine's page (`SettingsPage::own_line`).
const LEADING_CHILDREN: usize = 1;

/// The blocks of a machine that are its own alone, with a hub: each says it once
/// (`docs/remote.md`, "Settings for all machines").
const MACHINE_ONLY: [&str; 7] = [
    "providers",
    "forges",
    "vault",
    "hidden",
    "travelled",
    "developer",
    "check",
];

/// What the mark of a block of the machine alone says, beside its heading, while the machine has a
/// hub.
pub const MACHINE_ONLY_LINE: &str = "This machine only";

/// Where Settings was opened at, from a warning or a notice that leads to a setting: the tab that
/// holds it, with the setting in view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reveal {
    /// No judge is chosen (the mode's warning, the judge notice): Approvals.
    Judge,
    /// No provider can start a session (the composer's "Open the settings"): Agents.
    Providers,
    /// The Auto judge's guidance: Approvals, scrolled to what the judge is told.
    Guidance,
    /// What sessions do at a usage limit's reset (the menu of a composer's bar): Agents, scrolled
    /// to its sessions.
    Sessions,
    /// The rules for every project (the link above a project's rules): Agents, scrolled to them.
    Rules,
    /// The compaction (the notice of the compactor picked): its page of Features.
    Compaction,
    /// The vault (a Jira project's link to add the entry it logs time with).
    Vault,
    /// The page of a feature, by its name: its row of Features opened.
    Feature(String),
    /// This build's version and its update (the top bar's button): General, scrolled to it.
    Version,
    /// The user's machines: their tab.
    Machines,
    /// A line of a subject (`settings/subjects/`), by the subject's key and the line's place; the
    /// subject itself with no place.
    Line(&'static str, &'static str),
}

/// What of a tab of the dialog comes into view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    /// Its first block, as the tab opens.
    Top,
    /// That block, by its key.
    Block(&'static str),
    /// The page of that row of Features.
    Feature(&'static str),
}

/// Where the dialog has the setting that is at `place` of `subject` on the page: its tab, by its
/// key, and what of it comes into view; nowhere for what the page alone has. A subject alone is where
/// its first setting is.
fn in_dialog(subject: &'static str, place: &'static str) -> Option<(&'static str, View)> {
    let place = match place {
        "" => subjects::SUBJECTS
            .iter()
            .find(|known| known.key == subject)
            .and_then(|known| known.lines.first())
            .map_or("", |line| line.place),
        place => place,
    };
    Some(match place {
        "compaction" => ("features", View::Feature(COMPACTION)),
        "review" => ("features", View::Feature("review")),
        "connections" => ("features", View::Feature(connections::NAME)),
        "web" => ("features", View::Feature(WEB)),
        "judge-guidance" => ("approvals", View::Block("guidance")),
        // The dialog has one text for the bots and the sessions, and no start of a bot.
        "bot-rules" | "bot-starts" => ("agents", View::Block("rules")),
        "compaction-guidance" => ("features", View::Feature(COMPACTION)),
        "review-checks" | "review-told" => ("features", View::Feature("review")),
        // The phone is told from the machines' tab.
        "notifications-phone" => ("machines", View::Top),
        "providers" | "accounts" | "forges" | "new-sessions" | "title-rule" | "rules"
        | "tool-results" | "sessions" => ("agents", View::Block(place)),
        "about" | "appearance" | "projects" | "workspaces" | "hidden" | "travelled" | "check"
        | "version" | "developer" => ("general", View::Block(place)),
        // The dialog lists the kinds in one block.
        "notifications-goes-on" | "notifications-wrong" => {
            ("notifications", View::Block("notifications-kinds"))
        }
        "notifications-dnd"
        | "notifications-kinds"
        | "notifications-sound"
        | "notifications-quiet" => ("notifications", View::Block(place)),
        // The others have a tab of their subject's name.
        _ if SECTIONS.iter().any(|(tab, _)| *tab == subject) => (subject, View::Top),
        _ => return None,
    })
}

/// Whether the dialog has the setting that is at `place` of `subject` on the page.
pub(crate) fn is_in_dialog(subject: &'static str, place: &'static str) -> bool {
    in_dialog(subject, place).is_some()
}

impl Reveal {
    /// The setting an old link names: Machines were a section of General, and a link to it opens
    /// their tab (`general#machines`, `settings:general#machines`).
    pub fn from_link(link: &str) -> Option<Reveal> {
        match link.strip_prefix("settings:").unwrap_or(link) {
            "general#machines" | "machines" => Some(Reveal::Machines),
            _ => None,
        }
    }

    /// Where it is on the page of the settings: its subject, and the place that lights up.
    pub fn place(&self) -> (&'static str, &'static str) {
        match self {
            Reveal::Judge => ("approvals", "judge"),
            Reveal::Guidance => ("approvals", "judge-guidance"),
            Reveal::Providers => ("programs", "providers"),
            Reveal::Sessions => ("sessions", "sessions"),
            Reveal::Rules => ("sessions", "rules"),
            Reveal::Compaction => ("sessions", "compaction"),
            Reveal::Vault => ("vault", "vault"),
            Reveal::Feature(name) if name == "review" => ("reviews", "review"),
            Reveal::Feature(name) if name == WEB => ("connections", "web"),
            Reveal::Feature(name) if name == COMPACTION => ("sessions", "compaction"),
            Reveal::Feature(_) => ("connections", "connections"),
            Reveal::Version => ("version", "version"),
            Reveal::Machines => ("machines", "devices"),
            &Reveal::Line(subject, place) => (subject, place),
        }
    }

    /// The index of its tab in [`SECTIONS`].
    fn tab(&self) -> usize {
        let key = match self {
            Reveal::Providers | Reveal::Rules | Reveal::Sessions => "agents",
            Reveal::Judge | Reveal::Guidance => "approvals",
            Reveal::Compaction | Reveal::Feature(_) => "features",
            Reveal::Vault => "vault",
            Reveal::Version => "general",
            Reveal::Machines => "machines",
            &Reveal::Line(subject, place) => {
                in_dialog(subject, place).map_or(SECTIONS[0].0, |(tab, _)| tab)
            }
        };
        SECTIONS
            .iter()
            .position(|(k, _)| *k == key)
            .expect("a tab of the page")
    }
}

pub struct SettingsPage {
    shell: crate::commands::ShellOf,
    /// The machine whose Settings these are (`None`: this one): another machine's page enters as
    /// a page that shows up when it is chosen (#1271).
    of: Option<String>,
    /// The user's machines: the hub, its devices, this machine's addresses.
    machines: Entity<crate::machines_page::MachinesSection>,
    providers: Providers,
    /// A switch flipped, until the daemon lists the provider so: what it was asked to become.
    pending: HashMap<String, bool>,
    /// The daemon's refusal of the last switch, by provider.
    refused: HashMap<String, String>,
    narrow: bool,
    /// The list of the machine chooser at the top is open.
    machine_menu: bool,
    /// The user's rules for every project, edited on this page.
    rules: Entity<RulesEditor>,
    /// What the user says of themselves, edited on this page.
    about: Entity<AboutEditor>,
    /// The settings of all machines a machine often overrides: chosen on All machines, marked on
    /// a machine.
    all_settings: Entity<AllSettings>,
    /// What every bot is told, and what a new one starts with, edited on this page.
    bot_rules: Entity<RulesEditor>,
    starts: Entity<crate::bots::NewBotStarts>,
    /// The Auto judge's guidance, edited on this page.
    judge_guidance: Entity<RulesEditor>,
    /// The compactor's guidance, edited on this page.
    compaction_guidance: Entity<RulesEditor>,
    /// The user's title rule for every project, edited in its dialog.
    title_rule: Entity<crate::conventions::Convention>,
    /// The compaction, once the daemon said it.
    compaction: Option<Compaction>,
    /// A change asked, until the daemon answers.
    compaction_pending: bool,
    /// Where the workspaces of every project go, chosen on this page.
    workspaces: Entity<WorkspacesFolder>,
    /// What rings and when, chosen on this page.
    notifications: Entity<NotificationSettings>,
    /// Where this machine makes the projects of other machines' launches, chosen on this page.
    travelled: Entity<crate::travelled_folder::TravelledFolder>,
    /// The vault's entries, set and removed on this page.
    /// The local services of its machine.
    services: Entity<crate::services::ServicesPage>,
    vault: Entity<VaultSection>,
    connections: Entity<ConnectionsSection>,
    /// This build's version and its update.
    version: Entity<crate::version::VersionSection>,
    /// What `flottille doctor` checks.
    check: Entity<crate::check::CheckSection>,
    /// The Usage tab: what the agents used.
    usage: Entity<crate::usage::UsageSection>,
    /// The Memory tab: the memory of the work (`docs/memory.md`).
    memory: Entity<crate::memory::MemorySettings>,
    /// A judge chosen, until the daemon lists it.
    judge_pending: bool,
    /// The judge's switch flipped, until the daemon answers: what it was asked to become.
    judge_turning: Option<bool>,
    /// The daemon's refusal of the last judge chosen.
    judge_refused: Option<String>,
    /// What new sessions start on, chosen, until the daemon lists it.
    new_session_pending: bool,
    /// The mode of new sessions chosen, until the daemon lists it: what it was asked to become.
    new_session_mode_pending: Option<String>,
    /// The developer mode, once the daemon said it.
    developer: Option<Developer>,
    /// The developer mode's switch flipped, until the daemon answers: what it was asked to become.
    developer_pending: Option<bool>,
    /// Why the desktop shows none of Flottille's notifications, `None` while it does.
    desktop_why: Option<String>,
    /// The timings' switch flipped, until the daemon answers: what it was asked to become.
    timings_pending: Option<bool>,
    /// The summary of the timings, once the daemon said it.
    timings_said: Option<Vec<String>>,
    /// The findings agents filed about Flottille itself, once the daemon said them.
    findings: Option<Vec<crate::findings::Finding>>,
    finding_rows: Listing<crate::findings::Finding>,
    /// What the forge said of each filed finding's issue (`open`, `closed`, `fixed in 0.4.5`),
    /// once it was read: a forge that could not be reached says nothing.
    finding_states: HashMap<u64, SharedString>,
    /// The dialog that marks a finding filed, and the "⋯" of each open finding.
    filing: Entity<crate::findings::Filing>,
    finding_menus: HashMap<u64, Entity<Menu>>,
    /// The export asked, until the daemon answers.
    exporting: bool,
    /// The limit above which a tool result is cut, once the daemon said it (`Some(None)` is Off).
    tool_results: Option<Option<usize>>,
    /// A limit chosen, until the daemon answers: what it was asked to become.
    tool_results_pending: Option<Option<usize>>,
    /// Whether `fs_read` says a file is unchanged, as the daemon last said it, and what the user
    /// asked it to become while the daemon has not answered.
    unchanged: Option<bool>,
    unchanged_pending: Option<bool>,
    /// The same for whether `fs_read` gives the outline of a source file when asked.
    outline: Option<bool>,
    outline_pending: Option<bool>,
    /// Whether the output of a command is filtered before the agent reads it, as the daemon last
    /// said it, and what the user asked it to become while the daemon has not answered.
    filters: Option<bool>,
    filters_pending: Option<bool>,
    /// After how many days an inactive session is ended, once the daemon said it (`Some(None)` is
    /// off).
    sessions: Option<Option<u64>>,
    /// A choice made, until the daemon answers: what it was asked to become.
    sessions_pending: Option<Option<u64>>,
    /// Whether a session is resumed at its quota's reset, once the daemon said it.
    resume: Option<bool>,
    /// After how many minutes an agent is reminded of what is unanswered (`Some(None)` is off),
    /// once the daemon said it.
    remind: Option<Option<u64>>,
    /// A choice made, until the daemon answers: what it was asked to become.
    remind_pending: Option<Option<u64>>,
    /// The switch flipped, until the daemon answers: what it was asked to become.
    resume_pending: Option<bool>,
    /// The window's appearance, once the daemon said it.
    appearance: Option<Appearance>,
    /// Why the daemon could not read the appearance it keeps: the tab says so and stays usable,
    /// a choice writes it again.
    appearance_unread: Option<String>,
    /// The programs' sign-ins: the forges' section, and what each provider's row offers.
    sign_in: Entity<crate::sign_in::SignInSection>,
    /// The accounts of each program, and the one its new sessions start on.
    accounts: Entity<crate::accounts::AccountsSection>,
    /// The projects this machine hides: this machine's own, whichever machine's page this is.
    hidden: Entity<crate::hidden::Hidden>,
    /// The tab chosen: the index of its section in [`SECTIONS`].
    tab: usize,
    /// The row of Features whose page is open, by its key: kept while another tab is shown.
    feature: Option<String>,
    /// The views of the parts the page draws inside a `Subpage` or a `Fold`, made once.
    parts: HashMap<Part, Entity<PagePart>>,
    /// "How it is summed up" is unfolded, on the page.
    summing_open: bool,
    /// The compaction's rare settings, folded under "More settings".
    more: Option<Entity<Fold>>,
    /// The web search's key, masked, emptied as soon as it is sent; made when its page is drawn.
    web_key: Option<Entity<gpui_kit::base::input::InputState>>,
    /// The key sent, until the daemon answers.
    web_saving: bool,
    /// Why the daemon refused the key last sent.
    web_refused: Option<String>,
    /// The scroll of the section shown, to bring a block in view from a link.
    scroll: ScrollHandle,
    /// The block a link leads to, brought into view as its tab is drawn: which blocks a tab has
    /// depends on what the daemon said.
    seek: Option<&'static str>,
    /// The subject drawn, while the settings are a page (`frame.rs`).
    subject: Option<&'static str>,
}

/// A part of the page that is a view of its own, because a `Subpage` or a `Fold` holds a view.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Part {
    /// The page of a row of Features, by its key.
    Feature(String),
    /// What the compaction's "More settings" holds.
    CompactionMore,
}

/// A view that has the page draw one of its parts: it observes the page and the registry, and
/// draws again when either changes.
pub struct PagePart {
    page: WeakEntity<SettingsPage>,
    part: Part,
}

impl Render for PagePart {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let part = self.part.clone();
        self.page
            .update(cx, |page, cx| page.draw_part(&part, window, cx))
            .unwrap_or_else(|_| div().into_any_element())
    }
}

impl SettingsPage {
    /// These Settings are `machine`'s.
    pub fn of_machine(mut self, machine: Option<String>) -> Self {
        self.of = machine;
        self
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        shell: crate::commands::ShellOf,
        rules: Entity<RulesEditor>,
        about: Entity<AboutEditor>,
        bot_rules: Entity<RulesEditor>,
        starts: Entity<crate::bots::NewBotStarts>,
        judge_guidance: Entity<RulesEditor>,
        compaction_guidance: Entity<RulesEditor>,
        workspaces: Entity<WorkspacesFolder>,
        notifications: Entity<NotificationSettings>,
        travelled: Entity<crate::travelled_folder::TravelledFolder>,
        services: Entity<crate::services::ServicesPage>,
        vault: Entity<VaultSection>,
        connections: Entity<ConnectionsSection>,
        machines: Entity<crate::machines_page::MachinesSection>,
        version: Entity<crate::version::VersionSection>,
        sign_in: Entity<crate::sign_in::SignInSection>,
        accounts: Entity<crate::accounts::AccountsSection>,
        hidden: Entity<crate::hidden::Hidden>,
        filing: Entity<crate::findings::Filing>,
        check: Entity<crate::check::CheckSection>,
        usage: Entity<crate::usage::UsageSection>,
        memory: Entity<crate::memory::MemorySettings>,
        all_settings: Entity<AllSettings>,
        title_rule: Entity<crate::conventions::Convention>,
    ) -> Self {
        Self {
            memory,
            all_settings,
            title_rule,
            of: None,
            sign_in,
            accounts,
            hidden,
            check,
            usage,
            machines,
            version,
            rules,
            about,
            bot_rules,
            starts,
            judge_guidance,
            compaction_guidance,
            compaction: None,
            compaction_pending: false,
            workspaces,
            notifications,
            travelled,
            services,
            vault,
            connections,
            shell,
            providers: Providers::default(),
            pending: HashMap::new(),
            refused: HashMap::new(),
            narrow: false,
            machine_menu: false,
            judge_pending: false,
            judge_turning: None,
            judge_refused: None,
            new_session_pending: false,
            new_session_mode_pending: None,
            developer: None,
            developer_pending: None,
            desktop_why: None,
            timings_pending: None,
            timings_said: None,
            findings: None,
            finding_rows: Listing::default(),
            finding_states: HashMap::new(),
            filing,
            finding_menus: HashMap::new(),
            exporting: false,
            tool_results: None,
            tool_results_pending: None,
            unchanged: None,
            unchanged_pending: None,
            outline: None,
            outline_pending: None,
            filters: None,
            filters_pending: None,
            sessions: None,
            sessions_pending: None,
            resume: None,
            resume_pending: None,
            remind: None,
            remind_pending: None,
            appearance: None,
            appearance_unread: None,
            tab: 0,
            feature: None,
            parts: HashMap::new(),
            summing_open: false,
            more: None,
            web_key: None,
            web_saving: false,
            web_refused: None,
            scroll: ScrollHandle::new(),
            seek: None,
            subject: None,
        }
    }

    /// The tab chosen: the index of its section in [`SECTIONS`].
    pub fn tab(&self) -> usize {
        self.tab
    }

    /// Chooses the tab of that section: it shows alone.
    pub fn choose(&mut self, entry: usize, cx: &mut Context<Self>) {
        let entry = entry.min(SECTIONS.len() - 1);
        if self.tab != entry {
            self.tab = entry;
            crate::opening::forget_edit(cx);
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
            crate::opening::forget_edit(cx);
            cx.notify();
        }
    }

    /// The registry of the shell, while it is there.
    fn registry(&self, cx: &gpui_kit::App) -> Option<Entity<Registry>> {
        self.shell
            .upgrade()
            .map(|shell| shell.read(cx).extensions().clone())
    }

    /// Opened at a setting: its tab is the one chosen, its page the one open, and it is in view.
    pub fn reveal(&mut self, at: Reveal, cx: &mut Context<Self>) {
        self.choose(at.tab(), cx);
        // The tab may already be shown, scrolled: the link says where the page starts.
        match &at {
            Reveal::Guidance => self.seek = Some("guidance"),
            Reveal::Rules => self.seek = Some("rules"),
            Reveal::Sessions => self.seek = Some("sessions"),
            Reveal::Compaction => {
                self.feature = Some(COMPACTION.to_owned());
                self.scroll.set_offset(Point::default());
            }
            Reveal::Feature(name) => {
                self.feature = Some(name.clone());
                self.scroll.set_offset(Point::default());
            }
            Reveal::Judge | Reveal::Providers => self.scroll.set_offset(Point::default()),
            Reveal::Vault | Reveal::Machines => {}
            Reveal::Version => self.seek = Some("version"),
            &Reveal::Line(subject, place) => {
                match in_dialog(subject, place).map(|(_, view)| view) {
                    None | Some(View::Top) => self.scroll.set_offset(Point::default()),
                    Some(View::Block(block)) => self.seek = Some(block),
                    Some(View::Feature(name)) => {
                        self.feature = Some(name.to_owned());
                        self.scroll.set_offset(Point::default());
                    }
                }
            }
        }
        cx.notify();
    }

    pub fn rules(&self) -> &Entity<RulesEditor> {
        &self.rules
    }

    /// What every bot is told.
    pub fn bot_rules(&self) -> &Entity<RulesEditor> {
        &self.bot_rules
    }

    /// What a new bot starts with.
    pub fn starts(&self) -> &Entity<crate::bots::NewBotStarts> {
        &self.starts
    }

    /// Asks the daemon for both.
    pub(crate) fn read_bots(&mut self, cx: &mut Context<Self>) {
        self.bot_rules.update(cx, |rules, cx| rules.read(cx));
        self.starts.update(cx, |starts, cx| starts.read(cx));
    }

    pub fn about(&self) -> &Entity<AboutEditor> {
        &self.about
    }

    pub fn all_settings(&self) -> &Entity<AllSettings> {
        &self.all_settings
    }

    /// The user's title rule for every project.
    pub fn title_rule(&self) -> &Entity<crate::conventions::Convention> {
        &self.title_rule
    }

    /// What rings and when, as this page chooses it.
    pub fn notifications(&self) -> &Entity<NotificationSettings> {
        &self.notifications
    }

    pub fn workspaces_folder(&self) -> &Entity<WorkspacesFolder> {
        &self.workspaces
    }

    pub fn travelled_folder(&self) -> &Entity<crate::travelled_folder::TravelledFolder> {
        &self.travelled
    }

    /// A choice of a model of this page, with what every one offers besides its models.
    fn dressed(&self, choice: gpui_design_system::ModelChoice) -> gpui_design_system::ModelChoice {
        crate::model_choice::dressed(
            choice,
            crate::model_choice::offered(&self.providers, None),
            crate::not_ready::opens_providers(self.shell.clone()),
        )
    }

    pub fn accounts(&self) -> &Entity<crate::accounts::AccountsSection> {
        &self.accounts
    }

    pub fn sign_in(&self) -> &Entity<crate::sign_in::SignInSection> {
        &self.sign_in
    }

    /// The section of the projects this machine hides.
    pub fn hidden(&self) -> &Entity<crate::hidden::Hidden> {
        &self.hidden
    }

    /// The settings are no longer shown: what they read as they stand there is read no more.
    pub(crate) fn leave(&mut self, cx: &mut Context<Self>) {
        self.services
            .update(cx, |services, cx| services.leave_settings(cx));
    }

    pub fn services(&self) -> &Entity<crate::services::ServicesPage> {
        &self.services
    }

    pub fn vault(&self) -> &Entity<VaultSection> {
        &self.vault
    }

    pub fn connections(&self) -> &Entity<ConnectionsSection> {
        &self.connections
    }

    pub fn machines(&self) -> &Entity<crate::machines_page::MachinesSection> {
        &self.machines
    }

    pub fn providers(&self) -> &Providers {
        &self.providers
    }

    /// Whether All machines is what this page shows: it is this machine's page, as it is what
    /// this machine's daemon keeps.
    pub(crate) fn is_of_all(&self, cx: &gpui_kit::App) -> bool {
        self.of.is_none() && of_all(cx) && self.has_hub(cx)
    }

    /// About you says whose it is: every machine's (`all`), or this machine's.
    fn place_about(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        let hub = self.has_hub(cx);
        if !self.about.read(cx).is_placed(all, hub, &self.of) {
            self.about.update(cx, |about, cx| {
                about.place(all, hub, self.of.clone(), window, cx)
            });
        }
    }

    /// What the judge is told says its scope beside its heading.
    fn scope_guidance(&mut self, cx: &mut Context<Self>) {
        let scope = self.scope("guidance", cx);
        if !self.judge_guidance.read(cx).scope.holds(&scope) {
            self.judge_guidance
                .update(cx, |guidance, cx| guidance.scope.set(scope, cx));
        }
    }

    /// What All machines holds: only what every machine may share.
    fn blocks_of_all(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<(&'static str, AnyElement)> {
        let models = (
            self.providers.model_entries(),
            crate::model_choice::offered(&self.providers, None),
        );
        let offered: Vec<crate::extensions::Listed> = self
            .registry(cx)
            .map(|registry| registry.read(cx).list().to_vec())
            .unwrap_or_default();
        // Its fields are made once; then its sections are drawn from it read (#2019).
        if !self.all_settings.read(cx).has_fields() {
            self.all_settings
                .update(cx, |all, cx| all.make_fields(window, cx));
        }
        let mut blocks = vec![("about", self.about.clone().into_any_element())];
        blocks.extend(crate::all_settings::SECTIONS.map(|section| {
            let drawn = AllSettings::section(
                &self.all_settings,
                section,
                models.clone(),
                &offered,
                window,
                cx,
            );
            (section, drawn)
        }));
        blocks
    }

    /// What the page says of a provider, line by line: its state, once, and the daemon's refusal
    /// of its switch.
    pub fn said_of(&self, name: &str) -> Vec<String> {
        let Some(provider) = self.providers.get(name) else {
            return Vec::new();
        };
        let mut lines = vec![provider.said()];
        lines.extend(self.refused.get(name).cloned());
        lines
    }

    pub fn set_narrow(&mut self, narrow: bool, cx: &mut Context<Self>) {
        if self.narrow != narrow {
            self.narrow = narrow;
            cx.notify();
        }
    }

    /// Whether the provider's switch shows it on: what it was asked to become while the daemon
    /// has not listed it so.
    pub fn switch_on(&self, name: &str) -> bool {
        self.pending
            .get(name)
            .copied()
            .unwrap_or_else(|| self.providers.get(name).is_some_and(|p| p.enabled))
    }

    /// Whether a switch of the provider waits for the daemon.
    pub fn is_pending(&self, name: &str) -> bool {
        self.pending.contains_key(name)
    }

    /// The view of a part, made once; it observes the page and the registry.
    fn part_view(&mut self, part: Part, cx: &mut Context<Self>) -> Entity<PagePart> {
        if let Some(view) = self.parts.get(&part) {
            return view.clone();
        }
        let page = cx.entity();
        let registry = self.registry(cx);
        let view = cx.new({
            let part = part.clone();
            let weak = page.downgrade();
            move |cx| {
                cx.observe(&page, |_, _, cx| cx.notify()).detach();
                if let Some(registry) = &registry {
                    cx.observe(registry, |_, _, cx| cx.notify()).detach();
                }
                PagePart { page: weak, part }
            }
        });
        self.parts.insert(part, view.clone());
        view
    }

    /// Draws one part of the page, for the view that holds it.
    fn draw_part(
        &mut self,
        part: &Part,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let drawn = self.drawn_part(part, window, cx);
        // A feature whose settings all machines may share is marked where this machine changed
        // them.
        let marked = match part {
            Part::Feature(key) if key == COMPACTION => "compaction",
            Part::Feature(key) if key == connections::NAME => "connections",
            Part::Feature(key) if key == "review" => "review",
            _ => return drawn,
        };
        let hub = self.has_hub(cx);
        crate::all_settings::around(
            &self.all_settings,
            marked,
            hub,
            self.of.as_deref(),
            drawn,
            cx,
        )
    }

    fn drawn_part(
        &mut self,
        part: &Part,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match part {
            Part::CompactionMore => self.compaction_more(cx),
            Part::Feature(key) if key == COMPACTION => self.compaction_page(window, cx),
            Part::Feature(key) if key == WEB => self.web_page(window, cx),
            Part::Feature(key) if key == connections::NAME => {
                let registry = self.registry(cx);
                let page = registry
                    .as_ref()
                    .and_then(|registry| crate::extensions::feature_page(registry, key, cx));
                // Its servers, under its switch while it is on.
                let on = registry.is_some_and(|registry| {
                    let registry = registry.read(cx);
                    registry.switch_on(key, None)
                        && registry.listed(key).is_some_and(|listed| listed.enabled)
                });
                stack(space::XXL)
                    .children(page.map(|page| spaced(space::XXL, page)))
                    .child(
                        presence(
                            "connection-servers-block",
                            on,
                            enter("connection-servers-enter", 1, self.connections.clone()),
                        )
                        .space(space::XXL),
                    )
                    .into_any_element()
            }
            Part::Feature(key) => self
                .registry(cx)
                .and_then(|registry| crate::extensions::feature_page(&registry, key, cx))
                .unwrap_or_else(|| div().into_any_element()),
        }
    }
}

impl frame::Framed for SettingsPage {
    const KEY: &'static str = "settings";

    fn subjects() -> &'static [&'static subject::Subject<Self>] {
        &subjects::SUBJECTS
    }

    fn whose(&self) -> SharedString {
        self.of.clone().unwrap_or_default().into()
    }

    fn show(&mut self, subject: &'static str, cx: &mut Context<Self>) {
        self.subject = Some(subject);
        self.services
            .update(cx, |services, cx| match subject == "services" {
                true => services.enter_settings(cx),
                false => services.leave_settings(cx),
            });
        cx.notify();
    }

    fn first(&self, cx: &mut Context<Self>) -> AnyElement {
        self.own_line(cx).into_any_element()
    }

    fn trailing(
        page: &Entity<Self>,
        window: &mut Window,
        cx: &mut gpui_kit::App,
    ) -> Option<AnyElement> {
        Self::machine_chooser(page, window, cx)
    }
}

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(subject) = self.subject {
            return frame::body(self, subject, window, cx);
        }
        let _frame = crate::timings::frame("settings", cx);
        // Its content is what the daemon was asked: drawn once Developer mode, the last section
        // it reads, answered.
        if self.developer.is_some() {
            crate::timings::shown_once_drawn("settings", window, cx);
        }
        let p = palette(cx);
        // Only the tab shown is built: what a tab holds enters again as it is shown.
        let tab = self.tab.min(SECTIONS.len() - 1);
        let all = self.is_of_all(cx);
        // All machines shares General's sections only: its tab, whichever was shown.
        let general = SECTIONS
            .iter()
            .position(|(key, _)| *key == "general")
            .expect("Settings has a General tab");
        let tab = if all { general } else { tab };
        // What it tells its sections is read first and written only on a change: a view written
        // while the page draws has every view that read it drawn again (#2019).
        if SECTIONS[tab].0 == "general" && !self.check.read(cx).is_started() {
            self.check.update(cx, |check, cx| check.ensure(cx));
        }
        if SECTIONS[tab].0 == "usage" && !self.usage.read(cx).is_started() {
            self.usage.update(cx, |usage, cx| usage.ensure(cx));
        }
        if SECTIONS[tab].0 == "memory" && !self.memory.read(cx).is_started() {
            self.memory.update(cx, |memory, cx| memory.ensure(cx));
        }
        self.place_about(all, window, cx);
        self.scope_guidance(cx);
        // The sections its views draw say their scope themselves, beside their heading.
        let scopes = (
            self.scope("workspaces", cx),
            self.scope("rules", cx),
            self.scope("version", cx),
            self.scope("title-rule", cx),
        );
        macro_rules! scoped {
            ($view:expr, $scope:expr) => {{
                let scope = $scope;
                if !$view.read(cx).scope.holds(&scope) {
                    $view.update(cx, |view, cx| view.scope.set(scope, cx));
                }
            }};
        }
        scoped!(self.title_rule, scopes.3);
        scoped!(self.workspaces, scopes.0);
        scoped!(self.rules, scopes.1);
        scoped!(self.version, scopes.2);
        let only = (
            self.scope("forges", cx),
            self.scope("vault", cx),
            self.scope("hidden", cx),
            self.scope("travelled", cx),
            self.scope("check", cx),
        );
        scoped!(self.sign_in, only.0);
        scoped!(self.vault, only.1);
        scoped!(self.hidden, only.2);
        scoped!(self.travelled, only.3);
        scoped!(self.check, only.4);
        let blocks: Vec<(&str, AnyElement)> = match SECTIONS[tab].0 {
            // Only what every machine may share.
            _ if all => self.blocks_of_all(window, cx),
            "agents" => {
                let mut blocks = vec![("providers", self.providers_section(window, cx))];
                // A daemon of before lists no accounts: the section is not drawn for it.
                if self.accounts.read(cx).programs().is_some() {
                    blocks.push(("accounts", self.accounts.clone().into_any_element()));
                }
                blocks.extend([
                    ("forges", self.sign_in.clone().into_any_element()),
                    (
                        "new-sessions",
                        self.new_sessions_section(cx).into_any_element(),
                    ),
                    ("title-rule", self.title_rule.clone().into_any_element()),
                    ("rules", self.rules.clone().into_any_element()),
                    (
                        "tool-results",
                        self.tool_results_section(cx).into_any_element(),
                    ),
                    ("sessions", self.sessions_section(cx).into_any_element()),
                ]);
                blocks
            }
            "approvals" => vec![
                ("judge", self.judge_section(cx).into_any_element()),
                ("guidance", self.judge_guidance.clone().into_any_element()),
            ],
            "features" => vec![("features", self.features_tab(cx))],
            // The memory of the work (#1906): its sections enter one after the other inside it.
            "memory" => vec![("memory", self.memory.clone().into_any_element())],
            "vault" => vec![("vault", self.vault.clone().into_any_element())],
            // What rings and when (#1003): the desktop's line, then Do not disturb, the kinds, the
            // sound and the quiet hours, each entering after the other.
            "notifications" => {
                let desktop = self.notifications_section(cx).into_any_element();
                let this = self.notifications.downgrade();
                let view = self.notifications.read(cx);
                vec![
                    ("notifications", desktop),
                    (
                        "notifications-dnd",
                        crate::notification_settings::dnd_section(view, this.clone(), cx)
                            .into_any_element(),
                    ),
                    (
                        "notifications-kinds",
                        crate::notification_settings::kinds_section(view, this.clone(), cx)
                            .into_any_element(),
                    ),
                    (
                        "notifications-sound",
                        crate::notification_settings::sound_section(view, this.clone(), cx)
                            .into_any_element(),
                    ),
                    (
                        "notifications-quiet",
                        crate::notification_settings::quiet_section(view, this, cx)
                            .into_any_element(),
                    ),
                ]
            }
            // Remote (#814, #1144): whether it is on, the hub, the devices.
            "machines" => vec![("machines", self.machines.clone().into_any_element())],
            // What the agents used, and what a merged task cost (#547).
            "usage" => vec![("usage", self.usage.clone().into_any_element())],
            _ => vec![
                ("about", self.about.clone().into_any_element()),
                ("appearance", self.appearance_section(cx).into_any_element()),
                ("projects", self.projects_section().into_any_element()),
                ("workspaces", self.workspaces.clone().into_any_element()),
                ("hidden", self.hidden.clone().into_any_element()),
                ("travelled", self.travelled.clone().into_any_element()),
                ("check", self.check.clone().into_any_element()),
                ("version", self.version.clone().into_any_element()),
                ("developer", self.developer_section(cx).into_any_element()),
            ],
        };
        // What this machine hides is its own: another machine's page does not draw it.
        let blocks: Vec<(&str, AnyElement)> = blocks
            .into_iter()
            .filter(|(part, _)| *part != "hidden" || self.of.is_none())
            .collect();
        if let Some(block) = self.seek.take()
            && let Some(at) = blocks.iter().position(|(part, _)| *part == block)
        {
            // The sentence of another machine's page is the first child of what scrolls (#1366):
            // the blocks come after it, drawn or not.
            self.scroll.scroll_to_top_of_item(at + LEADING_CHILDREN);
        }
        let vault = self.vault.read(cx).entries().map(<[_]>::len);
        let this = cx.entity().downgrade();
        // All machines has the tabs that hold a section every machine may share: General.
        let shown_tabs: Vec<(&str, &str)> = SECTIONS
            .iter()
            .filter(|(key, _)| !all || *key == "general")
            .copied()
            .collect();
        let at = shown_tabs
            .iter()
            .position(|(key, _)| *key == SECTIONS[tab].0)
            .unwrap_or(0);
        let tabs = shown_tabs
            .iter()
            .fold(
                Tabs::new("settings-tabs", "Sections", at),
                |tabs, (key, label)| match *key {
                    "vault" if let Some(entries) = vault => {
                        tabs.counted(*key, *label, entries.to_string())
                    }
                    _ => tabs.tab(*key, *label),
                },
            )
            .on_choose(move |at, _, cx| {
                let Some(key) = shown_tabs.get(at).map(|(key, _)| *key) else {
                    return;
                };
                let entry = SECTIONS
                    .iter()
                    .position(|(section, _)| *section == key)
                    .unwrap_or(0);
                this.update(cx, |this, cx| this.choose(entry, cx)).ok();
            });
        // Each machine's parts have their own, and All machines its own: chosen, its page enters.
        let key = |part: &str| match &self.of {
            None if all => ElementId::Name(format!("enter-settings-all-{part}").into()),
            None => ElementId::Name(format!("enter-settings-{part}").into()),
            Some(machine) => ElementId::Name(format!("enter-settings-{machine}-{part}").into()),
        };
        let column = |element: AnyElement| {
            div()
                .w_full()
                .max_w(space::COLUMN)
                .flex_none()
                .child(element)
        };
        // Settings is a modal (#1145): its title and the machine's picker are the modal's
        // header. The tabs stay in place; the section under them scrolls.
        let top = div()
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .child(column(enter(key("tabs"), 1, tabs).into_any_element()));
        // Each section enters as it is shown (its state is dropped while it is not drawn, so it
        // plays again), after the tabs.
        let page = div()
            .id("settings-page")
            .track_scroll(&self.scroll)
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .pt(space::XL)
            .pb(space::XXXL)
            // The sentence of another machine's page is the first line of what scrolls: it goes
            // with the sections, so that no text is ever drawn over it or under it (#1293).
            .child(column(self.own_line(cx).into_any_element()))
            .children(blocks.into_iter().enumerate().map(|(n, (part, section))| {
                column(enter(key(part), 2 + n, section).into_any_element())
                    .when(n > 0, |d| d.mt(space::XXL))
            }));
        // Held after its blocks: what it adds comes after them, and a block's place stays its own.
        let page = crate::machines::hold(page, window, cx).test_support();
        let page = gpui_design_system::FollowFocus::new("settings-page", &self.scroll, page);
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

/// The key a block is marked under, when all machines have to do with it.
fn part_of(block: &str) -> &'static str {
    match block {
        "new-sessions" => "new-sessions",
        "title-rule" => "title-rule",
        "judge" => "judge",
        "sessions" => "sessions",
        "workspaces" => "workspaces",
        "appearance" => "appearance",
        "rules" => "rules",
        "guidance" => "guidance",
        "tool-results" => "tool-results",
        "version" => "version",
        _ => "",
    }
}

/// A count of characters with its thousands set apart: `8,000`.
pub(crate) fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests;
