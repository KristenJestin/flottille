//! The settings of a machine: what the page of the settings (`frame.rs`) shows, one subject at a time
//! (`subjects/`, `docs/reference/gpui.md`, "A subject of the settings"). It holds what the daemon said of
//! each and what was asked of it; the subjects draw it. The window never writes a file of Flottille's
//! itself: a switch asks the daemon, and the page follows what the daemon says next.

pub(crate) mod card;
mod compaction;
mod desktop;
mod developer;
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
use gpui_design_system::{Listing, Menu};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, IntoElement, ParentElement, Render, SharedString,
    Styled, Window,
};

use crate::about::AboutEditor;
use crate::all_settings::AllSettings;
use crate::extensions::Registry;
use crate::extensions::connections::ConnectionsSection;
use crate::notification_settings::NotificationSettings;
use crate::providers::Providers;
use crate::rules::RulesEditor;
use crate::vault::VaultSection;
use crate::workspaces_folder::WorkspacesFolder;

/// What the mark of a block of the machine alone says, beside its heading, while the machine has a
/// hub.
pub const MACHINE_ONLY_LINE: &str = "This machine only";

/// Where Settings was opened at, from a warning or a notice that leads to a setting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reveal {
    /// No judge is chosen (the mode's warning, the judge notice).
    Judge,
    /// No provider can start a session (the composer's "Open the settings").
    Providers,
    /// The Auto judge's guidance.
    Guidance,
    /// What sessions do at a usage limit's reset (the menu of a composer's bar).
    Sessions,
    /// The rules for every project (the link above a project's rules).
    Rules,
    /// The compaction (the notice of the compactor picked).
    Compaction,
    /// The vault (a Jira project's link to add the entry it logs time with).
    Vault,
    /// The page of a feature, by its name.
    Feature(String),
    /// This build's version and its update (the top bar's button).
    Version,
    /// The user's machines.
    Machines,
    /// A line of a subject (`settings/subjects/`), by the subject's key and the line's place; the
    /// subject itself with no place.
    Line(&'static str, &'static str),
}

impl Reveal {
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
    /// The local services of its machine.
    services: Entity<crate::services::ServicesPage>,
    vault: Entity<VaultSection>,
    connections: Entity<ConnectionsSection>,
    /// This build's version and its update.
    version: Entity<crate::version::VersionSection>,
    /// What `flottille doctor` checks.
    check: Entity<crate::check::CheckSection>,
    /// What the agents used.
    usage: Entity<crate::usage::UsageSection>,
    /// The memory of the work (`docs/memory.md`).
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
    /// Why the daemon could not read the appearance it keeps: the page says so and stays usable,
    /// a choice writes it again.
    appearance_unread: Option<String>,
    /// The programs' sign-ins: the forges' section, and what each provider's row offers.
    sign_in: Entity<crate::sign_in::SignInSection>,
    /// The accounts of each program, and the one its new sessions start on.
    accounts: Entity<crate::accounts::AccountsSection>,
    /// The projects this machine hides: this machine's own, whichever machine's page this is.
    hidden: Entity<crate::hidden::Hidden>,
    /// "How it is summed up" is unfolded, on the page.
    summing_open: bool,
    /// The web search's key, masked, emptied as soon as it is sent; made when its page is drawn.
    web_key: Option<Entity<gpui_kit::base::input::InputState>>,
    /// The key sent, until the daemon answers.
    web_saving: bool,
    /// Why the daemon refused the key last sent.
    web_refused: Option<String>,
    /// The subject drawn.
    subject: &'static str,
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
            summing_open: false,
            web_key: None,
            web_saving: false,
            web_refused: None,
            subject: "",
        }
    }

    /// The registry of the shell, while it is there.
    fn registry(&self, cx: &gpui_kit::App) -> Option<Entity<Registry>> {
        self.shell
            .upgrade()
            .map(|shell| shell.read(cx).extensions().clone())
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
        self.subject = subject;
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
        let subject = self.subject;
        frame::body(self, subject, window, cx)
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
