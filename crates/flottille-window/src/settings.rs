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

use std::collections::HashMap;

use gpui_design_system::appearance::{self, Appearance, Source};
use gpui_design_system::theme::Shade;
use gpui_design_system::{
    Button, Chosen, EmptyLine, Field, Fold, Icon, ListCard, Listing, Menu, ModelChoice, Section,
    Segmented, Select, SelectOption, Skeleton, Subpage, Switch, Tabs, Toast, Type as _, awaiting,
    changing, enter, hoverable, icon, palette, presence, presence_of, space, tipped, toast,
    turning,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, Context, ElementId, Entity, InteractiveElement,
    IntoElement, ParentElement, Point, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt as _, Transformation, WeakEntity, Window,
    div, px, radians,
};
use serde_json::{Value, json};

use crate::a11y::Told as _;
use crate::about::AboutEditor;
use crate::actions::{Command, KeyTyped, SessionsSetting};
use crate::all_settings::{AllSettings, Scope};
use crate::commands::{spaced, stack};
use crate::extensions::Registry;
use crate::extensions::connections::{self, ConnectionsSection};
use crate::notification_settings::NotificationSettings;
use crate::providers::{NewSession, Provider, Providers};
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

/// The blocks of the Agents tab, top to bottom: each one is a section of the page, entering on its
/// own.
const AGENTS_BLOCKS: [&str; 7] = [
    "providers",
    "forges",
    "new-sessions",
    "title-rule",
    "rules",
    "tool-results",
    "sessions",
];

/// The blocks of the General tab, top to bottom: About you first, Developer mode last, under the
/// version and the update (#1145).
const GENERAL_BLOCKS: [&str; 8] = [
    "about",
    "appearance",
    "workspaces",
    "hidden",
    "travelled",
    "check",
    "version",
    "developer",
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

/// Whether Settings shows All machines (`docs/remote.md`, "Settings for all machines"): the values
/// every machine uses, which this machine's daemon keeps and shares. Chosen in the picker, it
/// stays chosen while the window runs, until a machine is.
#[derive(Clone, Copy, Debug, Default)]
pub struct SettingsOfAll(pub bool);

impl gpui_kit::Global for SettingsOfAll {}

/// Whether Settings shows All machines now.
pub fn of_all(cx: &gpui_kit::App) -> bool {
    cx.try_global::<SettingsOfAll>().is_some_and(|all| all.0)
}

/// The blocks of the Approvals tab: the Auto judge, then what it is told.
const APPROVALS_BLOCKS: [&str; 2] = ["judge", "guidance"];

/// The row of Features that is the compaction's, and its place among the declared ones: after
/// Review, before Connections.
pub const COMPACTION: &str = "compaction";
const COMPACTION_ORDER: u64 = 5;

/// The feature whose key is the web search's (`docs/vault.md`, "Feature keys").
pub const WEB_KEY: &str = "web:brave";

/// The row of Features that is the web tool's (`docs/tools.md`, "The web"), after Connections:
/// where the web search's key is set.
pub const WEB: &str = "web";
const WEB_ORDER: u64 = 7;

/// The web row's line, and what its page says under its title.
const WEB_LINE: &str = "Pages agents read and the searches they make.";
pub const WEB_SENTENCE: &str = "Agents read pages and search the web through Flottille. A \
     search asks Brave Search first when its key is set, then DuckDuckGo when Brave refuses; \
     without a key, DuckDuckGo alone.";

/// The compaction as the daemon says it (`compaction.show`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compaction {
    /// The compactor's provider, model and effort (`None` is the provider's or the model's
    /// default); none when each CLI compacts on its own.
    pub compactor: Option<(String, Option<String>, Option<String>)>,
    /// Flottille picked it and the user has not seen the notice yet.
    pub picked: bool,
    /// The agents write their own handoff, not the compactor.
    pub by_agent: bool,
    pub automatic: bool,
    /// Percent of the model's context window.
    pub threshold: u64,
    /// A ceiling in tokens; none is no ceiling.
    pub maximum: Option<u64>,
    /// Tokens kept word for word.
    pub kept: u64,
    /// An agent at rest is compacted `margin` minutes before its prompt cache expires.
    pub before_expiry: bool,
    pub margin: u64,
    /// A message to an agent whose cache expired compacts it first.
    pub after_expiry: bool,
    /// Below this context, in tokens, neither of the two compacts.
    pub minimum: u64,
    /// Each provider's cache lifetime in seconds, in the daemon's order; none when unknown.
    pub lifetimes: Vec<(String, Option<u64>)>,
}

impl Compaction {
    pub fn of(value: &Value) -> Compaction {
        let compactor = &value["compactor"];
        let text = |key: &str| compactor[key].as_str().map(str::to_owned);
        Compaction {
            compactor: text("provider").map(|provider| (provider, text("model"), text("effort"))),
            picked: compactor["picked"] == true,
            by_agent: value["summary"] == "agent",
            automatic: value["automatic"] != false,
            threshold: value["threshold"].as_u64().unwrap_or(70),
            maximum: value["maximum"].as_u64(),
            kept: value["kept"].as_u64().unwrap_or(20_000),
            before_expiry: value["before_expiry"] == true,
            margin: value["margin"].as_u64().unwrap_or(5),
            after_expiry: value["after_expiry"] != false,
            minimum: value["minimum"].as_u64().unwrap_or(50_000),
            lifetimes: value["lifetimes"]
                .as_object()
                .map(|lifetimes| {
                    lifetimes
                        .iter()
                        .map(|(provider, seconds)| (provider.clone(), seconds.as_u64()))
                        .collect()
                })
                .unwrap_or_default(),
        }
    }
}

/// The thresholds the compaction's page offers, in percent; the daemon takes 10 to 95.
pub const THRESHOLDS: [u64; 5] = [50, 60, 70, 80, 90];
/// The maximum sizes it offers, in tokens, after No ceiling.
pub const MAXIMUMS: [u64; 4] = [100_000, 150_000, 200_000, 400_000];
/// A value of the compaction offered as a segment: its key, its words and the value.
type Choice = (&'static str, &'static str, u64);
/// The margins before a cache's expiry it offers, in minutes; the daemon takes 1 to 30.
pub const MARGINS: [Choice; 4] = [
    ("2", "2 min", 2),
    ("5", "5 min", 5),
    ("10", "10 min", 10),
    ("15", "15 min", 15),
];
/// The minimum sizes of the compaction around the cache's expiry it offers, in tokens.
pub const MINIMUMS: [Choice; 4] = [
    ("20000", "20,000", 20_000),
    ("50000", "50,000", 50_000),
    ("100000", "100,000", 100_000),
    ("200000", "200,000", 200_000),
];
/// The labels of the three segmented choices: their unit, which their words leave out.
const KEPT_LABEL: &str = "Recent messages kept as they are, in tokens";
const MARGIN_LABEL: &str = "How long before";
const MINIMUM_LABEL: &str = "Not below, in tokens";
/// The sizes kept word for word it offers, in tokens.
pub const KEPTS: [Choice; 4] = [
    ("5000", "5,000", 5_000),
    ("10000", "10,000", 10_000),
    ("20000", "20,000", 20_000),
    ("40000", "40,000", 40_000),
];

/// Why Omarchy cannot be chosen here, in the window's words: the kit's when its theme cannot be
/// used, ours when this is not an Omarchy desktop.
fn omarchy_refused(cx: &gpui_kit::App) -> Option<String> {
    let why = appearance::refused(crate::OMARCHY, cx)?;
    Some(match appearance::fallback(crate::OMARCHY, cx) {
        Some(_) => why,
        None => "Not an Omarchy desktop: the window uses Flottille's colours.".to_owned(),
    })
}

/// A provider's name as the window shows it.
fn provider_title(provider: &str) -> &str {
    match provider {
        "claude" => "Claude",
        "codex" => "Codex",
        "opencode" => "OpenCode",
        other => other,
    }
}

/// The compaction's row of Features.
const COMPACTION_LINE: &str = "Long conversations summarised so agents keep going.";

/// Where and how the compaction acts (`**` around the words found elsewhere in the window).
const COMPACTION_USAGE: &str = "Automatic past the threshold below, or **Compact** in a session's \
     ⋯ menu, or the **Compact** control in its composer, left of Send, once the cache expired.";

/// What the compaction's switch says under its label.
pub const COMPACTION_HINT: &str = "When an agent's context fills up, its conversation is \
     summarised and it goes on from the summary. Off, each program compacts on its own.";

/// What the section of the new sessions says under its title.
pub const NEW_SESSIONS_SENTENCE: &str = "What a session starts on when its project says nothing \
     and you pick nothing: left alone, the provider's own recommendation.";

/// What the mode's row says under its label: which sessions it is for.
pub const NEW_SESSION_MODE_HINT: &str =
    "Sessions agents start, and children, keep their own rules.";

/// What the page says once when Full is chosen for new sessions: what Full lends.
pub const FULL_LENDS: &str = "In Full, a session's commands run as yours, as in your terminal: \
     nothing is held back, the vault included.";

/// The modes of a new session, in the order of the choice: the daemon's word and the word said.
const NEW_SESSION_MODES: [(&str, &str); 3] = [("ask", "Ask"), ("auto", "Auto"), ("full", "Full")];

/// What the page says of the summary's cost, under the model that writes it.
pub const COMPACTOR_COST: &str = "Each summary is a turn of this model, on your own quota.";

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

    /// The index of its tab in [`SECTIONS`].
    fn tab(&self) -> usize {
        let key = match self {
            Reveal::Providers | Reveal::Rules | Reveal::Sessions => "agents",
            Reveal::Judge | Reveal::Guidance => "approvals",
            Reveal::Compaction | Reveal::Feature(_) => "features",
            Reveal::Vault => "vault",
            Reveal::Version => "general",
            Reveal::Machines => "machines",
        };
        SECTIONS
            .iter()
            .position(|(k, _)| *k == key)
            .expect("a tab of the page")
    }
}

/// The developer mode as the daemon says it (`developer.show`).
#[derive(Clone, Debug, PartialEq)]
pub struct Developer {
    /// Whether the daemon logs what it decides.
    pub log: bool,
    /// Where.
    pub file: String,
    /// Whether the daemon and the window record timings (`docs/developer.md`, "Timings").
    pub timings: bool,
    /// Where.
    pub timings_file: String,
}

/// The limits the Tool results select offers, in characters; Off comes after them. The daemon
/// takes any number from 4,000 to 40,000 (`docs/protocol.md`): a file edited by hand keeps its
/// own, shown as one more option.
pub const LIMITS: [usize; 4] = [4_000, 8_000, 16_000, 32_000];

/// What the Long tool results section says under its title.
const TOOL_RESULTS_SENTENCE: &str = "A longer result reaches the agent as its start and its end; \
     the agent reads the rest when it needs it.";

/// What the switch that says a file is unchanged does, under its label.
pub const UNCHANGED_HINT: &str = "A file the agent already read and that has not changed \
     since is answered in one line, unless the session was compacted.";

/// What the switch that offers the outline of a file does, under its label.
pub const OUTLINE_HINT: &str = "An agent can ask for the declarations of a Rust, TypeScript, \
     JavaScript, Python or Go file instead of reading it; it still reads a file before changing \
     it.";

/// What the switch that filters the output of commands does, under its label.
pub const FILTERS_HINT: &str = "The progress a command prints for a person (compiler lines, \
     downloads, passing tests) is left out of what the agent reads; every line that says an \
     error, a warning or a place stays, and the agent can read the whole output.";

/// The days the Sessions select offers. The daemon takes any number from 1 to 90
/// (`docs/protocol.md`): a file edited by hand keeps its own, shown as one more option.
pub const DAYS: [u64; 7] = [1, 3, 7, 14, 30, 60, 90];

/// The days a first switch on chooses.
const FIRST_DAYS: u64 = 7;

/// What the Sessions switch does, under its label.
pub const SESSIONS_HINT: &str =
    "Ends a session idle for the days below. One with work waiting is never ended.";

/// What the switch that resumes sessions at their quota's reset does, under its label.
pub const RESUME_HINT: &str = "What waited goes then, in one turn. A session or a bot can choose \
     otherwise in its bar.";

/// What the Notifications section says of what rings.
pub const NOTIFICATIONS_HINT: &str = "What rings is a notification of this desktop when the \
    window is not focused, a toast in the window when it is, with a short sound. Choose below \
    what rings, and when.";

/// The minutes the reminder's select offers. The daemon takes any number from 1 to 30
/// (`docs/protocol.md`): a file edited by hand keeps its own, shown as one more option.
pub const REMIND_MINUTES: [u64; 7] = [1, 2, 3, 5, 10, 15, 30];

/// The minutes a first switch on chooses: the daemon's default.
const FIRST_REMIND: u64 = 3;

/// What the switch that reminds agents of what is unanswered does, under its label.
pub const REMIND_HINT: &str = "An agent whose question or held call is still unanswered after \
     the minutes below is told once to go on with what does not need the answer.";

/// What the developer mode's switch logs, under its label.
pub const DEVELOPER_HINT: &str = "Why each call was allowed, held or refused, one JSON line each, \
     secrets masked. For working on Flottille.";

/// What the timings' switch records, under its label.
pub const TIMINGS_HINT: &str = "Where the time goes when Flottille is slow: methods, counts, sizes \
     and durations, never a text of yours. To send back.";

/// What the findings say under their title.
const FINDINGS_HINT: &str = "What agents reported about Flottille itself: bugs, frictions and \
     ideas. Export them for the agent that files the issues.";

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
    /// Claude's accounts, and the one new sessions start on.
    accounts: Entity<crate::accounts::AccountsSection>,
    /// The projects this machine hides: this machine's own, whichever machine's page this is.
    hidden: Entity<crate::hidden::Hidden>,
    /// The tab chosen: the index of its section in [`SECTIONS`].
    tab: usize,
    /// The row of Features whose page is open, by its key: kept while another tab is shown.
    feature: Option<String>,
    /// The views of the parts the page draws inside a `Subpage` or a `Fold`, made once.
    parts: HashMap<Part, Entity<PagePart>>,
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

/// A judge, or a compactor, as the daemon lists it: its provider and its model, the provider's
/// default when none.
pub type Judge = (String, Option<String>);

/// What the judge's switch says under its label.
pub const JUDGE_HINT: &str = "The rules let through what is known to be harmless; the model allows the \
     rest or asks you. It never denies.";

/// Where and how the judge acts (`**` around the words found elsewhere in the window).
pub const JUDGE_USAGE: &str = "Used by sessions in **Auto**, chosen in each session's composer. \
     Base calls always come to you.";

/// What the page says of the judge's cost, under its model.
pub const JUDGE_QUOTA: &str = "Each decision is a turn of this model, on your own quota.";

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
        judge_guidance: Entity<RulesEditor>,
        compaction_guidance: Entity<RulesEditor>,
        workspaces: Entity<WorkspacesFolder>,
        notifications: Entity<NotificationSettings>,
        travelled: Entity<crate::travelled_folder::TravelledFolder>,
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
            judge_guidance,
            compaction_guidance,
            compaction: None,
            compaction_pending: false,
            workspaces,
            notifications,
            travelled,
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
            more: None,
            web_key: None,
            web_saving: false,
            web_refused: None,
            scroll: ScrollHandle::new(),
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
            Reveal::Guidance => self.scroll_to(&APPROVALS_BLOCKS, "guidance"),
            Reveal::Rules => self.scroll_to(&AGENTS_BLOCKS, "rules"),
            Reveal::Sessions => self.scroll_to(&AGENTS_BLOCKS, "sessions"),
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
            Reveal::Version => self.scroll_to(&GENERAL_BLOCKS, "version"),
        }
        cx.notify();
    }

    fn scroll_to(&self, blocks: &[&str], block: &str) {
        let at = blocks
            .iter()
            .position(|key| *key == block)
            .expect("a block of the tab");
        // The sentence of another machine's page is the first child of what scrolls (#1366): the
        // blocks come after it, drawn or not.
        self.scroll.scroll_to_top_of_item(at + LEADING_CHILDREN);
    }

    pub fn rules(&self) -> &Entity<RulesEditor> {
        &self.rules
    }

    pub fn about(&self) -> &Entity<AboutEditor> {
        &self.about
    }

    pub fn all_settings(&self) -> &Entity<AllSettings> {
        &self.all_settings
    }

    pub fn judge_guidance(&self) -> &Entity<RulesEditor> {
        &self.judge_guidance
    }

    pub fn compaction_guidance(&self) -> &Entity<RulesEditor> {
        &self.compaction_guidance
    }

    /// The user's title rule for every project.
    pub fn title_rule(&self) -> &Entity<crate::conventions::Convention> {
        &self.title_rule
    }

    /// The compaction as the daemon last said it.
    pub fn compaction(&self) -> Option<&Compaction> {
        self.compaction.as_ref()
    }

    /// Asks the daemon to change the compaction's settings: the fields of `params` only.
    pub fn set_compaction(&mut self, params: Value, cx: &mut Context<Self>) {
        if self.compaction_pending || self.compaction.is_none() {
            return;
        }
        self.compaction_pending = true;
        self.shell.perform(Command::CompactionSet { params }, cx);
        cx.notify();
    }

    /// The daemon's answer to a read or a change: a change refused stays as it was, and a toast
    /// says why.
    pub fn compaction_answered(
        &mut self,
        shown: Result<Compaction, String>,
        written: bool,
        cx: &mut Context<Self>,
    ) {
        if written {
            self.compaction_pending = false;
        }
        match shown {
            Ok(shown) => {
                if written {
                    toast(
                        Toast::success("Compaction saved")
                            .detail("It applies at the next end of a turn."),
                        cx,
                    );
                }
                self.compaction = Some(shown);
            }
            Err(why) if written => toast(
                Toast::failure("The compaction was not changed").detail(why),
                cx,
            ),
            Err(_) => {}
        }
        cx.notify();
    }

    /// The compaction's page of Features (`docs/extensions.md`, "Compaction"): its switch, its
    /// sentence and its usage line, and while it is on the summary's model, "Compact
    /// automatically" with the threshold under it, "More settings" folded, and what a summary
    /// keeps.
    fn compaction_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let shown = self.compaction.clone().unwrap_or(Compaction {
            compactor: None,
            picked: false,
            by_agent: false,
            automatic: true,
            threshold: 70,
            maximum: None,
            kept: 20_000,
            before_expiry: false,
            margin: 5,
            after_expiry: true,
            minimum: 50_000,
            lifetimes: Vec::new(),
        });
        let off = self.compaction.is_none() || self.compaction_pending;
        let this = cx.entity().downgrade();
        let some = shown.compactor.is_some() || shown.by_agent;
        let switch = Switch::new("compaction-switch", some, "Compact long conversations")
            .hint(COMPACTION_HINT)
            .disabled(off)
            .on_click(cx.listener(move |this, _, _, cx| {
                let on = this
                    .compaction
                    .as_ref()
                    .is_some_and(|c| c.compactor.is_some() || c.by_agent);
                let params = if on {
                    json!({"compactor": "none", "summary": "compactor"})
                } else {
                    json!({"compactor": "pick"})
                };
                this.set_compaction(params, cx)
            }));
        let chosen = match (&shown.compactor, shown.by_agent) {
            (_, true) => Chosen::Choice("agent".into()),
            (Some((provider, model, _)), false) => {
                self.providers.chosen_running(provider, model.as_deref())
            }
            (None, false) => Chosen::First,
        };
        // Marked recommended: the model Flottille picks for the compactor.
        let smallest = Providers::smallest();
        let summary = ModelChoice::new("compaction-summary", "Summary written by", chosen)
            .choice(
                "agent",
                "The session's own agent",
                "The agent summarises its own conversation, in its session.",
            )
            .models(self.providers.model_entries_giving(&smallest))
            .effort(
                shown
                    .compactor
                    .as_ref()
                    .and_then(|(_, _, effort)| effort.clone().map(Into::into)),
            )
            .picked(shown.picked)
            .cost(COMPACTOR_COST)
            .disabled(off)
            .on_choose({
                let this = this.clone();
                let providers = self.providers.clone();
                move |chosen, effort, _, cx| {
                    let params = match chosen {
                        Chosen::Model(provider, model) => json!({
                            "summary": "compactor",
                            "compactor": {
                                "provider": provider,
                                "model": model.map(|m| m.to_string()).or_else(|| {
                                    providers.recommended(&provider, &smallest)
                                }),
                                "effort": effort,
                            },
                        }),
                        _ => json!({"summary": "agent"}),
                    };
                    this.update(cx, |this, cx| this.set_compaction(params, cx))
                        .ok();
                }
            });
        let automatic = Switch::new(
            "compaction-automatic",
            shown.automatic,
            "Compact automatically",
        )
        .hint("At the end of a turn, past the threshold. Off, only when you ask.")
        .disabled(off)
        .on_click(cx.listener(move |this, _, _, cx| {
            let on = this.compaction.as_ref().is_some_and(|c| c.automatic);
            this.set_compaction(json!({"automatic": !on}), cx)
        }));
        let select = Self::compaction_select(off, this);
        let threshold = select(
            "compaction-threshold",
            THRESHOLDS.iter().map(|v| Some(*v)).collect(),
            Some(shown.threshold),
            |v| format!("{} % of the context window", v.unwrap_or(0)),
            "threshold",
        );
        let more = self.more_settings(window, cx);
        let card = div()
            .id("compaction")
            .p(space::LG)
            .flex()
            .flex_col()
            .rounded(px(12.))
            .bg(p.card)
            .border_1()
            .border_color(p.line)
            .child(switch)
            .child(div().pt(space::SM).child(crate::extensions::usage_line(
                "compaction-usage",
                COMPACTION_USAGE,
                cx,
            )))
            .child(presence(
                "compaction-summary-block",
                some,
                div().pt(space::MD).child(summary),
            ))
            .child(presence(
                "compaction-settings-block",
                some,
                div()
                    .pt(space::MD)
                    .flex()
                    .flex_col()
                    .child(automatic)
                    .child(
                        presence(
                            "compaction-threshold-block",
                            shown.automatic,
                            Field::new(
                                "compaction-threshold-field",
                                "When the context reaches",
                                threshold,
                            ),
                        )
                        .space(space::MD),
                    )
                    .child(spaced(space::MD, more)),
            ))
            .test_support();
        div()
            .flex()
            .flex_col()
            .child(enter("compaction-page-enter", 0, card))
            .child(
                presence(
                    "compaction-guidance-block",
                    some,
                    self.compaction_guidance.clone(),
                )
                .space(space::XXL),
            )
            .into_any_element()
    }

    /// The state of the web search's key as the vault lists it: `set`, `missing` or `refused`.
    pub fn web_key_state(&self, cx: &gpui_kit::App) -> &'static str {
        let keys = self.vault.read(cx).keys().unwrap_or_default();
        match keys.iter().find(|key| key.feature == WEB_KEY) {
            None => "missing",
            Some(key) if key.state == "refused" => "refused",
            Some(_) => "set",
        }
    }

    /// The web search's masked key field, once its page was drawn.
    pub fn web_key_input(&self) -> Option<&Entity<gpui_kit::base::input::InputState>> {
        self.web_key.as_ref()
    }

    /// Save on the web's page: the key typed goes to the daemon and leaves the field.
    pub fn save_web_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.web_key.clone() else {
            return;
        };
        let secret = field.read(cx).value().to_string();
        if secret.is_empty() || self.web_saving {
            return;
        }
        field.update(cx, |field, cx| field.set_value("", window, cx));
        self.web_saving = true;
        self.web_refused = None;
        crate::commands::perform_later(
            &self.shell,
            Command::SetFeatureKey {
                feature: WEB_KEY.to_owned(),
                secret: KeyTyped(secret),
            },
            cx,
        );
        cx.notify();
    }

    /// The daemon's answer to a key set from a page of Features: a toast when it is set, the
    /// refusal under the field when not.
    pub fn feature_key_answered(
        &mut self,
        feature: &str,
        refused: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if feature != WEB_KEY {
            return;
        }
        self.web_saving = false;
        match refused {
            None => toast(Toast::success("The Brave Search key is saved"), cx),
            Some(why) => self.web_refused = Some(why),
        }
        cx.notify();
    }

    /// The web's page of Features: what it does, then the Brave Search key, masked, with its
    /// state under it (`docs/vault.md`, "Feature keys").
    fn web_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let field = match &self.web_key {
            Some(field) => field.clone(),
            None => {
                let field = cx.new(|cx| {
                    let mut field = gpui_kit::base::input::InputState::new(window, cx).masked(true);
                    gpui_design_system::follow_theme(&mut field, cx);
                    field
                });
                cx.subscribe(&field, |this, _, event, cx| {
                    if matches!(event, gpui_kit::base::input::InputEvent::Change)
                        && this.web_refused.take().is_some()
                    {
                        cx.notify();
                    }
                })
                .detach();
                self.web_key = Some(field.clone());
                field
            }
        };
        let state = self.web_key_state(cx);
        let mut said = div().flex().flex_col();
        for (name, text, ink) in [
            ("set", "Set", p.ok),
            ("missing", "Missing", p.mute),
            ("refused", "Refused by Brave", p.fail),
        ] {
            said = said.child(presence(
                SharedString::from(format!("web-key-state-{name}")),
                state == name,
                div()
                    .id(SharedString::from(format!("web-key-{name}")))
                    .reads(SharedString::from(format!("Key: {text}")))
                    .text_size(px(12.))
                    .text_color(ink)
                    .child(format!("Key: {text}"))
                    .test_support(),
            ));
        }
        let hint = match state {
            "missing" => {
                "A Brave Search API key; its free plan is enough. Kept by your keyring, \
                          never shown again."
            }
            _ => "Type a new key to replace it. Kept by your keyring, never shown again.",
        };
        let card = div()
            .id("web")
            .p(space::LG)
            .flex()
            .flex_col()
            .gap(space::SM)
            .rounded(px(12.))
            .bg(p.card)
            .border_1()
            .border_color(p.line)
            .child(
                div()
                    .id("web-sentence")
                    .reads(WEB_SENTENCE)
                    .text_size(px(12.5))
                    .text_color(p.mute)
                    .child(WEB_SENTENCE)
                    .test_support(),
            )
            .child(
                Field::new(
                    "web-key-field",
                    "Brave Search key",
                    crate::commands::boxed(
                        "web-key",
                        gpui_kit::base::input::Input::new(&field),
                        cx,
                    ),
                )
                .hint(hint),
            )
            .child(said)
            .child(crate::commands::problem_line(
                "web-key-error",
                self.web_refused.clone().map(SharedString::from),
                space::SM,
                cx,
            ))
            .child(
                div().flex().child(
                    Button::primary("web-key-save", "Save")
                        .disabled(self.web_saving)
                        .on_click(cx.listener(|this, _, window, cx| this.save_web_key(window, cx))),
                ),
            )
            .test_support();
        div()
            .flex()
            .flex_col()
            .child(enter("web-page-enter", 0, card))
            .into_any_element()
    }

    /// A select of numbers, one of which is chosen, for a setting of the compaction: the value in
    /// force is offered too when a file edited by hand holds another.
    #[allow(clippy::type_complexity)]
    fn compaction_select(
        off: bool,
        this: WeakEntity<Self>,
    ) -> impl Fn(
        &'static str,
        Vec<Option<u64>>,
        Option<u64>,
        fn(Option<u64>) -> String,
        &'static str,
    ) -> Select {
        move |id, values, now, label, key| {
            let mut values = values;
            if !values.contains(&now) {
                values.push(now);
                values.sort();
            }
            let at = values.iter().position(|v| *v == now).unwrap_or(0);
            let options = values.iter().map(|v| {
                SelectOption::new(
                    SharedString::from(v.map_or("none".to_owned(), |v| v.to_string())),
                    SharedString::from(label(*v)),
                )
            });
            let picked = values.clone();
            let this = this.clone();
            Select::new(id, options, at)
                .disabled(off)
                .on_choose(move |index, _, cx| {
                    let value = picked[index].map_or(json!("none"), |v| json!(v));
                    this.update(cx, |this, cx| this.set_compaction(json!({key: value}), cx))
                        .ok();
                })
        }
    }

    /// A setting of the compaction among four values: a segmented choice (rule 13), its highlight
    /// sliding to the one clicked. A value a file edited by hand holds outside the four is offered
    /// in a select beside them, as the others are.
    #[allow(clippy::too_many_arguments)]
    fn compaction_choice(
        off: bool,
        this: WeakEntity<Self>,
        id: &'static str,
        label: &'static str,
        choices: &'static [Choice; 4],
        now: u64,
        said: fn(Option<u64>) -> String,
        key: &'static str,
    ) -> AnyElement {
        let Some(at) = choices.iter().position(|(_, _, value)| *value == now) else {
            let values = choices.iter().map(|(_, _, value)| Some(*value)).collect();
            return Self::compaction_select(off, this)(id, values, Some(now), said, key)
                .into_any_element();
        };
        Segmented::new(
            id,
            label,
            choices.iter().map(|(key, words, _)| (*key, *words)),
            at,
        )
        .disabled(off)
        .on_choose(move |index, _, cx| {
            let value = choices[index].2;
            this.update(cx, |this, cx| this.set_compaction(json!({key: value}), cx))
                .ok();
        })
        .into_any_element()
    }

    /// "More settings": a header with a turning chevron, and under it, folded, what is rarely
    /// set.
    fn more_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let page = cx.entity();
        let fold = match self.more.clone() {
            Some(fold) => fold,
            None => {
                let content: AnyView = self.part_view(Part::CompactionMore, cx).into();
                let fold = cx.new(|_| Fold::new("compaction-more-fold", content, false));
                self.more = Some(fold.clone());
                fold
            }
        };
        let open = fold.read(cx).is_open();
        let turned = turning("compaction-more-chevron", open, window, cx);
        let header = hoverable(
            div()
                .id("compaction-more")
                .aria_label("More settings")
                .flex()
                .items_center()
                .gap(space::XS)
                .cursor_pointer()
                .text_size(px(12.5))
                .child(icon(Icon::Chevron).size(px(12.)).with_transformation(
                    Transformation::rotate(radians(-std::f32::consts::FRAC_PI_2 * turned)),
                ))
                .child("More settings")
                .presses({
                    let fold = fold.clone();
                    move |_, _, cx| {
                        fold.update(cx, |fold, cx| fold.toggle(cx));
                        page.update(cx, |_, cx| cx.notify());
                    }
                }),
            move |d, t| d.text_color(gpui_design_system::color::mix(p.faint, p.text, t)),
        );
        div()
            .flex()
            .flex_col()
            .gap(space::SM)
            .child(header)
            .child(fold)
            .into_any_element()
    }

    /// What "More settings" holds: the maximum size, the messages kept as they are, the two
    /// settings around the cache's expiry and the cache lifetime of each provider.
    fn compaction_more(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let shown = self.compaction.clone().unwrap_or(Compaction {
            compactor: None,
            picked: false,
            by_agent: false,
            automatic: true,
            threshold: 70,
            maximum: None,
            kept: 20_000,
            before_expiry: false,
            margin: 5,
            after_expiry: true,
            minimum: 50_000,
            lifetimes: Vec::new(),
        });
        let off = self.compaction.is_none() || self.compaction_pending;
        let select = Self::compaction_select(off, cx.entity().downgrade());
        let mut maximums: Vec<Option<u64>> = vec![None];
        maximums.extend(MAXIMUMS.iter().map(|v| Some(*v)));
        let maximum = select(
            "compaction-maximum",
            maximums,
            shown.maximum,
            |v| match v {
                None => "No ceiling".to_owned(),
                Some(v) => format!("{} tokens", grouped(v as usize)),
            },
            "maximum",
        );
        let this = cx.entity().downgrade();
        let tokens = |v: Option<u64>| format!("{} tokens", grouped(v.unwrap_or(0) as usize));
        let kept = Self::compaction_choice(
            off,
            this.clone(),
            "compaction-kept",
            KEPT_LABEL,
            &KEPTS,
            shown.kept,
            tokens,
            "kept",
        );
        let before_expiry = Switch::new(
            "compaction-before-expiry",
            shown.before_expiry,
            "Compact an idle agent before its cache expires",
        )
        .disabled(off)
        .on_click(cx.listener(move |this, _, _, cx| {
            let on = this.compaction.as_ref().is_some_and(|c| c.before_expiry);
            this.set_compaction(json!({"before_expiry": !on}), cx)
        }));
        let margin = Self::compaction_choice(
            off,
            this.clone(),
            "compaction-margin",
            MARGIN_LABEL,
            &MARGINS,
            shown.margin,
            |v| format!("{} minutes before", v.unwrap_or(0)),
            "margin",
        );
        let after_expiry = Switch::new(
            "compaction-after-expiry",
            shown.after_expiry,
            "Compact when a session comes back after its cache expired",
        )
        .disabled(off)
        .on_click(cx.listener(move |this, _, _, cx| {
            let on = this.compaction.as_ref().is_some_and(|c| c.after_expiry);
            this.set_compaction(json!({"after_expiry": !on}), cx)
        }));
        let minimum = Self::compaction_choice(
            off,
            this,
            "compaction-minimum",
            MINIMUM_LABEL,
            &MINIMUMS,
            shown.minimum,
            tokens,
            "minimum",
        );
        let lifetimes = shown
            .lifetimes
            .iter()
            .map(|(provider, seconds)| {
                let title = provider_title(provider);
                match seconds {
                    Some(seconds) if seconds % 3_600 == 0 => {
                        format!("{title}: {} hour", seconds / 3_600).replace(" 1 hour", " an hour")
                    }
                    Some(seconds) => format!("{title}: {} minutes", seconds / 60),
                    None => format!("{title}: unknown, neither compacts"),
                }
            })
            .collect::<Vec<_>>()
            .join(" · ");
        div()
            .flex()
            .flex_col()
            .pl(space::LG)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space::MD)
                    .child(Field::new("compaction-maximum-field", "Or above", maximum))
                    .child(Field::new("compaction-kept-field", KEPT_LABEL, kept))
                    .child(before_expiry),
            )
            .child(
                presence(
                    "compaction-margin-block",
                    shown.before_expiry,
                    Field::new("compaction-margin-field", MARGIN_LABEL, margin),
                )
                .space(space::MD),
            )
            .child(
                div()
                    .mt(space::MD)
                    .flex()
                    .flex_col()
                    .gap(space::MD)
                    .child(after_expiry)
                    .child(Field::new(
                        "compaction-minimum-field",
                        MINIMUM_LABEL,
                        minimum,
                    ))
                    .child(
                        div()
                            .id("compaction-lifetimes")
                            .text_size(px(12.))
                            .text_color(p.faint)
                            .reads(SharedString::from(format!(
                                "Prompt cache lifetimes. {lifetimes}"
                            )))
                            .child(format!("Prompt cache lifetimes. {lifetimes}"))
                            .test_support(),
                    ),
            )
            .into_any_element()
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

    pub fn set_providers(&mut self, providers: &Providers, cx: &mut Context<Self>) {
        // A switch shows what it was asked to become until the daemon lists it so.
        self.pending
            .retain(|name, enabled| providers.get(name).is_some_and(|p| p.enabled != *enabled));
        if self.judge_turning == Some(providers.judge.is_some()) {
            self.judge_turning = None;
        }
        let claude = providers.get("claude");
        let accounts = claude.and_then(|claude| claude.accounts.clone());
        let api_key = claude.and_then(|claude| claude.api_key.clone());
        self.accounts
            .update(cx, |section, cx| section.set(accounts, api_key, cx));
        if providers.known && providers.error.is_none() {
            let rule = providers.new_session_title_rule.clone().unwrap_or_default();
            self.title_rule
                .update(cx, |section, cx| section.known(rule, cx));
        }
        self.memory
            .update(cx, |memory, cx| memory.set_providers(providers, cx));
        if self.providers != *providers {
            self.providers = providers.clone();
            cx.notify();
        }
    }

    /// The daemon's answer to a switch: on a refusal the switch goes back, and a toast says why.
    pub fn answered(&mut self, name: &str, refused: Option<String>, cx: &mut Context<Self>) {
        match refused {
            Some(why) => {
                self.pending.remove(name);
                let title = self
                    .providers
                    .get(name)
                    .map_or_else(|| name.to_owned(), |p| p.title.clone());
                toast(
                    Toast::failure(format!("{title} was not switched")).detail(why.clone()),
                    cx,
                );
                self.refused.insert(name.to_owned(), why);
            }
            None => {
                self.refused.remove(name);
            }
        }
        cx.notify();
    }

    /// The start check of a provider made again: the daemon says Checking… until it is done.
    fn check_provider(&mut self, name: &str, cx: &mut Context<Self>) {
        let command = Command::CheckProvider {
            name: name.to_owned(),
        };
        self.shell.perform(command, cx);
        self.sign_in
            .update(cx, |section, cx| section.check(name, cx));
    }

    /// The daemon's answer to a start check asked again: a toast says a refusal.
    pub fn provider_checked(
        &mut self,
        name: &str,
        refused: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(why) = refused else { return };
        let title = self
            .providers
            .get(name)
            .map_or_else(|| name.to_owned(), |p| p.title.clone());
        toast(
            Toast::failure(format!("{title} was not checked")).detail(why),
            cx,
        );
    }

    fn flip(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(provider) = self.providers.get(name) else {
            return;
        };
        if self.pending.contains_key(name) {
            return;
        }
        let enabled = !provider.enabled;
        self.pending.insert(name.to_owned(), enabled);
        self.refused.remove(name);
        let command = Command::SetProvider {
            name: name.to_owned(),
            enabled,
        };
        self.shell.perform(command, cx);
        cx.notify();
    }

    /// The judge as the page shows it: `None`, or a provider's title and the model.
    pub fn judge_shown(&self) -> (String, Option<String>) {
        match &self.providers.judge {
            None => ("No judge".into(), None),
            Some((name, model)) => {
                let title = self
                    .providers
                    .get(name)
                    .map_or_else(|| name.clone(), |p| p.title.clone());
                (
                    title,
                    Some(self.providers.model_line(name, model.as_deref())),
                )
            }
        }
    }

    /// Asks the daemon for this judge, or for none.
    pub fn choose_judge(&mut self, judge: Option<Judge>, cx: &mut Context<Self>) {
        if self.judge_pending || judge == self.providers.judge {
            cx.notify();
            return;
        }
        self.judge_pending = true;
        self.judge_refused = None;
        let (provider, model) = match judge {
            Some((provider, model)) => (Some(provider), model),
            None => (None, None),
        };
        self.shell
            .perform(Command::SetJudge { provider, model }, cx);
        cx.notify();
    }

    /// Whether the judge's switch shows it on: what it was asked to become while the daemon has
    /// not answered.
    pub fn judge_on(&self) -> bool {
        self.judge_turning
            .unwrap_or_else(|| self.providers.judge.is_some())
    }

    /// The judge's switch: off writes no judge (`judge = "none"`), on asks the daemon to pick
    /// one as for a user who never chose.
    fn flip_judge(&mut self, cx: &mut Context<Self>) {
        if self.judge_pending {
            return;
        }
        let on = !self.judge_on();
        self.judge_turning = Some(on);
        if !on {
            self.choose_judge(None, cx);
            return;
        }
        self.judge_pending = true;
        self.judge_refused = None;
        self.shell.perform(Command::PickJudge, cx);
        cx.notify();
    }

    /// The daemon's answer to a judge chosen: a toast says it.
    pub fn judge_answered(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        self.judge_pending = false;
        if refused.is_some() {
            self.judge_turning = None;
        }
        match &refused {
            Some(why) => toast(
                Toast::failure("The judge was not changed").detail(why.clone()),
                cx,
            ),
            None => toast(
                Toast::success("Auto judge saved").detail("It decides the next judgement."),
                cx,
            ),
        }
        self.judge_refused = refused;
        cx.notify();
    }

    /// Asks the daemon for what new sessions start on: the provider, and its model and effort,
    /// or `None` for what each provider proposes.
    pub fn choose_new_session(&mut self, chosen: Option<NewSession>, cx: &mut Context<Self>) {
        if self.new_session_pending || chosen == self.providers.new_session {
            cx.notify();
            return;
        }
        self.new_session_pending = true;
        let (provider, model, effort) = match chosen {
            Some((provider, model, effort)) => (Some(provider), model, effort),
            None => (None, None, None),
        };
        self.shell.perform(
            Command::SetNewSession {
                provider,
                model,
                effort,
            },
            cx,
        );
        cx.notify();
    }

    /// The mode new sessions start in as the page shows it: the one asked for while the daemon
    /// has not listed it, else what the machine keeps (Auto until it said).
    fn new_session_mode_shown(&self) -> &str {
        self.new_session_mode_pending
            .as_deref()
            .or(self.providers.new_session_mode.as_deref())
            .unwrap_or("auto")
    }

    /// Asks the daemon for the mode a new session starts in.
    pub fn choose_new_session_mode(&mut self, mode: &str, cx: &mut Context<Self>) {
        if self.new_session_mode_pending.is_some() || self.new_session_mode_shown() == mode {
            return;
        }
        self.new_session_mode_pending = Some(mode.to_owned());
        let mode = mode.to_owned();
        self.shell.perform(Command::SetNewSessionMode { mode }, cx);
        cx.notify();
    }

    /// The daemon's answer to what new sessions start on: a toast says it.
    pub fn new_session_answered(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        self.new_session_pending = false;
        match refused {
            Some(why) => toast(
                Toast::failure("New sessions were not changed").detail(why),
                cx,
            ),
            None => toast(
                Toast::success("New sessions saved").detail("They apply to the next session."),
                cx,
            ),
        }
        cx.notify();
    }

    /// The daemon's answer to the mode new sessions start in: a toast of its own says it.
    pub fn new_session_mode_answered(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        // Taken, the mode stays on the choice while the providers are read again: it never slides
        // back to the old one and forward once more.
        let asked = self.new_session_mode_pending.take();
        if let (None, Some(mode)) = (&refused, asked) {
            self.providers.new_session_mode = Some(mode);
        }
        match refused {
            Some(why) => toast(
                Toast::failure("The mode of new sessions was not changed").detail(why),
                cx,
            ),
            None => toast(
                Toast::success("New session mode saved")
                    .detail("It applies to the next session you start."),
                cx,
            ),
        }
        cx.notify();
    }

    /// What the page says once when what new sessions start on is no longer offered by its
    /// provider: they start on what the provider proposes instead.
    pub fn new_session_fallback(&self) -> Option<String> {
        let (name, model, effort) = self.providers.new_session.as_ref()?;
        let provider = self.providers.get(name)?;
        let offers_model = model
            .as_ref()
            .is_none_or(|model| provider.models.is_none() || provider.model(model).is_some());
        let gone = if !offers_model {
            model.clone()?
        } else {
            let effort = effort.as_ref()?;
            let efforts = crate::composer::efforts_of(provider, model.as_deref())?;
            if efforts.contains(effort) {
                return None;
            }
            effort.clone()
        };
        Some(format!(
            "{} no longer offers {gone}: new sessions start on what it proposes.",
            provider.title
        ))
    }

    /// What new sessions start on as the pickers show it: what the daemon holds, less a model or
    /// an effort its provider no longer offers, which is what a session starts without.
    fn new_session_shown(&self) -> Option<NewSession> {
        let (name, model, effort) = self.providers.new_session.clone()?;
        let provider = self.providers.get(&name)?;
        let model =
            model.filter(|model| provider.models.is_none() || provider.model(model).is_some());
        let effort = effort.filter(|effort| {
            crate::composer::efforts_of(provider, model.as_deref())
                .is_none_or(|efforts| efforts.contains(effort))
        });
        Some((name, model, effort))
    }

    /// The developer mode as the daemon last said it.
    pub fn developer(&self) -> Option<&Developer> {
        self.developer.as_ref()
    }

    /// Whether the developer mode's switch shows it on: what it was asked to become while the
    /// daemon has not answered.
    pub fn developer_on(&self) -> bool {
        self.developer_pending
            .unwrap_or_else(|| self.developer.as_ref().is_some_and(|d| d.log))
    }

    /// Whether the timings' switch shows them recorded.
    pub fn timings_on(&self) -> bool {
        self.timings_pending
            .unwrap_or_else(|| self.developer.as_ref().is_some_and(|d| d.timings))
    }

    /// The summary of the timings as the daemon last said it.
    pub fn timings_said(&self) -> Option<&[String]> {
        self.timings_said.as_deref()
    }

    fn flip_timings(&mut self, cx: &mut Context<Self>) {
        if self.timings_pending.is_some() || self.developer.is_none() {
            return;
        }
        let on = !self.timings_on();
        self.timings_pending = Some(on);
        self.shell.perform(Command::TimingsSet { on }, cx);
        cx.notify();
    }

    /// The daemon's summary of the timings; asked by Copy summary, it goes to the clipboard and a
    /// toast says so.
    pub fn timings_answered(
        &mut self,
        copy: bool,
        said: Result<Vec<String>, String>,
        cx: &mut Context<Self>,
    ) {
        match said {
            Ok(lines) => {
                if copy {
                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(lines.join("\n")));
                    toast(
                        Toast::success("Summary copied")
                            .detail("Paste it in a message: it holds no text of yours."),
                        cx,
                    );
                }
                self.timings_said = Some(lines);
            }
            Err(why) if copy => toast(Toast::failure("Summary not copied").detail(why), cx),
            Err(_) => {}
        }
        cx.notify();
    }

    fn flip_developer(&mut self, cx: &mut Context<Self>) {
        if self.developer_pending.is_some() || self.developer.is_none() {
            return;
        }
        let log = !self.developer_on();
        self.developer_pending = Some(log);
        self.shell.perform(Command::DeveloperSet { log }, cx);
        cx.notify();
    }

    /// The daemon's answer to a read or a switch: a switch refused goes back, and a toast says
    /// why.
    pub fn developer_answered(
        &mut self,
        shown: Result<Developer, String>,
        written: bool,
        cx: &mut Context<Self>,
    ) {
        if written {
            self.developer_pending = None;
            self.timings_pending = None;
        }
        match shown {
            Ok(developer) => self.developer = Some(developer),
            Err(why) if written => toast(
                Toast::failure("Developer mode was not switched").detail(why),
                cx,
            ),
            Err(_) => {}
        }
        cx.notify();
    }

    /// What the daemon says of the desktop's notifications: why it shows none, or nothing.
    pub fn set_desktop(&mut self, why: Option<String>, cx: &mut Context<Self>) {
        if self.desktop_why != why {
            self.desktop_why = why;
            cx.notify();
        }
    }

    /// What rings, and where: the desktop's notification when the window is not focused, a toast
    /// when it is, and a short sound; and the line that says when the desktop shows none.
    fn notifications_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let card = div()
            .id("notifications")
            .p(space::LG)
            .flex()
            .flex_col()
            .rounded(px(12.))
            .bg(p.card)
            .border_1()
            .border_color(p.line)
            .text_size(px(13.))
            .child(div().child(NOTIFICATIONS_HINT))
            .child(
                presence_of(
                    "desktop-notifications-line",
                    self.desktop_why.clone().map(SharedString::from),
                    move |why| {
                        div()
                            .id("desktop-notifications")
                            .reads("This desktop shows no notifications")
                            .flex()
                            .flex_col()
                            .text_size(px(12.5))
                            .child(
                                div()
                                    .text_color(p.text)
                                    .child("This desktop shows no notifications"),
                            )
                            .child(div().text_color(p.mute).child(why))
                            .test_support()
                            .into_any_element()
                    },
                )
                .space(space::MD),
            )
            .test_support();
        Section::new("notifications", "Notifications").child(card)
    }

    /// The daemon's list of the findings: the rows that came unfold, those that left fold away.
    pub fn findings_answered(
        &mut self,
        listed: Result<Vec<crate::findings::Finding>, String>,
        cx: &mut Context<Self>,
    ) {
        let Ok(listed) = listed else { return };
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        self.finding_rows.sync(
            listed
                .iter()
                .map(|finding| (finding.id.to_string(), finding.clone())),
            now,
            reduce,
        );
        self.findings = Some(listed);
        cx.notify();
    }

    /// The forge's word on the issues of the filed findings: each state fades in beside its row.
    pub fn finding_states_answered(
        &mut self,
        states: Result<Vec<(u64, String)>, String>,
        cx: &mut Context<Self>,
    ) {
        // A forge that could not be reached says nothing, and the rows keep the address alone.
        let Ok(states) = states else { return };
        self.finding_states = states
            .into_iter()
            .map(|(id, state)| (id, SharedString::from(state)))
            .collect();
        cx.notify();
    }

    /// The word on the issue of finding `id`, once read.
    pub fn finding_state(&self, id: u64) -> Option<&str> {
        self.finding_states.get(&id).map(SharedString::as_ref)
    }

    /// Settings is scrolled: on the Memory tab, within a screen of its end, its global entries'
    /// next page is read.
    fn near_the_end(&mut self, cx: &mut Context<Self>) {
        if SECTIONS[self.tab.min(SECTIONS.len() - 1)].0 != "memory" {
            return;
        }
        let left = self.scroll.max_offset().y + self.scroll.offset().y;
        if left < self.scroll.bounds().size.height {
            self.memory
                .update(cx, |memory, cx| memory.load_more_global(cx));
        }
    }

    /// The Memory tab.
    pub fn memory(&self) -> &Entity<crate::memory::MemorySettings> {
        &self.memory
    }

    /// The Usage tab.
    pub fn usage(&self) -> &Entity<crate::usage::UsageSection> {
        &self.usage
    }

    /// The Check Flottille section.
    pub fn check(&self) -> &Entity<crate::check::CheckSection> {
        &self.check
    }

    /// The dialog that marks a finding filed.
    pub fn filing(&self) -> &Entity<crate::findings::Filing> {
        &self.filing
    }

    /// The findings as they are listed.
    pub fn findings(&self) -> &[crate::findings::Finding] {
        self.findings.as_deref().unwrap_or_default()
    }

    /// Whether an export was asked and the daemon has not answered.
    pub fn exporting(&self) -> bool {
        self.exporting
    }

    fn export_findings(&mut self, cx: &mut Context<Self>) {
        if self.exporting {
            return;
        }
        self.exporting = true;
        self.shell.perform(Command::FindingsExport, cx);
        cx.notify();
    }

    /// Opens the folder that holds `file` with the system's default handler: Flottille's state
    /// folder, whose `developer.log` and `findings.json` the daemon said the path of.
    fn open_folder_of(&self, file: &str, cx: &mut Context<Self>) {
        let Some(folder) = std::path::Path::new(file).parent() else {
            return;
        };
        let folder = folder.to_owned();
        self.shell
            .update(cx, |shell, _| shell.open_local(&folder))
            .ok();
    }

    /// Where the findings were written, or why they were not: a toast says it.
    pub fn findings_exported(&mut self, done: Result<String, String>, cx: &mut Context<Self>) {
        self.exporting = false;
        match done {
            Ok(file) => {
                let mut said = Toast::success("Findings exported").detail(file.clone());
                // The file is on the machine shown: only this machine's folder opens here.
                if self.of.is_none() {
                    let this = cx.entity().downgrade();
                    said = said.action("Open folder", move |_, cx| {
                        this.update(cx, |this, cx| this.open_folder_of(&file, cx))
                            .ok();
                    });
                }
                toast(said, cx)
            }
            Err(why) => toast(Toast::failure("Findings were not exported").detail(why), cx),
        }
        cx.notify();
    }

    /// What the findings add under the developer mode's switch: the list, and the export that
    /// writes it for the lead agent. It comes with the switch and folds away with it.
    fn findings_block(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let mut list = ListCard::new("findings-list");
        let drawn: Vec<_> = self
            .finding_rows
            .rows()
            .map(|row| (row.key.to_owned(), row.placement, row.value.clone()))
            .collect();
        let open: Vec<u64> = drawn
            .iter()
            .filter(|(_, _, finding)| finding.filed.is_none())
            .map(|(_, _, finding)| finding.id)
            .collect();
        self.finding_menus.retain(|id, _| open.contains(id));
        for id in open {
            if !self.finding_menus.contains_key(&id) {
                let menu = crate::findings::menu(id, self.filing.downgrade(), cx);
                self.finding_menus.insert(id, menu);
            }
        }
        for (key, placement, finding) in drawn {
            let menu = self.finding_menus.get(&finding.id).cloned();
            let state = self.finding_states.get(&finding.id).cloned();
            let row = crate::findings::row(&finding, state, menu, cx);
            list = list.item(
                ElementId::Name(format!("findings-item-{key}").into()),
                placement,
                row,
            );
        }
        let count = self.finding_rows.len();
        // The export is the open ones: the agent that files the issues has nothing to do with
        // the others.
        let open = self
            .findings
            .iter()
            .flatten()
            .filter(|finding| finding.filed.is_none())
            .count();
        let empty = self.findings.as_ref().is_some_and(Vec::is_empty);
        div()
            .id("findings")
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(space::MD)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .gap(space::SM)
                                    .text_size(px(13.))
                                    .child(format!("Findings · {count}"))
                                    .child(
                                        div()
                                            .id("findings-open")
                                            .reads(SharedString::from(format!("{open} open")))
                                            .text_color(p.mute)
                                            .child(format!("{open} open"))
                                            .test_support(),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(p.mute)
                                    .child(FINDINGS_HINT),
                            ),
                    )
                    .child(
                        div().flex_none().child(
                            Button::secondary("findings-export", "Export findings")
                                .leading(Icon::File)
                                .disabled(open == 0 || self.exporting)
                                .on_click(cx.listener(|this, _, _, cx| this.export_findings(cx))),
                        ),
                    ),
            )
            .child(presence("findings-list-block", count > 0, list).space(space::MD))
            .child(self.filing.clone())
            .child(
                presence(
                    "no-findings-block",
                    empty,
                    EmptyLine::new(
                        "no-findings",
                        Icon::Warning,
                        "No finding yet. An agent files one when Flottille got something \
                         wrong, cost it too much, or lacked something.",
                    ),
                )
                .space(space::MD),
            )
    }

    fn developer_section(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let switch = Switch::new(
            "developer-switch",
            self.developer_on(),
            "Log what Flottille decides",
        )
        .hint(DEVELOPER_HINT)
        .disabled(self.developer.is_none() || self.developer_pending.is_some())
        .on_click(cx.listener(|this, _, _, cx| this.flip_developer(cx)));
        let timings = Switch::new("timings-switch", self.timings_on(), "Record timings")
            .hint(TIMINGS_HINT)
            .disabled(self.developer.is_none() || self.timings_pending.is_some())
            .on_click(cx.listener(|this, _, _, cx| this.flip_timings(cx)));
        // The path is the log's: it comes with the switch, folds away with it.
        let file = self
            .developer
            .as_ref()
            .filter(|_| self.developer_on())
            .map(|d| SharedString::from(d.file.clone()));
        // The folder is a path of this computer's file system: another machine's path opens
        // nothing here, so only this machine's own Developer mode has the button, as the path
        // line of this machine is the one that can be opened.
        let own = self.of.is_none();
        let this = cx.entity().downgrade();
        let card = div()
            .id("developer")
            .p(space::LG)
            .flex()
            .flex_col()
            .rounded(px(12.))
            .bg(p.card)
            .border_1()
            .border_color(p.line)
            .child(switch)
            .child(
                presence_of("developer-file-line", file, move |file| {
                    let open = file.clone();
                    let this = this.clone();
                    div()
                        .id("developer-file")
                        .reads(file.clone())
                        .flex()
                        .items_center()
                        .gap(space::SM)
                        .text_size(px(12.5))
                        .child(div().flex_none().text_color(p.mute).child("Log"))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .font_family(gpui_design_system::typography::MONO)
                                .text_color(p.faint)
                                .child(file),
                        )
                        .children(own.then(|| {
                            div().flex_none().child(
                                Button::secondary("developer-open-folder", "Open folder")
                                    .leading(Icon::Folder)
                                    .on_click(move |_, _, cx| {
                                        this.update(cx, |this, cx| this.open_folder_of(&open, cx))
                                            .ok();
                                    }),
                            )
                        }))
                        .test_support()
                        .into_any_element()
                })
                .space(space::MD),
            )
            .child(
                presence(
                    "developer-findings-block",
                    self.developer_on(),
                    self.findings_block(cx),
                )
                .space(space::MD),
            )
            .child(div().pt(space::MD).child(timings))
            .child(
                presence("timings-block", self.timings_on(), self.timings_block(cx))
                    .space(space::MD),
            )
            .test_support();
        self.scoped(Section::new("developer", "Developer mode"), "developer", cx)
            .child(card)
    }

    /// What comes under the timings' switch: the summary, where the file is, and Copy summary.
    fn timings_block(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let file = self
            .developer
            .as_ref()
            .map(|d| d.timings_file.clone())
            .unwrap_or_default();
        let lines = self.timings_said.clone().unwrap_or_default();
        div()
            .id("timings-summary")
            .flex()
            .flex_col()
            .gap(space::SM)
            .text_size(px(12.5))
            .child(
                div()
                    .id("timings-summary-lines")
                    .flex()
                    .flex_col()
                    .font_family(gpui_design_system::typography::MONO)
                    .text_color(p.faint)
                    .children(lines.into_iter().map(|line| div().child(line)))
                    .test_support(),
            )
            .child(
                div()
                    .id("timings-file")
                    .reads(SharedString::from(file.clone()))
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .child(div().flex_none().text_color(p.mute).child("File"))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(gpui_design_system::typography::MONO)
                            .text_color(p.faint)
                            .child(file),
                    )
                    .child(div().flex_none().child(
                        Button::secondary("timings-copy", "Copy summary").on_click(cx.listener(
                            |this, _, _, cx| {
                                this.shell
                                    .perform(Command::TimingsSummary { copy: true }, cx);
                            },
                        )),
                    ))
                    .test_support(),
            )
            .test_support()
    }

    /// Whether the daemon said the limit of tool results.
    pub fn tool_results_known(&self) -> bool {
        self.tool_results.is_some()
    }

    /// The limit as the daemon last said it (`Some(None)` is Off), whatever was asked since.
    pub fn tool_results_said(&self) -> Option<Option<usize>> {
        self.tool_results
    }

    /// The limit the select shows, in characters (`None` is Off): what it was asked to become
    /// while the daemon has not answered.
    pub fn tool_results_limit(&self) -> Option<usize> {
        self.tool_results_pending
            .or(self.tool_results)
            .unwrap_or(Some(8_000))
    }

    /// Whether the daemon last said `fs_read` answers "unchanged" for a file the agent already
    /// read (`None` before it said), whatever was asked since.
    pub fn unchanged_said(&self) -> Option<bool> {
        self.unchanged
    }

    /// Whether the daemon last said `fs_read` gives the outline of a file when asked (`None`
    /// before it said), whatever was asked since.
    pub fn outline_said(&self) -> Option<bool> {
        self.outline
    }

    /// Whether the daemon last said the output of commands is filtered (`None` before it said),
    /// whatever was asked since.
    pub fn filters_said(&self) -> Option<bool> {
        self.filters
    }

    fn asked_tool_results(&self) -> bool {
        self.tool_results_pending.is_some()
            || self.unchanged_pending.is_some()
            || self.outline_pending.is_some()
            || self.filters_pending.is_some()
    }

    fn choose_filters(&mut self, cx: &mut Context<Self>) {
        let Some(filters) = self.filters else {
            return;
        };
        if self.asked_tool_results() {
            return;
        }
        self.filters_pending = Some(!filters);
        self.shell
            .update(cx, |shell, _| {
                shell.perform(Command::FiltersSet { filters: !filters })
            })
            .ok();
        cx.notify();
    }

    fn choose_outline(&mut self, cx: &mut Context<Self>) {
        let Some(outline) = self.outline else {
            return;
        };
        if self.asked_tool_results() {
            return;
        }
        self.outline_pending = Some(!outline);
        self.shell
            .update(cx, |shell, _| {
                shell.perform(Command::OutlineSet { outline: !outline })
            })
            .ok();
        cx.notify();
    }

    fn choose_unchanged(&mut self, cx: &mut Context<Self>) {
        let Some(unchanged) = self.unchanged else {
            return;
        };
        if self.asked_tool_results() {
            return;
        }
        self.unchanged_pending = Some(!unchanged);
        self.shell.perform(
            Command::UnchangedSet {
                unchanged: !unchanged,
            },
            cx,
        );
        cx.notify();
    }

    fn choose_tool_results(&mut self, limit: Option<usize>, cx: &mut Context<Self>) {
        if self.asked_tool_results() || self.tool_results.is_none() {
            return;
        }
        self.tool_results_pending = Some(limit);
        self.shell.perform(Command::ToolResultsSet { limit }, cx);
        cx.notify();
    }

    /// The daemon's answer to a read or a choice: a choice refused goes back, and a toast says
    /// why.
    pub fn tool_results_answered(
        &mut self,
        shown: Result<(Option<usize>, bool, bool, bool), String>,
        written: bool,
        cx: &mut Context<Self>,
    ) {
        let asked_unchanged = self.unchanged_pending.is_some();
        let asked_outline = self.outline_pending.is_some();
        let asked_filters = self.filters_pending.is_some();
        if written {
            self.tool_results_pending = None;
            self.unchanged_pending = None;
            self.outline_pending = None;
            self.filters_pending = None;
        }
        match shown {
            Ok((limit, unchanged, outline, filters)) => {
                self.tool_results = Some(limit);
                self.unchanged = Some(unchanged);
                self.outline = Some(outline);
                self.filters = Some(filters);
            }
            Err(why) if written => toast(
                Toast::failure(if asked_unchanged {
                    "The switch for unchanged files was not kept"
                } else if asked_outline {
                    "The switch for outlines was not kept"
                } else if asked_filters {
                    "The switch for filtering command output was not kept"
                } else {
                    "The limit of tool results was not kept"
                })
                .detail(why),
                cx,
            ),
            Err(_) => {}
        }
        cx.notify();
    }

    fn tool_results_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.tool_results_limit();
        let mut limits: Vec<Option<usize>> = LIMITS.iter().map(|l| Some(*l)).collect();
        if let Some(own) = shown
            && !LIMITS.contains(&own)
        {
            limits.push(Some(own));
            limits.sort();
        }
        limits.push(None);
        let options = limits.iter().map(|limit| match limit {
            Some(limit) => SelectOption::new(
                SharedString::from(limit.to_string()),
                SharedString::from(format!("{} characters", grouped(*limit))),
            ),
            None => SelectOption::new("off", "Off").line("Every result goes to the agent whole."),
        });
        let chosen = limits.iter().position(|l| *l == shown).unwrap_or(0);
        let this = cx.entity().downgrade();
        let picked = limits.clone();
        let select = Select::new("tool-results-limit", options, chosen)
            .disabled(self.tool_results.is_none() || self.asked_tool_results())
            .on_choose(move |index, _, cx| {
                let limit = picked[index];
                this.update(cx, |this, cx| this.choose_tool_results(limit, cx))
                    .ok();
            });
        let p = palette(cx);
        let unchanged = Switch::new(
            "tool-results-unchanged-switch",
            self.unchanged_pending.or(self.unchanged).unwrap_or(false),
            "Say when a file is unchanged",
        )
        .hint(UNCHANGED_HINT)
        .disabled(self.unchanged.is_none() || self.asked_tool_results())
        .on_click(cx.listener(|this, _, _, cx| this.choose_unchanged(cx)));
        let unchanged_card = div()
            .id("tool-results-unchanged")
            .p(space::LG)
            .rounded(px(12.))
            .bg(p.card)
            .border_1()
            .border_color(p.line)
            .child(unchanged)
            .test_support();
        let filters = Switch::new(
            "tool-results-filters-switch",
            self.filters_pending.or(self.filters).unwrap_or(true),
            "Filter command output",
        )
        .hint(FILTERS_HINT)
        .disabled(self.filters.is_none() || self.asked_tool_results())
        .on_click(cx.listener(|this, _, _, cx| this.choose_filters(cx)));
        let filters_card = div()
            .id("tool-results-filters")
            .p(space::LG)
            .rounded(px(12.))
            .bg(p.card)
            .border_1()
            .border_color(p.line)
            .child(filters)
            .test_support();
        let outline = Switch::new(
            "tool-results-outline-switch",
            self.outline_pending.or(self.outline).unwrap_or(true),
            "Offer the outline of a file",
        )
        .hint(OUTLINE_HINT)
        .disabled(self.outline.is_none() || self.asked_tool_results())
        .on_click(cx.listener(|this, _, _, cx| this.choose_outline(cx)));
        let outline_card = div()
            .id("tool-results-outline")
            .p(space::LG)
            .rounded(px(12.))
            .bg(p.card)
            .border_1()
            .border_color(p.line)
            .child(outline)
            .test_support();
        self.scoped(
            Section::new("tool-results", "Long tool results"),
            "tool-results",
            cx,
        )
        .sentence(TOOL_RESULTS_SENTENCE)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(space::MD)
                .child(Field::new("tool-results-field", "Cut above", select))
                .child(unchanged_card)
                .child(outline_card)
                .child(filters_card),
        )
    }

    /// Whether the daemon said the setting of inactive sessions.
    pub fn sessions_known(&self) -> bool {
        self.sessions.is_some()
    }

    /// The days as the daemon last said them (`Some(None)` is off), whatever was asked since.
    pub fn sessions_said(&self) -> Option<Option<u64>> {
        self.sessions
    }

    /// The days the page shows (`None` is off): what it was asked to become while the daemon has
    /// not answered.
    pub fn sessions_days(&self) -> Option<u64> {
        self.sessions_pending.or(self.sessions).flatten()
    }

    fn choose_sessions(&mut self, days: Option<u64>, cx: &mut Context<Self>) {
        if self.sessions_pending.is_some() || self.sessions.is_none() {
            return;
        }
        self.sessions_pending = Some(days);
        self.shell.perform(Command::SessionsSet { days }, cx);
        cx.notify();
    }

    /// The daemon's answer to a read or a choice: a choice refused goes back, and a toast says
    /// why.
    pub fn sessions_answered(
        &mut self,
        shown: Result<(Option<u64>, bool, Option<u64>), String>,
        written: Option<SessionsSetting>,
        cx: &mut Context<Self>,
    ) {
        match written {
            Some(SessionsSetting::Days) => self.sessions_pending = None,
            Some(SessionsSetting::Resume) => self.resume_pending = None,
            Some(SessionsSetting::Remind) => self.remind_pending = None,
            None => {}
        }
        match shown {
            Ok((days, resume, remind)) => {
                self.sessions = Some(days);
                self.resume = Some(resume);
                self.remind = Some(remind);
            }
            Err(why) => match written {
                Some(SessionsSetting::Days) => toast(
                    Toast::failure("Ending inactive sessions was not changed").detail(why),
                    cx,
                ),
                Some(SessionsSetting::Resume) => toast(
                    Toast::failure("Resuming at the reset was not changed").detail(why),
                    cx,
                ),
                Some(SessionsSetting::Remind) => toast(
                    Toast::failure("Reminding agents of what is unanswered was not changed")
                        .detail(why),
                    cx,
                ),
                None => {}
            },
        }
        cx.notify();
    }

    /// Whether a session is resumed at its quota's reset, as the daemon last said it.
    pub fn resume_said(&self) -> Option<bool> {
        self.resume
    }

    fn choose_resume(&mut self, cx: &mut Context<Self>) {
        let Some(resume) = self.resume else {
            return;
        };
        if self.resume_pending.is_some() {
            return;
        }
        self.resume_pending = Some(!resume);
        self.shell
            .perform(Command::ResumeSet { resume: !resume }, cx);
        cx.notify();
    }

    /// After how many minutes an agent is reminded of what is unanswered, as the daemon last said
    /// it (`Some(None)` is off), whatever was asked since.
    pub fn remind_said(&self) -> Option<Option<u64>> {
        self.remind
    }

    /// The minutes the page shows (`None` is off): what it was asked to become while the daemon
    /// has not answered.
    pub fn remind_minutes(&self) -> Option<u64> {
        self.remind_pending.or(self.remind).flatten()
    }

    fn choose_remind(&mut self, minutes: Option<u64>, cx: &mut Context<Self>) {
        if self.remind_pending.is_some() || self.remind.is_none() {
            return;
        }
        self.remind_pending = Some(minutes);
        self.shell.perform(Command::RemindSet { minutes }, cx);
        cx.notify();
    }

    /// The card of the reminder of what is unanswered: its switch, and the minutes under it while
    /// it is on.
    fn remind_card(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let shown = self.remind_minutes();
        let waiting = self.remind.is_none() || self.remind_pending.is_some();
        let switch = Switch::new(
            "sessions-remind-switch",
            shown.is_some(),
            "Remind agents of what is unanswered",
        )
        .hint(REMIND_HINT)
        .disabled(waiting)
        .on_click(cx.listener(|this, _, _, cx| {
            let minutes = match this.remind_minutes() {
                Some(_) => None,
                None => Some(FIRST_REMIND),
            };
            this.choose_remind(minutes, cx)
        }));
        let mut minutes: Vec<u64> = REMIND_MINUTES.to_vec();
        if let Some(own) = shown
            && !REMIND_MINUTES.contains(&own)
        {
            minutes.push(own);
            minutes.sort();
        }
        let options = minutes.iter().map(|minutes| {
            SelectOption::new(
                SharedString::from(minutes.to_string()),
                SharedString::from(match minutes {
                    1 => "1 minute".to_owned(),
                    minutes => format!("{minutes} minutes"),
                }),
            )
        });
        let chosen = minutes
            .iter()
            .position(|minutes| Some(*minutes) == shown)
            .unwrap_or(0);
        let this = cx.entity().downgrade();
        let picked = minutes.clone();
        let select = Select::new("sessions-remind-minutes", options, chosen)
            .disabled(waiting)
            .on_choose(move |index, _, cx| {
                let minutes = picked[index];
                this.update(cx, |this, cx| this.choose_remind(Some(minutes), cx))
                    .ok();
            });
        div()
            .id("sessions-remind")
            .p(space::LG)
            .flex()
            .flex_col()
            .rounded(px(12.))
            .bg(p.card)
            .border_1()
            .border_color(p.line)
            .child(switch)
            .child(presence(
                "sessions-remind-block",
                shown.is_some(),
                div()
                    .pt(space::MD)
                    .child(Field::new("sessions-remind-field", "After", select)),
            ))
            .test_support()
    }

    fn sessions_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let shown = self.sessions_days();
        let switch = Switch::new("sessions-switch", shown.is_some(), "End inactive sessions")
            .hint(SESSIONS_HINT)
            .disabled(self.sessions.is_none() || self.sessions_pending.is_some())
            .on_click(cx.listener(|this, _, _, cx| {
                let days = match this.sessions_days() {
                    Some(_) => None,
                    None => Some(FIRST_DAYS),
                };
                this.choose_sessions(days, cx)
            }));
        let mut days: Vec<u64> = DAYS.to_vec();
        if let Some(own) = shown
            && !DAYS.contains(&own)
        {
            days.push(own);
            days.sort();
        }
        let options = days.iter().map(|days| {
            SelectOption::new(
                SharedString::from(days.to_string()),
                SharedString::from(match days {
                    1 => "1 day".to_owned(),
                    days => format!("{days} days"),
                }),
            )
        });
        let chosen = days
            .iter()
            .position(|days| Some(*days) == shown)
            .unwrap_or(0);
        let this = cx.entity().downgrade();
        let picked = days.clone();
        let select = Select::new("sessions-days", options, chosen)
            .disabled(self.sessions.is_none() || self.sessions_pending.is_some())
            .on_choose(move |index, _, cx| {
                let days = picked[index];
                this.update(cx, |this, cx| this.choose_sessions(Some(days), cx))
                    .ok();
            });
        let card = div()
            .id("sessions")
            .p(space::LG)
            .flex()
            .flex_col()
            .rounded(px(12.))
            .bg(p.card)
            .border_1()
            .border_color(p.line)
            .child(switch)
            .child(presence(
                "sessions-days-block",
                shown.is_some(),
                div()
                    .pt(space::MD)
                    .child(Field::new("sessions-days-field", "After", select)),
            ))
            .test_support();
        let resume = Switch::new(
            "sessions-resume-switch",
            self.resume_pending.or(self.resume).unwrap_or(false),
            "Resume when a usage limit resets",
        )
        .hint(RESUME_HINT)
        .disabled(self.resume.is_none() || self.resume_pending.is_some())
        .on_click(cx.listener(|this, _, _, cx| this.choose_resume(cx)));
        let resume_card = div()
            .id("sessions-resume")
            .p(space::LG)
            .rounded(px(12.))
            .bg(p.card)
            .border_1()
            .border_color(p.line)
            .child(resume)
            .test_support();
        self.scoped(Section::new("sessions", "Sessions"), "sessions", cx)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space::MD)
                    .child(card)
                    .child(resume_card)
                    .child(self.remind_card(cx)),
            )
    }

    /// Whether the daemon answered about the window's appearance, with it or with why it cannot
    /// read it: until then it cannot be chosen.
    pub fn appearance_known(&self) -> bool {
        self.appearance.is_some() || self.appearance_unread.is_some()
    }

    /// Uses `appearance` at once, and asks the daemon to keep it for every window.
    pub fn choose_appearance(&mut self, appearance: Appearance, cx: &mut Context<Self>) {
        if !self.appearance_known() || self.appearance.as_ref() == Some(&appearance) {
            return;
        }
        let before = self.appearance.replace(appearance.clone());
        appearance::appear(appearance.clone(), cx);
        crate::look::remember(&appearance, cx);
        self.shell
            .update(cx, |shell, _| {
                shell.ask_appearance(Some((appearance, before)))
            })
            .ok();
        cx.notify();
    }

    /// The daemon's answer to a read or a choice: a choice not kept is said in a toast (the
    /// window reads the appearance again).
    pub fn appearance_answered(
        &mut self,
        shown: Result<Appearance, String>,
        written: bool,
        cx: &mut Context<Self>,
    ) {
        match shown {
            Ok(appearance) => {
                self.appearance = Some(appearance);
                self.appearance_unread = None;
            }
            Err(why) if written => toast(
                Toast::failure("The appearance was not kept").detail(why),
                cx,
            ),
            // What it keeps cannot be read: the window shows what it uses, a choice writes it.
            Err(why) => self.appearance_unread = Some(why),
        }
        cx.notify();
    }

    fn appearance_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let known = self.appearance_known();
        let shown = appearance::shown(cx);
        let kept = self.appearance.clone().unwrap_or(shown.clone());
        let refused = omarchy_refused(cx);
        let row = |label: &'static str, hint: &'static str, control: AnyElement| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(space::LG)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(space::XS)
                        .child(div().text_size(px(13.)).child(label))
                        .child(div().text_size(px(12.5)).text_color(p.mute).child(hint)),
                )
                .child(control)
        };
        let this = cx.entity().downgrade();
        let theme = Segmented::new(
            "appearance-theme",
            "Colours",
            [("omarchy", "Omarchy"), ("flottille", "Flottille")],
            match shown.source {
                Source::Desktop(_) => 0,
                Source::Theme(_) => 1,
            },
        )
        .disabled(!known)
        .when(refused.is_some(), |s| s.unavailable(0))
        .on_choose(move |index, _, cx| {
            let source = if index == 0 {
                Source::Desktop(crate::OMARCHY.into())
            } else {
                Source::Theme(crate::OWN_THEME.into())
            };
            this.update(cx, |this, cx| {
                this.choose_appearance(
                    Appearance {
                        source,
                        shade: kept.shade,
                    },
                    cx,
                )
            })
            .ok();
        });
        let this = cx.entity().downgrade();
        let shade = Segmented::new(
            "appearance-shade",
            "Shade",
            [("light", "Light"), ("dark", "Dark")],
            match shown.shade {
                Shade::Light => 0,
                Shade::Dark => 1,
            },
        )
        .disabled(!known)
        .on_choose(move |index, _, cx| {
            let shade = if index == 0 {
                Shade::Light
            } else {
                Shade::Dark
            };
            this.update(cx, |this, cx| {
                this.choose_appearance(
                    Appearance {
                        source: Source::Theme(crate::OWN_THEME.into()),
                        shade,
                    },
                    cx,
                )
            })
            .ok();
        });
        let card = div()
            .id("appearance")
            .p(space::LG)
            .flex()
            .flex_col()
            .rounded(px(12.))
            .bg(p.card)
            .border_1()
            .border_color(p.line)
            .child(row(
                "Colours",
                "Omarchy follows your desktop's theme as it changes.",
                theme.into_any_element(),
            ))
            .child(
                presence_of(
                    "appearance-omarchy-why-line",
                    refused.map(SharedString::from),
                    move |why| {
                        div()
                            .id("appearance-omarchy-why")
                            .reads(why.clone())
                            .text_size(px(12.5))
                            .text_color(p.faint)
                            .child(why)
                            .test_support()
                            .into_any_element()
                    },
                )
                .space(space::MD),
            )
            .child(
                presence_of(
                    "appearance-unread-line",
                    self.appearance_unread.as_ref().map(|why| {
                        SharedString::from(format!("The kept appearance could not be read: {why}"))
                    }),
                    move |line| {
                        div()
                            .id("appearance-unread")
                            .reads(line.clone())
                            .text_size(px(12.5))
                            .text_color(p.faint)
                            .child(line)
                            .test_support()
                            .into_any_element()
                    },
                )
                .space(space::MD),
            )
            .child(
                presence(
                    "appearance-shade-block",
                    matches!(shown.source, Source::Theme(_)),
                    row("Shade", "", shade.into_any_element()),
                )
                .space(space::MD),
            )
            .test_support();
        self.scoped(Section::new("appearance", "Appearance"), "appearance", cx)
            .child(card)
    }

    fn judge_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let on = self.judge_on();
        let switch = Switch::new("judge-switch", on, "Let a model decide in Auto")
            .hint(JUDGE_HINT)
            .disabled(self.judge_pending)
            .on_click(cx.listener(|this, _, _, cx| this.flip_judge(cx)));
        let chosen = match &self.providers.judge {
            Some((provider, model)) => self.providers.chosen_running(provider, model.as_deref()),
            None => Chosen::First,
        };
        let this = cx.entity().downgrade();
        // Marked recommended: the model Flottille picks for the judge.
        let smallest = Providers::smallest();
        let providers = self.providers.clone();
        // A judge runs on its model's own effort: the daemon keeps none for it.
        let models = self
            .providers
            .model_entries_giving(&smallest)
            .into_iter()
            .map(|entry| entry.efforts(Vec::<String>::new()));
        let model = ModelChoice::new("judge", "Model", chosen)
            .models(models)
            .picked(self.providers.judge_picked)
            .cost(JUDGE_QUOTA)
            .disabled(self.judge_pending)
            .on_choose(move |chosen, _, _, cx| {
                if let Chosen::Model(provider, model) = chosen {
                    let model = model
                        .map(|m| m.to_string())
                        .or_else(|| providers.recommended(&provider, &smallest));
                    let judge = (provider.to_string(), model);
                    this.update(cx, |this, cx| this.choose_judge(Some(judge), cx))
                        .ok();
                }
            });
        let card = div()
            .id("judge")
            .p(space::LG)
            .flex()
            .flex_col()
            .rounded(px(12.))
            .bg(p.card)
            .border_1()
            .border_color(p.line)
            .child(switch)
            .child(div().pt(space::SM).child(crate::extensions::usage_line(
                "judge-usage",
                JUDGE_USAGE,
                cx,
            )))
            .child(presence(
                "judge-model-block",
                on,
                div().pt(space::MD).child(model),
            ))
            .test_support();
        // Its models are the providers': the card crossfades in from a skeleton once they are known.
        self.scoped(Section::new("judge", "Auto judge"), "judge", cx)
            .child(awaiting(
                "judge-waiting",
                !self.providers.known,
                Skeleton::new("judge-skeleton").h(px(96.)),
                card,
            ))
    }

    /// "New sessions": the provider, model and effort a session starts on, from the same model
    /// choice as everywhere. Left alone, each is what the provider proposes, selected and marked.
    fn new_sessions_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let shown = self.new_session_shown();
        let chosen = match &shown {
            Some((provider, model, _)) => self.providers.chosen(provider, model.as_deref()),
            None => Chosen::First,
        };
        let this = cx.entity().downgrade();
        let choice = ModelChoice::new("new-sessions-on", "Start on", chosen)
            .follows()
            .models(self.providers.model_entries())
            .effort(
                shown
                    .as_ref()
                    .and_then(|(_, _, effort)| effort.clone().map(Into::into)),
            )
            .disabled(self.new_session_pending)
            .on_choose(move |chosen, effort, _, cx| {
                let chosen = match chosen {
                    Chosen::Model(provider, model) => Some((
                        provider.to_string(),
                        model.map(|m| m.to_string()),
                        effort.map(|e| e.to_string()),
                    )),
                    _ => None,
                };
                this.update(cx, |this, cx| this.choose_new_session(chosen, cx))
                    .ok();
            });
        let notice = presence_of(
            "new-sessions-fallback-line",
            self.new_session_fallback().map(SharedString::from),
            move |said| {
                div()
                    .id("new-sessions-fallback")
                    .reads(said.clone())
                    .pt(space::SM)
                    .text_size(px(12.5))
                    .text_color(p.mute)
                    .child(said)
                    .test_support()
                    .into_any_element()
            },
        );
        // The mode: one visible label, the state said once by the choice; the note under it is
        // there only while Full is chosen, and unfolds and folds away with its gap.
        let shown_mode = self.new_session_mode_shown().to_owned();
        let mode = Segmented::new(
            "new-sessions-mode",
            "Mode",
            NEW_SESSION_MODES,
            NEW_SESSION_MODES
                .iter()
                .position(|(key, _)| *key == shown_mode)
                .unwrap_or(1),
        )
        .alarm(2)
        .disabled(!self.providers.known)
        .on_choose({
            let this = cx.entity().downgrade();
            move |index, _, cx| {
                let (mode, _) = NEW_SESSION_MODES[index];
                this.update(cx, |this, cx| this.choose_new_session_mode(mode, cx))
                    .ok();
            }
        });
        let mode_row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(space::LG)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(space::XS)
                    .child(div().text_size(px(13.)).child("Mode"))
                    .child(
                        div()
                            .id("new-sessions-mode-hint")
                            .reads(NEW_SESSION_MODE_HINT)
                            .text_size(px(12.5))
                            .text_color(p.mute)
                            .child(NEW_SESSION_MODE_HINT)
                            .test_support(),
                    ),
            )
            .child(mode);
        let full_note = presence_of(
            "new-sessions-full-note-line",
            (shown_mode == "full").then(|| SharedString::from(FULL_LENDS)),
            move |said| {
                div()
                    .id("new-sessions-full-note")
                    .reads(said.clone())
                    .text_size(px(12.5))
                    .text_color(p.wait)
                    .child(said)
                    .test_support()
                    .into_any_element()
            },
        )
        .space(space::MD);
        let card = div()
            .id("new-sessions")
            .p(space::LG)
            .flex()
            .flex_col()
            .rounded(px(12.))
            .bg(p.card)
            .border_1()
            .border_color(p.line)
            .child(choice)
            .child(notice)
            .child(
                div()
                    .mt(space::MD)
                    .pt(space::MD)
                    .border_t_1()
                    .border_color(p.line)
                    .child(mode_row),
            )
            .child(full_note)
            .test_support();
        // Its models are the providers': the card crossfades in from a skeleton once they are known.
        self.scoped(
            Section::new("new-sessions", "New sessions"),
            "new-sessions",
            cx,
        )
        .sentence(NEW_SESSIONS_SENTENCE)
        .child(awaiting(
            "new-sessions-waiting",
            !self.providers.known,
            Skeleton::new("new-sessions-skeleton").h(px(96.)),
            card,
        ))
    }

    /// A provider's row: its switch carries its name, its version is a tag (its program's path in
    /// the tooltip) and one line says its state, once.
    fn provider_row(
        &self,
        provider: &Provider,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let name = provider.name.clone();
        let on = self.switch_on(&name);
        let switch = Switch::new(
            ElementId::Name(format!("provider-switch-{name}").into()),
            on,
            SharedString::from(provider.title.clone()),
        )
        .disabled(self.pending.contains_key(&name))
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.flip(&name, cx)
        }));
        // By shape as well as colour: a filled dot when its agents can run, a ring otherwise.
        let ready = provider.offered() && !provider.checking;
        let state_color = if provider.checking {
            p.mute
        } else if ready {
            p.ok
        } else if provider.enabled {
            p.wait
        } else {
            p.faint
        };
        let mark = div()
            .flex_none()
            .size(px(7.))
            .rounded_full()
            .when(ready, |d| d.bg(state_color))
            .when(!ready, |d| d.border_1().border_color(state_color));
        let state_id = format!("provider-state-{}", provider.name);
        // Its text, its colour and its mark cross-fade when it changes.
        let state = changing(format!("{state_id}-text"), provider.said(), move |said| {
            div()
                .flex()
                .items_center()
                .gap(space::SM)
                .text_size(px(12.5))
                .text_color(state_color)
                .child(mark)
                // The daemon's sentence wraps rather than run past the row.
                .child(
                    div()
                        .id(ElementId::Name(state_id.into()))
                        .reads(said.clone())
                        .flex_1()
                        .min_w_0()
                        .child(said)
                        .test_support(),
                )
                .into_any_element()
        });
        // A skeleton under the state while its start check runs, as under a sign-in's.
        let checking = awaiting(
            format!("provider-checking-{}", provider.name),
            provider.checking,
            div().pt(space::SM).child(
                Skeleton::new(format!("provider-checking-{}-skeleton", provider.name))
                    .w(px(64.))
                    .h(px(6.)),
            ),
            div(),
        );
        // How to accept what it found, by name: the lines to copy, and where they go.
        let consent = presence_of(
            format!("provider-accept-{}-block", provider.name),
            provider.offered_consent().map(SharedString::from),
            {
                let name = provider.name.clone();
                move |lines| {
                    div()
                        .flex()
                        .flex_col()
                        .gap(space::SM)
                        .child(div().text_size(px(12.5)).text_color(p.mute).child(
                            SharedString::from(format!(
                                "To accept it at your own risk, add this under [{name}] in the providers' \
 settings file:"
                            )),
                        ))
                        .children(lines.split('\n').enumerate().map(|(at, line)| {
                            crate::programs::command_row(
                                format!("provider-accept-{name}-{at}"),
                                SharedString::from(line.to_owned()),
                                p,
                            )
                        }))
                        .into_any_element()
                }
            },
        )
        .space(space::SM);
        // What it offers is looked at again, its sign-in with it: one Check again on the row.
        let again = presence(
            format!("provider-check-{}-block", provider.name),
            provider.offers_check(),
            div().flex().child(
                Button::quiet(
                    ElementId::Name(format!("provider-check-{}", provider.name).into()),
                    "Check again",
                )
                .on_click(cx.listener({
                    let name = provider.name.clone();
                    move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.check_provider(&name, cx)
                    }
                })),
            ),
        )
        .space(space::SM);
        let version = provider.version.clone().map(|version| {
            let tag = div()
                .id(ElementId::Name(
                    format!("provider-version-{}", provider.name).into(),
                ))
                .reads(SharedString::from(version.clone()))
                .flex_none()
                .mono(11.)
                .text_color(p.faint)
                .px(space::SM)
                .py(space::XS)
                .rounded(px(5.))
                .border_1()
                .border_color(p.line)
                .whitespace_nowrap()
                .child(SharedString::from(version));
            match &provider.program_path {
                Some(path) => tipped(tag, SharedString::from(path.clone()), 20., window, cx)
                    .into_any_element(),
                None => tag.into_any_element(),
            }
        });
        // Its own sign-in, as the daemon of the machine read it: its state, Sign in or Sign out,
        // and the line to type when it signs in only in a terminal and the row does not say it.
        let says_line = !provider.needs_sign_in();
        // Drawn from the section read: a view written while the page draws has every view that
        // read it drawn again (#2019).
        let controls = div().child(self.sign_in.read(cx).controls(
            &self.sign_in,
            &provider.name,
            says_line,
            !provider.offers_check() && !provider.checking,
            window,
            cx,
        ));
        // What to do about it unfolds under the line: the command that signs it in, in a block to
        // copy, or the page that says how to install it.
        let sign_in = presence_of(
            format!("provider-sign-in-{}-block", provider.name),
            provider
                .needs_sign_in()
                .then(|| SharedString::from(provider.sign_in_command())),
            {
                let id = format!("provider-sign-in-{}", provider.name);
                move |command| crate::programs::command_row(id, command, p)
            },
        )
        .space(space::SM);
        // What its account used of its limits, and when they reset, for a provider that says so.
        let limits = presence_of(
            format!("provider-limits-{}-block", provider.name),
            flottille_core::provider::limits_said(&provider.limits, crate::shell::now_ms())
                .map(SharedString::from),
            {
                let id = format!("provider-limits-{}", provider.name);
                move |limits| {
                    let id = id.clone();
                    // Its numbers move while it stays: they fade.
                    changing(format!("{id}-change"), limits, move |limits| {
                        div()
                            .id(ElementId::Name(id.into()))
                            .reads(limits.clone())
                            .text_size(px(12.5))
                            .text_color(p.mute)
                            .child(limits)
                            .test_support()
                            .into_any_element()
                    })
                    .into_any_element()
                }
            },
        )
        .space(space::SM);
        // What may stop its agents that the daemon cannot tell for sure, once, under its line:
        // not where the sign-in command is already said.
        let warning = presence_of(
            format!("provider-warning-{}-block", provider.name),
            (!provider.needs_sign_in() && !provider.warnings.is_empty())
                .then(|| SharedString::from(provider.warnings.join(" · "))),
            {
                let id = format!("provider-warning-{}", provider.name);
                move |warnings| {
                    div()
                        .id(ElementId::Name(id.clone().into()))
                        .reads(warnings.clone())
                        .text_size(px(12.5))
                        .text_color(p.faint)
                        .child(warnings)
                        .test_support()
                        .into_any_element()
                }
            },
        )
        .space(space::SM);
        let install = presence_of(
            format!("provider-install-{}-block", provider.name),
            provider
                .needs_install()
                .then(|| provider.install_page().map(SharedString::from))
                .flatten(),
            {
                let id = format!("provider-install-{}", provider.name);
                let shell = self.shell.clone();
                let title = provider.title.clone();
                move |page| {
                    let opened = page.clone();
                    hoverable(
                        div()
                            .id(ElementId::Name(id.into()))
                            .aria_label(page)
                            .text_size(px(12.5))
                            .text_color(p.run)
                            .cursor_pointer()
                            .child(SharedString::from(format!("How to install {title}")))
                            .presses(move |_, _, cx| {
                                cx.stop_propagation();
                                shell.update(cx, |shell, _| shell.open_link(&opened)).ok();
                            }),
                        move |link, t| link.bg(p.hover.opacity(t)),
                    )
                    .into_any_element()
                }
            },
        )
        .space(space::SM);
        div()
            .id(ElementId::Name(
                format!("provider-row-{}", provider.name).into(),
            ))
            .px(space::LG)
            .py(space::MD)
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space::MD)
                    .child(div().flex_1().min_w_0().child(switch))
                    .children(version),
            )
            .child(div().mt(space::SM).child(state))
            .child(checking)
            .child(consent)
            .child(again)
            .child(limits)
            .child(sign_in)
            .child(warning)
            .child(install)
            .child(controls.mt(space::SM))
            .into_any_element()
    }

    /// The Providers section: a card of rows, a skeleton in its place until the daemon says them.
    fn providers_section(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let known = self.providers.known;
        let rows: Vec<AnyElement> = self
            .providers
            .list
            .iter()
            .map(|provider| self.provider_row(provider, window, cx))
            .collect();
        let listed = !rows.is_empty();
        let list = div()
            .id("provider-list")
            .flex()
            .flex_col()
            .rounded(px(12.))
            .bg(p.card)
            .border_1()
            .border_color(p.line)
            .children(rows.into_iter().enumerate().map(|(at, row)| {
                div()
                    .when(at > 0, |d| d.border_t_1().border_color(p.line))
                    .child(row)
            }));
        let check = Button::secondary("providers-check", "Check again").on_click(cx.listener(
            |this, _, _, cx| {
                this.shell.perform(Command::ReadProviders, cx);
            },
        ));
        // What is in use, not how many rows there are: three rows with one switched on count one.
        let count = self.providers.offered().count();
        self.scoped(Section::new("providers", "Providers"), "providers", cx)
            .when(known, |section| section.count(count.to_string()))
            .sentence("The agent programs Flottille can start. Each signs in with its own login.")
            .action(check)
            .child(
                stack(space::MD)
                    .child(
                        presence_of(
                            "providers-error-line",
                            self.providers.error.clone().map(SharedString::from),
                            move |error| {
                                div()
                                    .id("providers-error")
                                    .text_size(px(12.5))
                                    .text_color(p.fail)
                                    .child(error)
                                    .test_support()
                                    .into_any_element()
                            },
                        )
                        .space(space::MD),
                    )
                    .child(spaced(
                        space::MD,
                        awaiting(
                            "providers-waiting",
                            !known,
                            Skeleton::new("providers-skeleton").h(px(96.)),
                            presence("provider-list-block", listed, list),
                        ),
                    )),
            )
            .into_any_element()
    }

    /// The rows of Features, by key and title: what the quick switcher offers a page of.
    pub fn features(
        &self,
        registry: &Entity<Registry>,
        cx: &gpui_kit::App,
    ) -> Vec<(String, String)> {
        self.feature_rows(Some(registry.clone()), cx)
            .into_iter()
            .map(|row| (row.0, row.2))
            .collect()
    }

    /// The row of a part of Flottille in Features: its key, icon, title, state tag and line.
    fn feature_rows(
        &self,
        registry: Option<Entity<Registry>>,
        cx: &gpui_kit::App,
    ) -> Vec<(String, Icon, String, String, String, u64)> {
        let mut rows = Vec::new();
        if let Some(registry) = registry {
            let registry = registry.read(cx);
            for listed in registry.rows() {
                let on = registry.switch_on(&listed.name, None);
                // Connections says how many of its servers are on.
                let count = match listed.name == connections::NAME {
                    true => self.connections.read(cx).on_count(),
                    false => None,
                };
                let tag = match (on, count) {
                    (false, _) => "Off".to_owned(),
                    (true, Some(count)) => format!("{count} on"),
                    (true, None) => "On".to_owned(),
                };
                rows.push((
                    listed.name.clone(),
                    crate::extensions::icon_named(&listed.icon),
                    listed.title.clone(),
                    tag,
                    listed.line.clone(),
                    listed.order,
                ));
            }
        }
        rows.push((
            WEB.to_owned(),
            crate::extensions::icon_named("globe"),
            "Web".to_owned(),
            // A key Brave refused is not asked first: DuckDuckGo answers.
            match self.web_key_state(cx) {
                "set" => "Brave Search",
                _ => "DuckDuckGo",
            }
            .to_owned(),
            WEB_LINE.to_owned(),
            WEB_ORDER,
        ));
        let on = self
            .compaction
            .as_ref()
            .is_some_and(|c| c.compactor.is_some() || c.by_agent);
        rows.push((
            COMPACTION.to_owned(),
            crate::extensions::icon_named("shrink"),
            "Compaction".to_owned(),
            if on { "On" } else { "Off" }.to_owned(),
            COMPACTION_LINE.to_owned(),
            COMPACTION_ORDER,
        ));
        rows.sort_by_key(|row| row.5);
        rows
    }

    /// The Features tab: a list of rows that opens the page of one in its place.
    fn features_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let registry = self.registry(cx);
        let rows = self.feature_rows(registry.clone(), cx);
        let known = self.compaction.is_some()
            && registry
                .as_ref()
                .is_none_or(|registry| registry.read(cx).is_known());
        let open = self
            .feature
            .clone()
            .filter(|key| rows.iter().any(|row| &row.0 == key));
        let this = cx.entity().downgrade();
        let mut subpage = Subpage::new("features", "Features")
            .open(open.as_deref())
            .on_open(move |key, _, cx| {
                this.update(cx, |this, cx| {
                    this.set_feature(key.map(|key| key.to_string()), cx)
                })
                .ok();
            });
        for (key, icon, title, tag, line, _) in rows {
            subpage = subpage.entry(key, icon, title, tag, line);
        }
        if let Some(key) = open {
            subpage = subpage.page(self.part_view(Part::Feature(key), cx));
        }
        awaiting(
            "features-waiting",
            !known,
            Skeleton::new("features-skeleton").h(px(120.)),
            subpage,
        )
        .into_any_element()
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
            Part::Feature(key) if key == "specs" => "specs",
            Part::Feature(key) if key == "autosubscriptions" => "autosubscriptions",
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

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _frame = crate::timings::frame("settings", cx);
        // Its content is what the daemon was asked: drawn once Developer mode, the last section
        // it reads, answered.
        if self.developer.is_some() {
            crate::timings::shown_once_drawn("settings", window, cx);
        }
        let p = palette(cx);
        // Only the tab shown is built: what a tab holds enters again as it is shown.
        let tab = self.tab.min(SECTIONS.len() - 1);
        // All machines is shown on this machine's page: it is what this machine's daemon keeps.
        let all = self.of.is_none() && of_all(cx) && self.has_hub(cx);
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
        let hub = self.has_hub(cx);
        if !self.about.read(cx).is_placed(all, hub, &self.of) {
            self.about.update(cx, |about, cx| {
                about.place(all, hub, self.of.clone(), window, cx)
            });
        }
        // The sections its views draw say their scope themselves, beside their heading.
        let scopes = (
            self.scope("workspaces", cx),
            self.scope("rules", cx),
            self.scope("guidance", cx),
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
        scoped!(self.title_rule, scopes.4);
        scoped!(self.workspaces, scopes.0);
        scoped!(self.rules, scopes.1);
        scoped!(self.judge_guidance, scopes.2);
        scoped!(self.version, scopes.3);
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
            _ if all => {
                let models = self.providers.model_entries();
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
            "agents" => {
                let mut blocks = vec![("providers", self.providers_section(window, cx))];
                // A daemon of before lists no accounts: the section is not drawn for it.
                if self.accounts.read(cx).accounts().is_some() {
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
            // The memory's global entries read their next page as their end comes into sight.
            .on_scroll(cx.listener(|page, _, _, cx| page.near_the_end(cx)))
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

impl SettingsPage {
    /// What all machines have to do with the section `part` of this page: none on All machines,
    /// nor for the version section of another machine's page (it is this window's machine's).
    fn scope(&self, part: &'static str, cx: &gpui_kit::App) -> Option<Scope> {
        let all = self.of.is_none() && of_all(cx) && self.has_hub(cx);
        if all || (part == "version" && self.of.is_some()) {
            return None;
        }
        if MACHINE_ONLY.contains(&part) {
            return Some(Scope::machine_only(
                &self.all_settings,
                part,
                self.has_hub(cx),
            ));
        }
        Scope::of_part(
            &self.all_settings,
            part_of(part),
            self.has_hub(cx),
            self.of.as_deref(),
        )
    }

    /// `section`, the section `part`, with its scope beside its heading and under it.
    fn scoped(&self, section: Section, part: &'static str, cx: &gpui_kit::App) -> Section {
        crate::all_settings::scoped(section, self.scope(part, cx).as_ref(), cx)
    }

    /// Whether this machine has a hub, the member of a list with another machine: the picker
    /// offers All machines, and a machine's own blocks say so.
    fn has_hub(&self, cx: &gpui_kit::App) -> bool {
        self.machines
            .read(cx)
            .machines()
            .is_some_and(|read| crate::machines::choices(read).len() >= 2)
    }

    /// Whose settings these are, on the title's line: this machine, then the other machines
    /// that run agents, each with its state; choosing one shows it (`Shell::choose_machine`), as
    /// opening one of its sessions does. None while this machine is in no member list or knows no
    /// other runner.
    /// The machine's picker, in the modal's header beside its title, which is its label. Made
    /// with the page read: the main area draws it and writes nothing of the page (#2016).
    pub fn machine_chooser(
        this: &Entity<Self>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let (machines, shell, machine_menu) = {
            let page = this.read(cx);
            (page.machines.clone(), page.shell.clone(), page.machine_menu)
        };
        let (choices, present) = crate::machines::kept(
            "settings-machine-kept",
            machines
                .read(cx)
                .machines()
                .map(crate::machines::choices)
                .unwrap_or_default(),
            window,
            cx,
        );
        let shown = crate::machines::shown_machine(cx);
        let chosen = choices
            .iter()
            .position(|choice| choice.name == shown)
            .unwrap_or(0);
        let page = this.downgrade();
        let toggle = page.clone();
        let (all_page, all_shell) = (page.clone(), shell.clone());
        let all = crate::machines::AllMachines {
            chosen: of_all(cx),
            on_choose: Box::new(move |window, cx| {
                all_page
                    .update(cx, |page, cx| {
                        page.machine_menu = false;
                        cx.notify();
                    })
                    .ok();
                // This machine is brought at once (`Shell::reach_then`), which chooses no All
                // machines: chosen after it.
                all_shell
                    .update(cx, |shell, cx| shell.choose_machine(None, window, cx))
                    .ok();
                cx.set_global(SettingsOfAll(true));
            }),
        };
        let picker = (!choices.is_empty()).then(|| {
            crate::machines::picker_of(
                "settings-machine",
                "settings-machine",
                &choices,
                chosen,
                Some(all),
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
                    cx.set_global(SettingsOfAll(false));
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
        // The title is its visible label; a reader hears whose settings these are. Its gap is
        // inside it, so that it narrows away with it.
        let picker = div()
            .id("settings-machine-field")
            .reads("Settings of")
            .flex_none()
            .pl(space::LG)
            .children(picker)
            .test_support();
        // It narrows and fades away on the title's line once there is no other machine to choose,
        // and widens in when one comes: built on every frame, also while there is none.
        crate::machines::narrowing(
            "settings-machine-fold",
            present,
            picker.into_any_element(),
            window,
            cx,
        )
    }

    /// One line at the top of what scrolls, under the tabs, while another machine is shown,
    /// whichever tab: the appearance and the version are this window's, and stay this machine's.
    /// It scrolls with the sections, never a fixed line that they could pass under.
    fn own_line(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = palette(cx);
        let this = self
            .machines
            .read(cx)
            .machines()
            .and_then(|read| read.this.clone())
            .unwrap_or_else(|| "this machine".to_owned());
        let said = crate::machines::shown_machine(cx).map(|_| {
            SharedString::from(format!(
                "This window (appearance, version) stays this machine's, {this}, whichever \
                 machine is chosen above."
            ))
        });
        // Its gap to the first section is inside it, so that it folds away with it.
        presence_of("settings-own-block", said, move |said| {
            div()
                .pb(space::XL)
                .child(
                    div()
                        .id("settings-own")
                        .reads(said.clone())
                        .text_size(px(12.5))
                        .text_color(p.mute)
                        .child(said)
                        .test_support(),
                )
                .into_any_element()
        })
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
mod tests {
    use super::{
        COMPACTION_HINT, COMPACTION_LINE, COMPACTION_USAGE, COMPACTOR_COST, FILTERS_HINT,
        OUTLINE_HINT, TOOL_RESULTS_SENTENCE, UNCHANGED_HINT, grouped,
    };

    #[test]
    fn the_sentence_of_the_tool_results_section_has_no_run_of_spaces() {
        assert!(!UNCHANGED_HINT.contains("  "), "{UNCHANGED_HINT}");
        assert!(!OUTLINE_HINT.contains("  "), "{OUTLINE_HINT}");
        assert!(!FILTERS_HINT.contains("  "), "{FILTERS_HINT}");
        assert!(
            !TOOL_RESULTS_SENTENCE.contains("  "),
            "{TOOL_RESULTS_SENTENCE}"
        );
    }

    #[test]
    fn the_compaction_never_says_compactor() {
        for text in [
            COMPACTION_LINE,
            COMPACTION_USAGE,
            COMPACTION_HINT,
            COMPACTOR_COST,
        ] {
            assert!(!text.contains("compactor"), "{text}");
        }
    }

    #[test]
    fn a_count_sets_its_thousands_apart() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1_000), "1,000");
        assert_eq!(grouped(9_400), "9,400");
        assert_eq!(grouped(1_234_567), "1,234,567");
    }
}
