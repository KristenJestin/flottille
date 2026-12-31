//! The providers agents run on (`docs/agents.md`, "Providers"). Each is an entry: how its ACP agent
//! starts in bare mode, how it is checked ready, how it names Flottille's tools. The tree, the
//! deliveries, the gate and the store know a provider by its name only.
//!
//! Which providers are enabled is the user's `providers.toml`; the models each offers are learned
//! from its agents' sessions and kept by the daemon, per version of the provider.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use flottille_core::agent::{Agent, Choices, GateMode, TreeAccounts};
use flottille_core::paths::Paths;
use flottille_core::project::Project;
use flottille_core::provider::{self, DEFAULT_ACCOUNT, Judge, NewSession, Settings, says_default};
use flottille_core::store::now_ms;
use serde_json::{Value, json};

use crate::bare_check::{self, Found, StartCheck};
use crate::daemon::Daemon;
use crate::projects::{self, Failure};
use crate::{claude, codex, opencode};

/// The name of Flottille's MCP server, the only one an agent has.
pub const MCP_SERVER: &str = "flottille";

/// One provider.
pub struct Provider {
    /// Its name in the protocol, the configuration and the store.
    pub name: &'static str,
    pub title: &'static str,
    /// The command line the user installed and signed in to.
    pub program: &'static str,
    /// The version of `program` this entry was checked against; none for a program that is checked
    /// by what it does, whatever its version (`start_check`).
    pub checked: Option<&'static str>,
    /// What another version may have changed, for the warning that names both.
    pub may_change: &'static str,
    /// The check that says whether its bare mode holds, whatever its version (`docs/agents.md`, "The
    /// start check"); none for Claude, whose other versions are a warning.
    pub start_check: Option<&'static StartCheck>,
    /// What to do when `program` is missing.
    pub install: &'static str,
    /// Where its program keeps its sign-in, by which it has the accounts the user adds
    /// (`accounts.rs`).
    pub accounts: crate::accounts::Keeps,
    /// Its login file, checked for presence only: never opened.
    pub login_file: fn() -> Option<PathBuf>,
    /// The variables taken for a sign-in when one is set: never read, never shown.
    pub api_keys: &'static [&'static str],
    /// What to do to sign in.
    pub sign_in: &'static str,
    /// Whether a variable of the daemon's environment stays out of the agent's.
    pub withheld: fn(&str) -> bool,
    /// Flottille's tool `fs_read` is `<prefix>fs_read` for the agent.
    pub tool_prefix: &'static str,
    /// The tool a permission request of the agent names, when the agent states one; a title is
    /// text the model can shape, never taken for a name.
    pub stated_tool: fn(&Value) -> Option<&str>,
    /// The program and the arguments that start its ACP agent.
    pub command: fn(&Paths) -> Result<Program, String>,
    /// The variables Flottille sets on the agent's process for its bare mode.
    pub env: fn(&Paths, &Agent) -> Result<Env, String>,
    /// The HTTP server its agent runs beside ACP, given a port of its own (`--port`), when what
    /// its model's provider refuses is said there alone (`opencode_events.rs`); it takes the
    /// variables of [`Provider::env`].
    pub server: fn(&Paths, &Env) -> Option<crate::opencode_events::Server>,
    /// What watches the tools its agent's turns run, where its agent's reports are the only sign of
    /// one of its own (`opencode_events::Watch`).
    pub watch: fn(&Paths, &Agent) -> Option<crate::opencode_events::Watch>,
    /// The folder its process and its sessions are opened in, given the agent's.
    pub session_folder: fn(&Paths, &Path) -> PathBuf,
    /// `_meta` of `session/new`, `session/load` and `session/resume`.
    pub session_meta: fn(&str, &[String]) -> Value,
    /// Whether a running session of its agent can take tools its role gained (`docs/tools.md`,
    /// "When the tools change"): told the list changed, it lists them again and may call them.
    /// When it cannot, the tools its process was started with are the only ones it can call.
    pub takes_new_tools: bool,
    /// Whether its agent reads an image in the result of a tool, as MCP `image` content
    /// (`docs/extensions.md`, "Connections", "A result"). When it cannot, the result's image is
    /// left out with a line.
    pub takes_tool_images: bool,
    /// Whether its agent lists its tools again when told they changed during a session
    /// (`docs/tools.md`, "When the tools change"). When it does not, a new build's tools are said
    /// to it in a delivery.
    pub lists_tools_again: bool,
    /// Whether its sessions say every model's efforts, not only the current one's: a listing
    /// then learns them all, and is made again while a model's are unknown (`docs/agents.md`,
    /// "The models").
    pub says_every_effort: bool,
    /// How long its prompt cache lives after a request, in seconds (`docs/agents.md`, "The prompt
    /// cache's lifetime"); none when it cannot be established, and then Flottille does not compact
    /// around its expiry.
    pub cache_lifetime: fn() -> Option<u64>,
    /// Why its agents cannot run on this machine whatever the user does in Flottille, as a
    /// clause after the provider's name, and what it is about; `None` when nothing stops them.
    pub unready: fn() -> Option<(WhyNot, String)>,
    /// The process of that pid is gone: what Flottille kept for it goes.
    pub forget_process: fn(&Paths, u32),
    /// A session of the agent, on that account (none: the first one), is over (replaced, or the
    /// agent ended).
    pub forget_session: fn(&Paths, Option<&str>, &str),
    /// The agent ended: what Flottille kept for it goes.
    pub forget_agent: fn(&Paths, &str),
}

/// Every provider, in the order of `flottille_core::provider::NAMES`.
/// A program and its arguments.
pub type Program = (PathBuf, Vec<OsString>);

/// Variables set for a process.
pub type Env = Vec<(OsString, OsString)>;

pub static PROVIDERS: [&Provider; 3] = [&claude::PROVIDER, &opencode::PROVIDER, &codex::PROVIDER];

/// The provider of that name.
pub fn get(name: &str) -> Option<&'static Provider> {
    PROVIDERS.iter().copied().find(|p| p.name == name)
}

/// The provider an agent runs on: it was checked when the agent was made.
pub fn of(agent: &Agent) -> Result<&'static Provider, String> {
    get(&agent.provider).ok_or_else(|| format!("there is no provider {}", agent.provider))
}

/// The names of the tools every agent has, in their fixed order (`docs/design.md` §4.3). Their
/// names are frozen in each agent, because the prompt cache depends on them.
const FILE_AND_COMMAND_TOOLS: [&str; 8] = [
    "fs_read",
    "fs_list",
    "search",
    "fs_write",
    "fs_edit",
    "tasks",
    "run",
    "run_status",
];
const AGENT_TOOLS: [&str; 4] = ["agent_launch", "agent_send", "agent_status", "agent_stop"];
const ACTION_TOOLS: [&str; 5] = ["skills", "commands", "setup", "project", "routine"];

impl Provider {
    /// The exact tool names an agent gets, as the provider names them: what it can do decides
    /// (`docs/design.md` §4.3, `docs/reference/mcp.md` §4 rule 9). A root asks the user, a child
    /// its parent; an agent at the depth limit cannot have children, so it has no `agent_*` tool
    /// and nobody's request to answer. The same tools in `main` as in a workspace: `main` names
    /// the workspace they act on. A tool that can only refuse is not listed (`docs/reference/mcp.md`
    /// §4 rule 9): `forge` needs a repository with a declared forge, `tickets` a declared
    /// tracker; `workspace` acts in any project (a child reads the workspaces and removes its
    /// own); `vault` an entry of the vault the project sees. What each may do is the gate's
    /// business, not the list's.
    pub fn tools(
        &self,
        root: bool,
        at_depth_limit: bool,
        forge: bool,
        tracker: bool,
        vault: bool,
    ) -> Vec<String> {
        let mut names: Vec<&str> = FILE_AND_COMMAND_TOOLS.to_vec();
        if forge {
            names.push("forge");
        }
        names.push("skill_read");
        if tracker {
            names.push("tickets");
        }
        names.push("workspace");
        names.push("web");
        names.push("services");
        if vault {
            names.push("vault");
        }
        names.push("connections");
        if !at_depth_limit {
            names.extend(AGENT_TOOLS);
        }
        // What the user does in the window, the agent they talk to does too, asking first
        // (`docs/tools.md`, "The project"); a child does its brief and nothing of the project's.
        if root {
            names.extend(ACTION_TOOLS);
        }
        names.push("wake");
        names.push(crate::follows::TOOL);
        names.push("report");
        names.push("ask");
        // Only a root starts a session or is one: the sessions it writes to are those.
        if root {
            names.push("session_send");
            names.push("session_read");
            names.push("session_title");
        }
        if !at_depth_limit {
            names.push("approval_answer");
        }
        names
            .into_iter()
            .map(|tool| format!("{}{tool}", self.tool_prefix))
            .collect()
    }

    /// Flottille's name of a tool the provider names `tool`.
    pub fn tool_of<'a>(&self, tool: &'a str) -> Option<&'a str> {
        tool.strip_prefix(self.tool_prefix)
    }
}

/// How an agent's process starts.
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    /// Set on the process, after the daemon's environment less what is withheld.
    pub env: Vec<(OsString, OsString)>,
    /// Where the process runs and its sessions are opened.
    pub folder: PathBuf,
    /// The server it runs beside ACP, to listen to.
    pub server: Option<crate::opencode_events::Server>,
    /// What watches the tools its turns run.
    pub watch: Option<crate::opencode_events::Watch>,
}

/// The provider's agent for that agent: its program, or, for tests and development, the one
/// `FLOTTILLE_AGENT_COMMAND_<NAME>` or `FLOTTILLE_AGENT_COMMAND` names in its place (run with no
/// argument but the port of its server), and its bare environment either way. A sentence the user can act on when
/// something is missing.
pub fn launch(provider: &Provider, paths: &Paths, agent: &Agent) -> Result<Launch, String> {
    let (program, mut args) = match overridden(provider) {
        Some(program) => (program, Vec::new()),
        None => (provider.command)(paths)?,
    };
    let env = (provider.env)(paths, agent)?;
    let server = (provider.server)(paths, &env);
    if let Some(server) = &server {
        args.push(format!("--port={}", server.port()).into());
    }
    Ok(Launch {
        program,
        args,
        env,
        folder: (provider.session_folder)(paths, &agent.folder),
        server,
        watch: (provider.watch)(paths, agent),
    })
}

/// Whether an agent's process may start on `account` of the provider now, the active one when none is
/// named: a sentence saying why not.
pub fn startable(
    paths: &Paths,
    provider: &'static Provider,
    account: Option<&str>,
) -> Result<(), String> {
    let settings = Settings::load(paths)?;
    let account = account.unwrap_or_else(|| settings.active_account(provider.name));
    match Check::on(provider, paths, &settings, Version::Ask, account).why_not() {
        Some(why) => Err(format!("provider {} {why}", provider.name)),
        None => Ok(()),
    }
}

/// The test override of the provider's agent, when one is set.
pub fn overridden(provider: &Provider) -> Option<PathBuf> {
    let own = format!("FLOTTILLE_AGENT_COMMAND_{}", provider.name.to_uppercase());
    std::env::var_os(own)
        .or_else(|| std::env::var_os("FLOTTILLE_AGENT_COMMAND"))
        .filter(|program| !program.is_empty())
        .map(PathBuf::from)
}

/// Nothing on the machine stops the provider's agents.
pub fn ready_here() -> Option<(WhyNot, String)> {
    None
}

/// Forge tokens and the folders of their command lines' configuration, the user's SSH agent, and
/// any variable named like a secret: no agent's business, whatever its provider (`docs/agents.md`,
/// "The agent's environment"). Each provider lets its own sign-in through.
pub fn secret_or_forge(name: &str) -> bool {
    const FORGES: [&str; 8] = [
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "GH_ENTERPRISE_TOKEN",
        "GITHUB_ENTERPRISE_TOKEN",
        "GITLAB_TOKEN",
        "GL_TOKEN",
        "GH_CONFIG_DIR",
        "GLAB_CONFIG_DIR",
    ];
    FORGES.contains(&name)
        || name == crate::ssh_agent::VARIABLE
        || ["BITBUCKET_", "BKT_"]
            .iter()
            .any(|prefix| name.starts_with(prefix))
        || ["_TOKEN", "_SECRET", "_PASSWORD", "_API_KEY"]
            .iter()
            .any(|suffix| name.ends_with(suffix))
}

/// A program of that name in `PATH`, as a shell would find it, without one.
pub fn find_program(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|candidate| {
            std::fs::metadata(candidate)
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

/// How much a check looks at the program's version, and at whether its bare mode was found to hold.
#[derive(Clone, Copy, PartialEq)]
pub enum Version {
    /// Not at all.
    Skip,
    /// What an earlier check asked, when the program has not changed since: never waits.
    Known,
    /// `<program> --version`, given 5 s, unless an earlier check asked it of the same program, but
    /// only what is known of its bare mode: a list never waits for that check.
    Listed,
    /// All of it: Codex's start check too, some seconds when it is not known yet.
    Ask,
}

/// What it is that keeps a provider's agents from running (`why_kind` of `provider.list`): the window
/// says each in its own words, never by reading the sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhyNot {
    Disabled,
    /// Its program is not on `PATH`.
    Absent,
    /// It cannot run bare on this system.
    System,
    /// The machine has settings of its own for it, which nothing turns off.
    MachineSettings,
    /// It offers a tool or asks for an address that Flottille does not know.
    Newer,
    /// It did something else its start check refuses.
    Misdeed,
    /// Its start check could not be made to its end.
    Unchecked,
}

impl WhyNot {
    pub fn as_str(self) -> &'static str {
        match self {
            WhyNot::Disabled => "disabled",
            WhyNot::Absent => "absent",
            WhyNot::System => "system",
            WhyNot::MachineSettings => "machine_settings",
            WhyNot::Newer => "newer",
            WhyNot::Misdeed => "misdeed",
            WhyNot::Unchecked => "unchecked",
        }
    }
}

/// What a warning of a provider is about (`warning_kinds` of `provider.list`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WarningKind {
    /// A version of its program other than the one this Flottille was checked against.
    Version,
    /// A sign-in the provider lacks, or refused its models for.
    SignIn,
    /// Switches of its bare mode its program ignores.
    Switches,
    /// What its program does past its bare mode and the user accepted, or a consent that no
    /// longer counts.
    BareMode,
}

impl WarningKind {
    pub fn as_str(self) -> &'static str {
        match self {
            WarningKind::Version => "version",
            WarningKind::SignIn => "sign_in",
            WarningKind::Switches => "switches",
            WarningKind::BareMode => "bare_mode",
        }
    }
}

/// What is known of a provider on this machine: whether it is enabled, its program, its login.
pub struct Check {
    pub provider: &'static Provider,
    pub enabled: bool,
    /// The test override that stands for its agent.
    pub overridden: Option<PathBuf>,
    pub program: Option<PathBuf>,
    /// `None` when not asked for, or not known.
    pub version: Option<String>,
    /// What its start check found: `None` when it has none, or when it is not looked at, or not
    /// known yet.
    pub found: Option<Found>,
    /// The user allowed any version of it (`allow_unqualified_version`), which no longer counts.
    pub old_consent: bool,
    pub login: Option<PathBuf>,
    pub login_present: bool,
    /// The sign-in variable found set, by name.
    pub api_key: Option<&'static str>,
    /// Every sign-in variable found set, by name, in the provider's order.
    pub api_keys: Vec<&'static str>,
    /// The account it was looked at on, which has a catalogue of its own for Codex.
    pub account: String,
}

impl Check {
    /// Checks the provider on its active account, looking at its program as `look` says.
    pub fn of(
        provider: &'static Provider,
        paths: &Paths,
        settings: &Settings,
        look: Version,
    ) -> Check {
        let active = settings.active_account(provider.name);
        Check::on(provider, paths, settings, look, active)
    }

    /// The same, for an agent that runs on `account`.
    pub fn on(
        provider: &'static Provider,
        paths: &Paths,
        settings: &Settings,
        look: Version,
        account: &str,
    ) -> Check {
        let overridden = overridden(provider);
        let program = find_program(provider.program);
        // A test override stands for the program: it is never asked its version.
        // One with a start check is asked anew with it, below: it may be a version manager's to choose.
        let by_check = provider.start_check.is_some() && settings.enabled(provider.name);
        let asked = look != Version::Skip && overridden.is_none() && !by_check;
        let read = match (&program, asked) {
            (Some(program), true) => {
                version_of(program, matches!(look, Version::Listed | Version::Ask))
            }
            _ => None,
        };
        let version = read.flatten();
        let login = (provider.login_file)();
        // Only its presence: the file is never opened, the key never read.
        let login_present = login
            .as_deref()
            .is_some_and(|p| std::fs::symlink_metadata(p).is_ok());
        let api_keys: Vec<&'static str> = provider
            .api_keys
            .iter()
            .copied()
            .filter(|key| std::env::var_os(key).is_some_and(|value| !value.is_empty()))
            .collect();
        let api_key = api_keys.first().copied();
        let mut check = Check {
            provider,
            enabled: settings.enabled(provider.name),
            overridden,
            program,
            version,
            found: None,
            old_consent: settings.old_consent(provider.name),
            login,
            login_present,
            api_key,
            api_keys,
            account: account.to_owned(),
        };
        if look != Version::Skip
            && let Some((start_check, program)) = check.to_find()
        {
            check.found = match look {
                Version::Ask => Some((start_check.ask)(paths, account, program, false)),
                Version::Listed => (start_check.listed)(paths, account, program),
                _ => (start_check.known)(paths, account, program),
            };
            check.version = check
                .found
                .as_ref()
                .and_then(|found| first_version(found.version.as_deref()?));
        }
        check
    }

    /// The provider's start check and the program it looks at, while nothing else stops it.
    pub fn to_find(&self) -> Option<(&'static StartCheck, &Path)> {
        let start_check = self.provider.start_check?;
        let program = self.program.as_deref()?;
        (self.enabled && self.overridden.is_none() && (self.provider.unready)().is_none())
            .then_some((start_check, program))
    }

    /// Why its bare mode does not hold, as its start check found, and what that is about.
    fn not_bare(&self) -> Option<(WhyNot, &str)> {
        let found = self.found.as_ref()?;
        let named = !found.refused_tools.is_empty() || !found.refused_addresses.is_empty();
        let kind = match found.complete {
            false => WhyNot::Unchecked,
            true if named => WhyNot::Newer,
            true => WhyNot::Misdeed,
        };
        Some((kind, found.why.as_deref()?))
    }

    /// The lines of `providers.toml` that accept what its start check refused.
    fn consent(&self) -> Vec<String> {
        let found = self.found.as_ref();
        found.map_or_else(Vec::new, Found::consent)
    }

    /// Why its agents cannot run now, as a clause after the provider's name; `None` when they can.
    pub fn why_not(&self) -> Option<String> {
        self.not_ready().map(|(_, why)| why)
    }

    /// The same, with what it is about.
    fn not_ready(&self) -> Option<(WhyNot, String)> {
        let provider = self.provider;
        if !self.enabled {
            let why = format!(
                "is not enabled (`enabled = true` under [{}] in providers.toml enables it)",
                provider.name
            );
            return Some((WhyNot::Disabled, why));
        }
        if self.overridden.is_some() {
            return None;
        }
        if self.program.is_none() {
            let why = format!(
                "is not ready: `{}` is not on PATH ({})",
                provider.program, provider.install
            );
            return Some((WhyNot::Absent, why));
        }
        if let Some(why) = (provider.unready)() {
            return Some(why);
        }
        if let Some((kind, why)) = self.not_bare() {
            let consent = self.consent();
            let why = match consent.is_empty() {
                false => format!(
                    "is not ready: {why} (`{}` under [{}] in providers.toml accepts it, at the \
                     user's own risk)",
                    consent.join("` and `"),
                    provider.name
                ),
                true => format!("is not ready: {why}"),
            };
            return Some((kind, why));
        }
        // A missing login is never a refusal: the provider may be signed in where the daemon
        // cannot look (the macOS Keychain, a cloud's own credentials), or need no sign-in.
        None
    }

    pub fn ready(&self) -> bool {
        self.why_not().is_none()
    }

    /// What may stop its agents that the daemon cannot tell for sure: a version other than the
    /// one this Flottille was checked against, no sign-in it can see.
    pub fn warnings(&self) -> Vec<String> {
        self.warnings_of_kind()
            .into_iter()
            .map(|(_, warning)| warning)
            .collect()
    }

    /// Each of its warnings with what it is about, as the daemon tells it: the window shows the
    /// ones that are the user's to act on where they are, never by reading the text.
    pub fn warnings_of_kind(&self) -> Vec<(WarningKind, String)> {
        let provider = self.provider;
        let mut warnings = Vec::new();
        if let Some(version) = self.version.as_deref()
            && let Some(checked) = provider.checked
            && version != checked
        {
            warnings.push((
                WarningKind::Version,
                format!(
                    "{} is {version}, and this Flottille was checked against {}: {}",
                    provider.program, checked, provider.may_change
                ),
            ));
        }
        for (accepted, what, key) in self.found.iter().flat_map(|found| {
            [
                (&found.accepted_tools, ["offers", "control"], "accept_tools"),
                (
                    &found.accepted_addresses,
                    ["asks for", "expect"],
                    "accept_addresses",
                ),
            ]
        }) {
            if !accepted.is_empty() {
                let [does, not] = what;
                warnings.push((
                    WarningKind::BareMode,
                    format!(
                        "{} {does} `{}`, which Flottille does not {not} and you accepted \
 (`{key}`)",
                        provider.title,
                        accepted.join("`, `")
                    ),
                ));
            }
        }
        if self.enabled && self.old_consent {
            warnings.push((
                WarningKind::BareMode,
                format!(
                    "`allow_unqualified_version` no longer counts for {}: `accept_tools` and \
                     `accept_addresses` name what you accept",
                    provider.title
                ),
            ));
        }
        if self.enabled
            && self.overridden.is_none()
            && self.program.is_some()
            && !self.login_present
            && self.api_key.is_none()
        {
            warnings.push((
                WarningKind::SignIn,
                format!(
                    "{} is not signed in where Flottille can see it, and its agents fail if it is \
                     not signed in at all: {}",
                    provider.title, provider.sign_in
                ),
            ));
        }
        warnings
    }

    /// What its program said at its last start of the switches of the bare mode it ignores.
    fn ignored_switches(&self, paths: &Paths) -> Option<String> {
        let program = self.program.as_deref()?;
        (self.enabled && self.provider.name == codex::PROVIDER.name)
            .then(|| codex::ignored_warning(paths, program))?
    }

    /// The provider as `flottille doctor` and `provider.list` report it.
    pub fn to_json(&self) -> Value {
        let provider = self.provider;
        let (why_kind, why) = self.not_ready().unzip();
        json!({
            "name": provider.name,
            "title": provider.title,
            "enabled": self.enabled,
            "ready": why.is_none(),
            "why": why,
            "why_kind": why_kind.map(WhyNot::as_str),
            "program": {
                "name": provider.program,
                "present": self.program.is_some(),
                "path": self.program,
                "version": self.version,
                "checked": provider.checked,
            },
            "login": {
                "present": self.login_present,
                "path": self.login,
                "api_key": self.api_key,
            },
            "override": self.overridden,
            "check": self.found.as_ref().map(|found| {
                json!({"passed": found.why.is_none(), "refused_tools": found.refused_tools,
                    "accepted_tools": found.accepted_tools,
                    "refused_addresses": found.refused_addresses,
                    "accepted_addresses": found.accepted_addresses,
                    "consent": self.consent(), "unknown_features": found.features})
            }),
        })
    }
}

/// Every provider checked, with the user's settings.
pub fn checks(paths: &Paths, settings: &Settings, version: Version) -> Vec<Check> {
    PROVIDERS
        .iter()
        .map(|provider| Check::of(provider, paths, settings, version))
        .collect()
}

/// What `flottille doctor` reports: every provider, enabled or not, ready or not and why. It is
/// ready when at least one provider is enabled and every enabled one is ready.
pub fn doctor(paths: &Paths) -> Value {
    let (settings, mut warnings) = match Settings::load(paths) {
        Ok(settings) => (settings, Vec::new()),
        Err(error) => (Settings::default(), vec![error]),
    };
    // The user looks at what is wrong: a check that failed is made again.
    for check in checks(paths, &settings, Version::Known) {
        if let Some((start_check, program)) = check.to_find()
            && check.not_bare().is_some()
        {
            (start_check.ask)(paths, &check.account, program, true);
        }
    }
    let checks = checks(paths, &settings, Version::Ask);
    warnings.extend(checks.iter().flat_map(Check::warnings));
    warnings.extend(checks.iter().filter_map(|c| c.ignored_switches(paths)));
    let ready = checks.iter().any(|c| c.enabled) && checks.iter().all(|c| !c.enabled || c.ready());
    json!({
        "providers": checks.iter().map(Check::to_json).collect::<Vec<_>>(),
        "warnings": warnings,
        "ready": ready,
    })
}

/// `--version` answers, by program path and its modification time.
static VERSIONS: crate::locks::Lock<Option<Versions>> =
    crate::locks::Lock::named("providers::VERSIONS", None);

type Versions = HashMap<(PathBuf, SystemTime), Option<String>>;

/// `<program> --version`, given 5 s: the first version number it prints, `None` inside when it
/// printed none. Kept while the program is the same file: a new version of it is asked again.
/// Without `ask`, only what was kept; `None` when nothing was.
fn version_of(program: &Path, ask: bool) -> Option<Option<String>> {
    let modified = std::fs::metadata(program).and_then(|m| m.modified()).ok();
    let Some(modified) = modified else {
        return ask.then_some(None);
    };
    let key = (program.to_owned(), modified);
    if let Some(known) = VERSIONS.lock().unwrap().get_or_insert_default().get(&key) {
        return Some(known.clone());
    }
    if !ask {
        return None;
    }
    let version = ask_version(program);
    VERSIONS
        .lock()
        .unwrap()
        .get_or_insert_default()
        .insert(key, version.clone());
    Some(version)
}

fn ask_version(program: &Path) -> Option<String> {
    let mut child = crate::children::spawn_std(
        Command::new(program)
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null()),
    )
    .ok()?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while child.try_wait().ok()?.is_none() {
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut output = String::new();
    child.stdout.take()?.read_to_string(&mut output).ok()?;
    first_version(&output)
}

/// The first `N.N.N` of the text, with its pre-release part (`-beta.1`) when it has one.
pub fn first_version(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    (0..bytes.len()).find_map(|start| {
        if start > 0 && bytes[start - 1].is_ascii_digit() {
            return None;
        }
        let mut end = start;
        for part in 0..3 {
            let digits = bytes[end..]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count();
            if digits == 0 {
                return None;
            }
            end += digits;
            if part < 2 {
                if bytes.get(end) != Some(&b'.') {
                    return None;
                }
                end += 1;
            }
        }
        if bytes.get(end) == Some(&b'-') {
            let more = bytes[end + 1..]
                .iter()
                .take_while(|b| b.is_ascii_alphanumeric() || **b == b'.' || **b == b'-')
                .count();
            if more > 0 {
                end += 1 + more;
            }
        }
        Some(text[start..end].to_owned())
    })
}

// The models.

/// What a provider's models are kept under: its program file, by path and modification time,
/// which a new version replaces (a test override for a test's), and the names of its API keys
/// set, which decide some of the models it offers; never their values; and the account they were read
/// on, but for the first one, each having its own. Never `--version`: the
/// daemon runs on one thread, and a program slow to answer would hold every client.
pub(crate) fn models_version(check: &Check) -> Option<String> {
    let program = if check.overridden.is_some() {
        "override".to_owned()
    } else {
        let program = check.program.as_ref()?;
        let modified = std::fs::metadata(program).and_then(|m| m.modified()).ok()?;
        let since = modified.duration_since(SystemTime::UNIX_EPOCH).ok()?;
        format!("{} {}", program.display(), since.as_nanos())
    };
    let account = match check.account.as_str() {
        "" | DEFAULT_ACCOUNT => String::new(),
        account => format!("; account {account}"),
    };
    Some(format!(
        "{program}; keys {}{account}",
        check.api_keys.join(",")
    ))
}

/// The models a provider's agents last offered, each `{"id", "name", "efforts"}` (`efforts`
/// `null` until the model was seen chosen), `"default": true` on the one a new session takes,
/// `"default_effort"` on one whose own effort was seen and `"stands_for"` on an alias, and
/// whether they were read from the version of the provider there is now.
pub(crate) fn last_models(daemon: &Daemon, check: &Check) -> Option<(Vec<Value>, bool)> {
    let (version, models) = daemon
        .provider_models
        .lock()
        .unwrap()
        .get(check.provider.name)
        .cloned()?;
    let current = version == models_version(check);
    Some((models.as_array().cloned().unwrap_or_default(), current))
}

/// What the agents' tools say when a session has not said which model or effort a provider's agent
/// runs on yet.
const MODEL_UNKNOWN: &str = "model not known yet";
const EFFORT_UNKNOWN: &str = "effort not known yet";

/// What an agent of `provider` runs on, by name, as every tool that tells an agent about another
/// says it: `Claude · Sonnet 5.5 · medium`. A model or an effort left out, or the provider's own
/// `default`, is the one the provider's agents take then (the model its list marks, the effort
/// its sessions said or the middle of the levels), never the word `default`; before a session said
/// the models, it says that it does not know yet.
pub fn runs_on(
    daemon: &Daemon,
    provider: &str,
    model: Option<&str>,
    effort: Option<&str>,
) -> String {
    named(daemon, provider, model, effort).to_string()
}

/// What an agent runs on, by name, in its parts: the provider's title, the model, and the effort
/// (`None` for a model its provider offers no effort for).
pub struct RunsOn {
    pub title: String,
    pub model: String,
    pub effort: Option<String>,
}

impl std::fmt::Display for RunsOn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.effort {
            Some(effort) => write!(f, "{} · {} · {effort}", self.title, self.model),
            None => write!(f, "{} · {}", self.title, self.model),
        }
    }
}

/// `runs_on`, in its parts.
pub fn named(daemon: &Daemon, provider: &str, model: Option<&str>, effort: Option<&str>) -> RunsOn {
    named_among(provider, &models_of(daemon, provider), model, effort)
}

/// The models `provider` listed last (`last_models`), as [`named_among`] takes them: a list of
/// agents reads them once for each provider.
pub(crate) fn models_of(daemon: &Daemon, provider: &str) -> Vec<Value> {
    let Some(known) = get(provider) else {
        return Vec::new();
    };
    Settings::load(&daemon.paths)
        .ok()
        .and_then(|settings| {
            last_models(
                daemon,
                &Check::of(known, &daemon.paths, &settings, Version::Skip),
            )
        })
        .map(|(models, _)| models)
        .unwrap_or_default()
}

/// The model a provider takes when none is named, among those it listed.
pub(crate) fn default_among(models: &[Value]) -> Option<&Value> {
    models
        .iter()
        .find(|m| m["default"] == true && m["stands_for"].is_null())
        .or_else(|| {
            let stands_for = models
                .iter()
                .find(|m| m["id"] == provider::OWN_CHOICE)
                .and_then(|m| m["stands_for"].as_str());
            let ids = models.iter().filter_map(|m| m["id"].as_str());
            let id = provider::default_model(ids, stands_for)?;
            models.iter().find(|m| m["id"] == id)
        })
}

/// What `provider` says its model `model` is for, when it says something.
pub(crate) fn description(daemon: &Daemon, provider: &str, model: &str) -> Option<String> {
    let models = models_of(daemon, provider);
    let id = provider::listed_model(models.iter().filter_map(|m| m["id"].as_str()), model)?;
    let model = models.iter().find(|m| m["id"] == id)?;
    model["description"].as_str().map(str::to_owned)
}

/// The model `provider` takes when none is named, by its id; `None` before a session said it.
pub fn default_model(daemon: &Daemon, provider: &str) -> Option<String> {
    default_among(&models_of(daemon, provider))
        .and_then(|model| model["id"].as_str())
        .filter(|id| *id != provider::OWN_CHOICE)
        .map(str::to_owned)
}

/// [`named`], of the models its provider listed last, read already.
pub(crate) fn named_among(
    provider: &str,
    models: &[Value],
    model: Option<&str>,
    effort: Option<&str>,
) -> RunsOn {
    let Some(known) = get(provider) else {
        return RunsOn {
            title: provider.to_owned(),
            model: model.unwrap_or(MODEL_UNKNOWN).to_owned(),
            effort: Some(effort.unwrap_or(EFFORT_UNKNOWN).to_owned()),
        };
    };
    let ids = || models.iter().filter_map(|m| m["id"].as_str());
    let entry = match model.filter(|m| *m != provider::OWN_CHOICE) {
        Some(asked) => provider::listed_model(ids(), asked)
            .and_then(|listed| models.iter().find(|m| m["id"] == listed)),
        None => default_among(models),
    };
    let model = match (model.filter(|m| *m != provider::OWN_CHOICE), entry) {
        (_, Some(entry)) => match entry["name"].as_str() {
            Some(name) if !says_default(name) => name.to_owned(),
            _ => entry["id"]
                .as_str()
                .filter(|id| *id != provider::OWN_CHOICE)
                .map_or_else(|| format!("{}'s model", known.title), str::to_owned),
        },
        (Some(asked), None) => asked.to_owned(),
        (None, None) => MODEL_UNKNOWN.to_owned(),
    };
    let offered = entry.and_then(|m| m["efforts"].as_array());
    let levels: Vec<&str> = offered
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|level| *level != provider::OWN_CHOICE)
        .collect();
    // An effort the model does not offer is not the one it runs with: a change of model that left
    // it behind falls back to the model's own.
    let effort = effort
        .filter(|e| *e != provider::OWN_CHOICE)
        .filter(|e| levels.is_empty() || levels.contains(e))
        .map(str::to_owned)
        .or_else(|| {
            entry
                .and_then(|m| m["default_effort"].as_str())
                .filter(|own| levels.contains(own))
                .map(str::to_owned)
        })
        .or_else(|| provider::middle_effort(&levels).map(|level| (*level).to_owned()));
    let effort = match (effort, offered) {
        (Some(effort), _) => Some(effort),
        // A model whose provider offers no effort has none to say.
        (None, Some(none)) if none.is_empty() => None,
        (None, _) => Some(EFFORT_UNKNOWN.to_owned()),
    };
    RunsOn {
        title: known.title.to_owned(),
        model,
        effort,
    }
}

/// What an agent runs on now, by name (`runs_on`): what it took at its last start, else what was
/// asked for it.
pub fn agent_runs_on(daemon: &Daemon, agent: &Agent) -> String {
    agent_named(daemon, agent).to_string()
}

/// `agent_runs_on`, in its parts.
pub fn agent_named(daemon: &Daemon, agent: &Agent) -> RunsOn {
    agent_named_among(agent, &models_of(daemon, &agent.provider))
}

/// [`agent_named`], of the models its provider listed last, read already.
pub(crate) fn agent_named_among(agent: &Agent, models: &[Value]) -> RunsOn {
    named_among(
        &agent.provider,
        models,
        agent
            .taken
            .model
            .as_ref()
            .or(agent.chosen.model.as_ref())
            .map(String::as_str),
        agent
            .taken
            .effort
            .as_ref()
            .or(agent.chosen.effort.as_ref())
            .map(String::as_str),
    )
}

/// What an agent whose session has not opened yet was asked to run on, by name: what was not
/// asked is the session's to take, so it is said not known yet rather than guessed.
pub fn agent_asked_runs_on(daemon: &Daemon, agent: &Agent) -> String {
    let mut asked = named(
        daemon,
        &agent.provider,
        agent.chosen.model.as_deref(),
        agent.chosen.effort.as_deref(),
    );
    if agent.chosen.model.is_none() {
        asked.model = MODEL_UNKNOWN.to_owned();
    }
    if agent.chosen.effort.is_none() && asked.effort.is_some() {
        asked.effort = Some(EFFORT_UNKNOWN.to_owned());
    }
    asked.to_string()
}

/// What an agent runs on from its next turn, by name: a change waiting is applied.
pub fn agent_next_runs_on(daemon: &Daemon, agent: &Agent) -> String {
    let now = |waiting: &Option<String>, taken: &Option<String>, chosen: &Option<String>| {
        waiting
            .clone()
            .or_else(|| taken.clone())
            .or_else(|| chosen.clone())
    };
    runs_on(
        daemon,
        &agent.provider,
        now(
            &agent.pending.model,
            &agent.taken.model,
            &agent.chosen.model,
        )
        .as_deref(),
        now(
            &agent.pending.effort,
            &agent.taken.effort,
            &agent.chosen.effort,
        )
        .as_deref(),
    )
}

/// Whether a provider's agents take images in a prompt, as the last of its agents that started
/// said; `None` before one did.
pub fn takes_images(daemon: &Daemon, provider: &str) -> Option<bool> {
    let agents = daemon.read(|store| store.agents()).ok()?;
    agents
        .iter()
        .rev()
        .filter(|agent| agent.provider == provider)
        .find_map(|agent| agent.images)
}

/// The providers enabled and ready now: the ones a session can start on.
pub fn ready(daemon: &Daemon) -> Vec<&'static Provider> {
    let Ok(settings) = Settings::load(&daemon.paths) else {
        return Vec::new();
    };
    checks(&daemon.paths, &settings, Version::Known)
        .iter()
        .filter(|check| check.ready())
        .map(|check| check.provider)
        .collect()
}

/// The models a provider's agents offered, when they were read from the version of the provider
/// there is now: only these refuse a model or an effort.
/// The model of the provider's list that `asked` names (`listed_model`), once one of its sessions
/// said what it offers: none before, and none when it offers no such model.
pub fn offered_model(daemon: &Daemon, provider: &'static Provider, asked: &str) -> Option<String> {
    let settings = Settings::load(&daemon.paths).ok()?;
    let check = Check::of(provider, &daemon.paths, &settings, Version::Skip);
    let models = known_models(daemon, &check)?;
    let offered: Vec<&str> = models.iter().filter_map(|m| m["id"].as_str()).collect();
    provider::listed_model(offered.iter().copied(), asked).map(str::to_owned)
}

pub(crate) fn known_models(daemon: &Daemon, check: &Check) -> Option<Vec<Value>> {
    last_models(daemon, check).and_then(|(models, current)| current.then_some(models))
}

/// What a session of the provider's agent offers in its config options, kept: its models, the
/// efforts of the model it has now and of every model whose row says its own (`[]` for one
/// without), and, `fresh` (a new session none was set on), that this
/// model is the default; `own_effort` (none was set), that its effort is the model's own. A
/// `default` value that names the model it stands for is an alias: that model is the one the
/// session has. What another version offered goes.
pub fn learn(
    daemon: &Daemon,
    provider: &'static Provider,
    options: &Value,
    fresh: bool,
    own_effort: bool,
) {
    let find = |category: &str| {
        options
            .as_array()
            .into_iter()
            .flatten()
            .find(|o| o["category"] == category)
    };
    let Some(model) = find("model") else { return };
    let current = model["currentValue"].as_str().unwrap_or_default();
    let listed = named_values(model);
    let alias = alias_of(model);
    // The model the session has, the alias resolved: what it stands for (itself when no other id
    // runs it), else the first model listed, the one Flottille applies (`acp::own_choice`).
    let has = if current == provider::OWN_CHOICE {
        provider::default_model(listed.iter().map(|(id, _, _)| id.as_str()), alias)
            .unwrap_or(current)
    } else {
        current
    }
    .to_owned();
    let said = said_efforts(model);
    let effort = find("thought_level");
    let efforts = effort.map(values).unwrap_or_default();
    let own =
        effort
            .filter(|_| own_effort)
            .and_then(|effort| match effort["currentValue"].as_str()? {
                "default" => recommended(effort),
                value => Some(value),
            });
    let settings = Settings::load(&daemon.paths).unwrap_or_default();
    let check = Check::of(provider, &daemon.paths, &settings, Version::Skip);
    let before = known_models(daemon, &check).unwrap_or_default();
    // What the row of the provider's own choice is shown by when its name says "default": the
    // model Flottille knows the session runs, by its name, else the provider's.
    let runs = listed
        .iter()
        .find(|(id, name, _)| *id == has && id != provider::OWN_CHOICE && !says_default(name))
        .map_or_else(
            || format!("{}'s model", provider.title),
            |(_, n, _)| n.clone(),
        );
    let models: Vec<Value> = listed
        .into_iter()
        .map(|(id, name, description)| {
            let name = if id != provider::OWN_CHOICE {
                name
            } else if let Some(model) = description.as_deref().and_then(described_model) {
                model
            } else if says_default(&name) {
                runs.clone()
            } else {
                name
            };
            let known = before.iter().find(|m| m["id"] == id.as_str());
            let now = id == current || id == has;
            let recorded = known.map_or(Value::Null, |m| m["efforts"].clone());
            // The model an alias stands for has its own efforts once a session ran on it; the
            // alias's list only fills in until then.
            let own_list = id != current && recorded.as_array().is_some_and(|l| !l.is_empty());
            let efforts = if let Some(said) = said.get(&id) {
                json!(said)
            } else if now && !own_list {
                json!(efforts)
            } else {
                recorded
            };
            // A `default` that stands for itself runs a model no other id does: it is that model.
            let stands_for = alias.filter(|a| id == "default" && *a != provider::OWN_CHOICE);
            let default = if fresh {
                id == has && (id != provider::OWN_CHOICE || alias == Some(provider::OWN_CHOICE))
            } else {
                known.is_some_and(|m| m["default"] == true)
            };
            let default_effort = match own {
                Some(own) if now => Some(Value::from(own)),
                _ => known.and_then(|m| m.get("default_effort")).cloned(),
            };
            let mut model = json!({"id": id, "name": name, "efforts": efforts});
            // What the provider says it is for. That of its own choice names the model it runs.
            if let Some(said) = description.filter(|_| id != provider::OWN_CHOICE) {
                let line = said.split_whitespace().collect::<Vec<_>>().join(" ");
                let most = flottille_core::bot::MODEL_FOR_MAX;
                model["description"] = line.chars().take(most).collect::<String>().into();
            }
            if default {
                model["default"] = true.into();
            }
            if let Some(effort) = default_effort {
                model["default_effort"] = effort;
            }
            if let Some(stands_for) = stands_for {
                model["stands_for"] = stands_for.into();
            }
            model
        })
        .collect();
    let version = models_version(&check);
    let models = Value::Array(models);
    let changed = last_models(daemon, &check)
        .is_none_or(|(kept, current)| !current || Value::Array(kept) != models);
    // Kept in memory under the store's lock: two sessions learning at once leave the same list in
    // both.
    let _ = daemon.read(|store| {
        store.set_provider_models(provider.name, version.as_deref(), &models)?;
        daemon
            .provider_models
            .lock()
            .unwrap()
            .insert(provider.name.to_owned(), (version, models.clone()));
        Ok(())
    });
    // The window reads the models again: a session that fails right after its start says
    // nothing else, and its picker would offer a list the agent no longer has.
    if changed {
        let _ = daemon.emit("provider.models_read", json!({"name": provider.name}));
    }
}

/// The windows of the usage limits of each account, by its provider and its name, and when they were
/// said.
pub type AccountLimits = HashMap<(&'static str, String), (Value, u64)>;

/// The windows of the usage limits of the provider's `account` (none for `[]`), as a session on it
/// said them, kept and announced when they changed.
pub fn limited(
    daemon: &Daemon,
    provider: &'static Provider,
    account: Option<&str>,
    limits: &Value,
) {
    let account = crate::accounts::counted(account);
    let at = now_ms();
    let before = daemon
        .provider_limits
        .lock()
        .unwrap()
        .insert((provider.name, account.clone()), (limits.clone(), at));
    keep_limits(daemon, provider.name, &account, Some((limits, at)));
    crate::quota::limits_read(daemon, provider.name, &account, limits);
    if before.map_or_else(|| json!([]), |(limits, _)| limits) != *limits {
        let _ = daemon.emit("provider.limits_read", json!({"name": provider.name}));
    }
}

/// Writes in the store what is `said` of the limits of an account, for the daemon's next start.
fn keep_limits(daemon: &Daemon, provider: &str, account: &str, said: Option<(&Value, u64)>) {
    let kept = daemon.write(|store| {
        store.set_account_limits(provider, account, said)?;
        Ok(((), None::<flottille_core::protocol::Event>))
    });
    if let Err(error) = kept {
        eprintln!("flottille daemon: the limits of {provider}'s {account} were not kept: {error}");
    }
}

/// The limits of every account the store keeps, read at the daemon's start. A window whose reset
/// nobody said has reset once its length has passed (a week when it has none): it would be told for
/// ever otherwise.
pub fn limits_kept(store: &flottille_core::store::Store) -> AccountLimits {
    const WEEK: u64 = 7 * 24 * 60;
    let now = now_ms();
    let kept = store.account_limits().unwrap_or_else(|error| {
        eprintln!("flottille daemon: reading the accounts' limits: {error}");
        Vec::new()
    });
    kept.into_iter()
        .filter_map(|(provider, account, mut limits, at)| {
            if let Some(windows) = limits.as_array_mut() {
                windows.retain(|window| {
                    let length = window["minutes"].as_u64().unwrap_or(WEEK);
                    window["resets_at"].is_u64()
                        || at.saturating_add(length.saturating_mul(60_000)) > now
                });
            }
            Some(((get(&provider)?.name, account), (limits, at)))
        })
        .collect()
}

/// The user signed the program `name` in or out, on its `account` (the first one with none), or
/// removed it: the limits known are those of the sign-in it had.
pub fn forget_limits(daemon: &Daemon, name: &str, account: Option<&str>) {
    let account = crate::accounts::counted(account);
    let (mut held, mut known) = (false, false);
    let gone = |(of, on): &(&str, String)| *of == name && *on == account;
    daemon
        .provider_limits
        .lock()
        .unwrap()
        .retain(|key, (limits, _)| {
            held |= gone(key);
            known |= gone(key) && *limits != json!([]);
            !gone(key)
        });
    if held {
        keep_limits(daemon, name, &account, None);
    }
    if known {
        let _ = daemon.emit("provider.limits_read", json!({"name": name}));
    }
}

/// The windows last said of the provider's active account, while it is enabled, less those that
/// reset since: what was used of them says nothing of the new ones. `None` when there is none.
fn limits(daemon: &Daemon, check: &Check, settings: &Settings) -> Option<Vec<Value>> {
    let name = check.provider.name;
    limits_on(daemon, check, settings.active_account(name))
}

/// The same of its `account`.
fn limits_on(daemon: &Daemon, check: &Check, account: &str) -> Option<Vec<Value>> {
    let name = check.provider.name;
    let account = crate::accounts::counted(Some(account));
    let kept = daemon.provider_limits.lock().unwrap();
    let now = now_ms();
    let windows: Vec<Value> = kept
        .get(&(name, account))
        .filter(|_| check.enabled)?
        .0
        .as_array()?
        .iter()
        .filter(|window| window["resets_at"].as_u64().is_none_or(|at| at > now))
        .cloned()
        .collect();
    (!windows.is_empty()).then_some(windows)
}

/// When a session last said the limits of the provider's `account`, while it is enabled; `None` until
/// one did.
fn limits_at(daemon: &Daemon, check: &Check, account: &str) -> Option<u64> {
    let kept = daemon.provider_limits.lock().unwrap();
    kept.get(&(check.provider.name, account.to_owned()))
        .filter(|_| check.enabled)
        .map(|(_, at)| *at)
}

/// How much of the most used window of `provider`'s `account` is used, in percent, as a session on
/// it last said, but those that reset since; `None` when none did.
pub fn most_used(daemon: &Daemon, provider: &'static str, account: &str) -> Option<u64> {
    let kept = daemon.provider_limits.lock().unwrap();
    let now = now_ms();
    kept.get(&(provider, account.to_owned()))?
        .0
        .as_array()?
        .iter()
        .filter(|window| window["resets_at"].as_u64().is_none_or(|at| at > now))
        .filter_map(|window| window["used_percent"].as_u64())
        .max()
}

/// The value an option's `default` stands for, when the agent names it.
fn recommended(option: &Value) -> Option<&str> {
    option["_meta"]["jetbrains"]["air"]["recommendedValue"].as_str()
}

/// The model of an option's own choice (`default`), by the name its description gives: Claude's
/// adapter words the row "Default (recommended)" and says the model it runs there. `None` when
/// the description says none, or says "default" itself.
fn described_model(description: &str) -> Option<String> {
    let description = description.trim();
    let named = description
        .split_once("(currently ")
        .and_then(|(_, rest)| rest.strip_suffix(')'))
        .map_or(description, str::trim);
    (!named.is_empty() && !says_default(named)).then(|| named.to_owned())
}

/// The value a model option's `default` stands for: the one the agent names when it is listed;
/// else `default` itself when its description names the model it runs, as Claude's adapter does
/// when no other row runs that model (Flottille says it takes `recommendedValue`, so its absence
/// is that case). `None` when nothing says which model it is.
pub(crate) fn alias_of(option: &Value) -> Option<&str> {
    let listed = named_values(option);
    recommended(option)
        .filter(|r| listed.iter().any(|(id, _, _)| id == r))
        .or_else(|| {
            listed
                .iter()
                .find(|(id, _, _)| id == provider::OWN_CHOICE)
                .and_then(|(_, _, description)| described_model(description.as_deref()?))
                .map(|_| provider::OWN_CHOICE)
        })
}

/// The efforts each value of a model option says for itself in its `_meta`, as Flottille's
/// Claude bridge does; a value that says none is not there.
fn said_efforts(option: &Value) -> HashMap<String, Vec<String>> {
    fn collect(values: &Value, out: &mut HashMap<String, Vec<String>>) {
        for value in values.as_array().into_iter().flatten() {
            match value["value"].as_str() {
                Some(id) => {
                    if let Some(efforts) = value["_meta"]["flottille"]["efforts"].as_array() {
                        let efforts = efforts.iter().filter_map(Value::as_str);
                        out.insert(id.to_owned(), efforts.map(str::to_owned).collect());
                    }
                }
                None => collect(&value["options"], out),
            }
        }
    }
    let mut out = HashMap::new();
    collect(&option["options"], &mut out);
    out
}

/// The values a select option offers, in order, groups flattened.
pub fn values(option: &Value) -> Vec<String> {
    named_values(option)
        .into_iter()
        .map(|(id, _, _)| id)
        .collect()
}

/// The values a select option offers, the name each is shown by (its value when it has none) and
/// its description when it has a non-empty one.
fn named_values(option: &Value) -> Vec<(String, String, Option<String>)> {
    fn collect(values: &Value, out: &mut Vec<(String, String, Option<String>)>) {
        for value in values.as_array().into_iter().flatten() {
            if let Some(id) = value["value"].as_str() {
                let name = value["name"].as_str().unwrap_or(id);
                let description = value["description"]
                    .as_str()
                    .filter(|d| !d.trim().is_empty());
                out.push((
                    id.to_owned(),
                    name.to_owned(),
                    description.map(str::to_owned),
                ));
            } else {
                collect(&value["options"], out);
            }
        }
    }
    let mut out = Vec::new();
    collect(&option["options"], &mut out);
    out
}

// Choosing.

/// What an agent is asked to run on.
#[derive(Clone)]
pub struct Asked {
    pub provider: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// The project's provider: its own, else the first one enabled.
fn project_provider(project: &Project, settings: &Settings) -> Option<&'static Provider> {
    match &project.provider {
        Some(name) => get(name),
        None => PROVIDERS
            .iter()
            .copied()
            .find(|provider| settings.enabled(provider.name)),
    }
}

/// A model and an effort checked against the models a provider is known to offer: the model is
/// replaced by the id the provider lists, and a refusal names what is offered. An effort asked
/// with no model is the `current` model's, else the default model's.
fn check_known(
    provider: &Provider,
    models: &[Value],
    model: &mut Option<String>,
    effort: Option<&str>,
    current: Option<&str>,
) -> Result<(), Failure> {
    let offered: Vec<&str> = models.iter().filter_map(|m| m["id"].as_str()).collect();
    // The id the provider lists, whichever way the user spelled it (`listed_model`).
    if let Some(listed) = model
        .as_deref()
        .and_then(|asked| provider::listed_model(offered.iter().copied(), asked))
    {
        *model = Some(listed.to_owned());
    }
    let named = |model: &str| {
        models
            .iter()
            .find(|m| m["id"] == model)
            .map(|known| (known, format!("model {model}")))
    };
    // The model the agent runs on may have left the list: its session runs on what replaced it
    // (the newest of its family, else the default), never a reason to refuse an effort.
    let current = current
        .and_then(|current| provider::resolved_model(offered.iter().copied(), current))
        .and_then(named);
    let target = match model.as_deref() {
        Some(model) => match named(model) {
            Some(known) => Some(known),
            None => {
                return Err(Failure::refused(format!(
                    "provider {} offers no model {model}: it offers {}",
                    provider.name,
                    offered.join(", ")
                )));
            }
        },
        None => current.or_else(|| {
            models
                .iter()
                .find(|m| m["default"] == true)
                .and_then(|known| Some((known, format!("default model {}", known["id"].as_str()?))))
        }),
    };
    if let (Some(effort), Some((known, named))) = (effort, target)
        && let Some(efforts) = known["efforts"].as_array()
        && !efforts.iter().any(|e| e == effort)
    {
        let efforts: Vec<&str> = efforts.iter().filter_map(Value::as_str).collect();
        return Err(Failure::refused(if efforts.is_empty() {
            format!(
                "provider {}'s {named} has no effort to choose",
                provider.name
            )
        } else {
            format!(
                "provider {}'s {named} offers no effort {effort}: it offers {}",
                provider.name,
                efforts.join(", ")
            )
        }));
    }
    Ok(())
}

/// A change of a running agent's model and effort, as checked.
pub struct Checked {
    /// The model as the provider lists it.
    pub model: Option<String>,
    /// Why the effort waiting goes: the new model does not offer it.
    pub dropped: Option<String>,
}

/// A change of a running agent's model and effort, checked against what its provider is known to
/// offer, as at its start: the model as the provider lists it. An effort waiting that the new
/// model does not offer goes, said. Nothing is refused while the models are not known; the
/// agent's session then refuses what it does not offer, and goes on.
pub fn check_change(
    daemon: &Daemon,
    agent: &Agent,
    model: Option<String>,
    effort: Option<String>,
) -> Result<Checked, Failure> {
    let provider = of(agent).map_err(Failure::refused)?;
    let settings =
        Settings::load(&daemon.paths).map_err(|error| Failure::new("invalid-config", error))?;
    let check = Check::of(provider, &daemon.paths, &settings, Version::Skip);
    let mut model = model;
    let mut dropped = None;
    if let Some(models) = known_models(daemon, &check) {
        // The model the agent runs on, or will once the change a model asked before is set.
        let current = agent
            .pending
            .model
            .as_deref()
            .or(agent.taken.model.as_deref())
            .or(agent.chosen.model.as_deref());
        check_known(provider, &models, &mut model, effort.as_deref(), current)?;
        if effort.is_none()
            && let (Some(new), Some(waiting)) = (&model, &agent.pending.effort)
            && let Some(efforts) = models
                .iter()
                .find(|m| m["id"] == new.as_str())
                .and_then(|m| m["efforts"].as_array())
            && !efforts.iter().any(|e| e == waiting.as_str())
        {
            dropped = Some(format!(
                "The effort {waiting} no longer waits: the model {new} does not offer it"
            ));
        }
    }
    Ok(Checked { model, dropped })
}

/// The mode a session the user starts is in when the user names none: what they chose for new
/// sessions, Auto otherwise.
pub fn new_session_mode(daemon: &Daemon) -> Result<GateMode, Failure> {
    Settings::load(&daemon.paths)
        .map(|settings| settings.new_session_mode)
        .map_err(|error| Failure::new("invalid-config", error))
}

/// The provider and the choices of a new agent, checked against the providers enabled and ready
/// and the models they offer: a refusal names what is available.
pub fn choose(
    daemon: &Daemon,
    project: &Project,
    asked: Asked,
) -> Result<(&'static Provider, Choices), Failure> {
    let accounts = crate::accounts::active_tree(&daemon.paths)?;
    choose_on(daemon, project, asked, &accounts)
}

/// The same, for an agent whose tree runs on `accounts`.
pub fn choose_on(
    daemon: &Daemon,
    project: &Project,
    asked: Asked,
    accounts: &TreeAccounts,
) -> Result<(&'static Provider, Choices), Failure> {
    let settings =
        Settings::load(&daemon.paths).map_err(|error| Failure::new("invalid-config", error))?;
    let known = |provider: &&'static Provider| {
        let account = accounts.on(provider.name).unwrap_or(DEFAULT_ACCOUNT);
        Check::on(provider, &daemon.paths, &settings, Version::Known, account)
    };
    let checks: Vec<Check> = PROVIDERS.iter().map(known).collect();
    // What the user chose for a new session (`[new_session]`) stands below the project's file and
    // above what the provider proposes: its provider only when the project names none, and only
    // while that provider is ready.
    let chosen = settings.new_session.as_ref();
    let provider = match &asked.provider {
        Some(name) => get(name).ok_or_else(|| {
            Failure::refused(format!(
                "there is no provider {name}: the providers are {}",
                provider::NAMES.join(", ")
            ))
        })?,
        None => chosen
            .filter(|_| project.provider.is_none() && project.model.is_none())
            .filter(|chosen| {
                checks
                    .iter()
                    .any(|c| c.provider.name == chosen.provider && c.ready())
            })
            .and_then(|chosen| get(&chosen.provider))
            .or_else(|| project_provider(project, &settings))
            .ok_or_else(|| {
                Failure::refused(
                    "no provider is enabled: enable one in providers.toml (see `flottille doctor`)",
                )
            })?,
    };
    let check = checks
        .iter()
        .find(|c| c.provider.name == provider.name)
        .expect("every provider is checked");
    if let Some(why) = check.why_not() {
        let ready: Vec<&str> = checks
            .iter()
            .filter(|c| c.ready())
            .map(|c| c.provider.name)
            .collect();
        let others = if ready.is_empty() {
            "no provider is ready: see `flottille doctor`".to_owned()
        } else {
            format!("the ready providers are {}", ready.join(", "))
        };
        return Err(Failure::refused(format!(
            "provider {} {why}; {others}",
            provider.name
        )));
    }
    let project_model = project
        .model
        .clone()
        .filter(|_| project_provider(project, &settings).is_some_and(|p| p.name == provider.name));
    let own = chosen.filter(|chosen| chosen.provider == provider.name);
    // The model the setting gives is the one left when neither the agent nor the project names
    // one; the effort it gives belongs to that model, so it goes with another.
    let from_setting = asked.model.is_none() && project_model.is_none();
    let from_project = asked.model.is_none() && project_model.is_some();
    let model = asked
        .model
        .or(project_model)
        .or_else(|| own.and_then(|chosen| chosen.model.clone()));
    let setting_model = own.and_then(|chosen| chosen.model.clone());
    let setting_effort = own
        .and_then(|chosen| chosen.effort.clone())
        .filter(|_| asked.effort.is_none() && model == setting_model);
    let (mut model, mut effort) = (model, asked.effort.or(setting_effort.clone()));
    // What the provider offers is known once one of its sessions said it; until then a model or
    // an effort it does not offer is replaced when its session opens, and said. Without a model,
    // an effort is the default model's, once a new session said which it is.
    let check = Check::of(provider, &daemon.paths, &settings, Version::Skip);
    if let Some(models) = known_models(daemon, &check) {
        let offered = || models.iter().filter_map(|m| m["id"].as_str());
        // What the setting gave and the provider no longer offers runs on the newest of its
        // family, else is let go, not refused: the session starts on what the provider proposes.
        if from_setting && setting_model.is_some() {
            if let Some(listed) = model
                .as_deref()
                .and_then(|asked| provider::resolved_model(offered(), asked))
            {
                model = Some(listed.to_owned());
            } else {
                model = None;
                effort = effort.filter(|_| setting_effort.is_none());
            }
        }
        // The project's model the list dropped runs on the newest of its family; one of no
        // family offered is refused below, naming what is offered.
        if from_project
            && let Some(listed) = model
                .as_deref()
                .and_then(|asked| provider::resolved_model(offered(), asked))
        {
            model = Some(listed.to_owned());
        }
        if let Some(given) = setting_effort.as_ref()
            && effort.as_ref() == Some(given)
            && let Some(offered) = models
                .iter()
                .find(|m| match &model {
                    Some(model) => m["id"] == model.as_str(),
                    None => m["default"] == true,
                })
                .and_then(|m| m["efforts"].as_array())
            && !offered.iter().any(|e| e == given.as_str())
        {
            effort = None;
        }
        check_known(provider, &models, &mut model, effort.as_deref(), None)?;
    }
    Ok((
        provider,
        Choices {
            model,
            effort,
            mode: None,
        },
    ))
}

// The method.

/// Answers a `provider.*` request.
pub async fn call(daemon: Arc<Daemon>, method: &str, params: Value) -> Result<Value, Failure> {
    match method {
        "provider.list" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct List {
                #[serde(default)]
                project: Option<String>,
            }
            let List { project } = match params {
                Value::Null => List { project: None },
                params => serde_json::from_value(params)?,
            };
            let project = project
                .map(|name| projects::load_project(&daemon, &name))
                .transpose()?;
            // `--version` may take seconds: off the daemon's workers.
            crate::timings::spawn_blocking(move || list(&daemon, project.as_ref()))
                .await
                .map_err(|e| Failure::new("unavailable", e.to_string()))?
        }
        "provider.enable" | "provider.disable" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Named {
                name: String,
            }
            let Named { name } = serde_json::from_value(params)?;
            let enabled = method == "provider.enable";
            let provider = get(&name).ok_or_else(|| {
                Failure::new(
                    "not-found",
                    format!(
                        "there is no provider {name}: the providers are {}",
                        provider::NAMES.join(", ")
                    ),
                )
            })?;
            let announced = if set_enabled(&daemon.paths, provider.name, enabled)? {
                daemon
                    .emit(
                        "provider.changed",
                        json!({"name": provider.name, "enabled": enabled}),
                    )
                    .map(drop)
                    .map_err(|error| error.to_string())
            } else {
                Ok(())
            };
            if enabled {
                crate::models::enabled(&daemon, provider);
            }
            Ok(switched(provider.name, enabled, announced))
        }
        "provider.check" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Named {
                name: String,
            }
            let Named { name } = serde_json::from_value(params)?;
            let provider = get(&name).ok_or_else(|| {
                Failure::new(
                    "not-found",
                    format!(
                        "there is no provider {name}: the providers are {}",
                        provider::NAMES.join(", ")
                    ),
                )
            })?;
            let settings = Settings::load(&daemon.paths)
                .map_err(|error| Failure::new("invalid-config", error))?;
            let check = Check::of(provider, &daemon.paths, &settings, Version::Skip);
            let (_, program) = check.to_find().ok_or_else(|| {
                Failure::refused(match check.why_not() {
                    Some(why) => format!("provider {name} {why}"),
                    None => format!(
                        "provider {name} has no start check: only OpenCode and Codex have one"
                    ),
                })
            })?;
            // One that runs already is as recent.
            let (account, program) = (check.account.clone(), program.to_owned());
            bare_check::in_background(&daemon, provider, account, program, true);
            Ok(json!({"name": provider.name, "checking": true}))
        }
        "provider.set_judge" => {
            // The user's choice only: no tool of an agent reaches this method.
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Chosen {
                #[serde(default)]
                provider: Option<String>,
                #[serde(default)]
                model: Option<String>,
                /// A judge picked as for a user who never chose: the window's switch turned on.
                #[serde(default)]
                pick: bool,
            }
            let Chosen {
                provider,
                model,
                pick,
            } = serde_json::from_value(params)?;
            let judge = match provider {
                None if pick => {
                    let settings = Settings::load(&daemon.paths)
                        .map_err(|error| Failure::new("invalid-config", error))?;
                    let (provider, model) = ready_pick(&daemon.paths, &settings).ok_or_else(|| {
                        Failure::new(
                            "unavailable",
                            "no provider is enabled, installed and signed in to pick a judge from",
                        )
                    })?;
                    Some(Judge {
                        provider: provider.to_owned(),
                        model: model.map(str::to_owned),
                        picked: false,
                    })
                }
                None => None,
                Some(name) => {
                    let provider = get(&name).ok_or_else(|| {
                        Failure::new(
                            "not-found",
                            format!(
                                "there is no provider {name}: the providers are {}",
                                provider::NAMES.join(", ")
                            ),
                        )
                    })?;
                    let model = model
                        .filter(|m| !m.trim().is_empty())
                        .map(|asked| listed_or_asked(&daemon, provider, asked));
                    Some(Judge {
                        provider: provider.name.to_owned(),
                        model,
                        picked: false,
                    })
                }
            };
            if set_judge(&daemon.paths, judge.as_ref())? {
                judge_changed(&daemon, judge.as_ref())
                    .map_err(|error| Failure::new("unavailable", error.to_string()))?;
            }
            Ok(json!({"judge": judge}))
        }
        "provider.set_new_session" => {
            // The user's choice only: no tool of an agent reaches this method.
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Chosen {
                #[serde(default)]
                provider: Option<String>,
                #[serde(default)]
                model: Option<String>,
                #[serde(default)]
                effort: Option<String>,
            }
            let Chosen {
                provider,
                model,
                effort,
            } = serde_json::from_value(params)?;
            let chosen = match provider {
                None => None,
                Some(name) => {
                    let provider = get(&name).ok_or_else(|| {
                        Failure::new(
                            "not-found",
                            format!(
                                "there is no provider {name}: the providers are {}",
                                provider::NAMES.join(", ")
                            ),
                        )
                    })?;
                    let model = model
                        .filter(|m| !m.trim().is_empty())
                        .map(|asked| listed_or_asked(&daemon, provider, asked));
                    Some(NewSession {
                        provider: provider.name.to_owned(),
                        model,
                        effort: effort.filter(|e| !e.trim().is_empty()),
                    })
                }
            };
            if set_new_session(&daemon.paths, chosen.as_ref())? {
                daemon
                    .emit(
                        "provider.new_session_changed",
                        json!({"new_session": chosen}),
                    )
                    .map_err(|error| Failure::new("unavailable", error.to_string()))?;
            }
            Ok(json!({"new_session": chosen}))
        }
        "provider.set_new_session_mode" => {
            // The user's choice only: no tool of an agent reaches this method.
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Chosen {
                mode: String,
            }
            let Chosen { mode } = serde_json::from_value(params)?;
            let mode = GateMode::parse(&mode).ok_or_else(|| {
                Failure::new(
                    "invalid-params",
                    format!("there is no mode {mode}: the modes are ask, auto and full"),
                )
            })?;
            if set_new_session_mode(&daemon.paths, mode)? {
                daemon
                    .emit(
                        "provider.new_session_mode_changed",
                        json!({"mode": mode.as_str()}),
                    )
                    .map_err(|error| Failure::new("unavailable", error.to_string()))?;
            }
            Ok(json!({"new_session_mode": mode.as_str()}))
        }
        "provider.set_new_session_title_rule" => {
            // The user's choice only: no tool of an agent reaches this method.
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Chosen {
                title_rule: String,
            }
            let Chosen { title_rule } = serde_json::from_value(params)?;
            let rule = crate::titles::checked_rule(&title_rule)?;
            let changed = set_new_session_title_rule(&daemon.paths, rule.as_deref())?;
            // What new sessions follow now: emptied here, all machines' rule may still be one.
            let (in_force, from) = title_rule_in_force(&daemon.paths)?;
            if changed {
                daemon
                    .emit(
                        "provider.new_session_title_rule_changed",
                        json!({"title_rule": in_force}),
                    )
                    .map_err(|error| Failure::new("unavailable", error.to_string()))?;
            }
            Ok(json!({"new_session_title_rule": in_force, "from": from}))
        }
        "provider.add_account" | "provider.remove_account" | "provider.set_account" => {
            // The user's choice only: no tool of an agent reaches these methods.
            let mut answer = crate::accounts::call(&daemon, method, params)?;
            answer["bots"] = crate::bots::follow_active_account(&daemon).into();
            // Each account has its own: read again when the active one is another.
            crate::models::check(&daemon);
            Ok(answer)
        }
        // The user's too.
        "provider.rename_account" => crate::accounts::rename(&daemon, params),
        "provider.judge_noticed" => {
            if judge_noticed(&daemon.paths)? {
                let judge = Settings::load(&daemon.paths)
                    .map_err(|error| Failure::new("invalid-config", error))?
                    .judge;
                judge_changed(&daemon, judge.as_ref())
                    .map_err(|error| Failure::new("unavailable", error.to_string()))?;
            }
            Ok(json!({}))
        }
        method => Err(Failure::new(
            "unknown-method",
            format!("unknown method `{method}`"),
        )),
    }
}

/// The id the provider lists for the model `asked` (`provider::listed_model`), once its models are
/// known; the model as asked until then, which its session checks.
fn listed_or_asked(daemon: &Daemon, provider: &'static Provider, asked: String) -> String {
    let settings = Settings::load(&daemon.paths).unwrap_or_default();
    let check = Check::of(provider, &daemon.paths, &settings, Version::Skip);
    known_models(daemon, &check)
        .and_then(|models| {
            let offered = models.iter().filter_map(|m| m["id"].as_str());
            provider::listed_model(offered, &asked).map(str::to_owned)
        })
        .unwrap_or(asked)
}

/// One change of `providers.toml` at a time: each reads what the one before wrote.
static WRITING: crate::locks::Lock<()> = crate::locks::Lock::named("providers::WRITING", ());

/// Sets `enabled` under the provider's table of `providers.toml`, the rest of the file kept as
/// the user wrote it, comments included; the file is made when there is none. Whether it
/// changed. A file the daemon cannot read is refused and left as it is.
fn set_enabled(paths: &Paths, name: &str, enabled: bool) -> Result<bool, Failure> {
    let _writing = WRITING.lock().unwrap();
    let file = provider::file(paths);
    let unavailable =
        |error: std::io::Error| Failure::new("unavailable", format!("providers.toml: {error}"));
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(unavailable(error)),
    };
    let before = Settings::parse(&text).map_err(|error| Failure::new("invalid-config", error))?;
    if before.enabled(name) == enabled {
        return Ok(false);
    }
    let mut document: toml_edit::DocumentMut =
        text.parse().map_err(|error: toml_edit::TomlError| {
            Failure::new(
                "invalid-config",
                format!("providers.toml: {}", error.message()),
            )
        })?;
    if !document.contains_key(name) {
        document.insert(name, toml_edit::Item::Table(toml_edit::Table::new()));
    }
    let table = document[name].as_table_like_mut().ok_or_else(|| {
        Failure::new(
            "invalid-config",
            format!("providers.toml: {name}: not a table"),
        )
    })?;
    match table
        .get_mut("enabled")
        .and_then(toml_edit::Item::as_value_mut)
    {
        // The comment after the value stays with it.
        Some(value) => {
            let decor = value.decor().clone();
            *value = enabled.into();
            *value.decor_mut() = decor;
        }
        None => {
            table.insert("enabled", toml_edit::value(enabled));
        }
    }
    let text = document.to_string();
    Settings::parse(&text).map_err(|error| Failure::new("invalid-config", error))?;
    std::fs::create_dir_all(&paths.config).map_err(unavailable)?;
    crate::turn::still_asked()?;
    write_in_place(&file, &text).map_err(unavailable)?;
    Ok(true)
}

/// Sets `[judge]` in `providers.toml`, or `judge = "none"` when `judge` is none: the user chose
/// no judge, and none is ever picked for them. The rest of the file is kept as the user wrote it.
/// Whether it changed.
fn set_judge(paths: &Paths, judge: Option<&Judge>) -> Result<bool, Failure> {
    edit_judge(paths, |before, document| {
        if before.judge_set && before.judge.as_ref() == judge {
            return false;
        }
        document.remove("judge");
        match judge {
            Some(judge) => document.insert("judge", judge_table(judge)),
            None => document.insert("judge", toml_edit::value(provider::NO_JUDGE)),
        };
        true
    })
}

/// Drops this machine's own `[new_session]`: all machines' applies again.
pub(crate) fn forget_new_session(paths: &Paths) -> Result<(), Failure> {
    set_new_session(paths, None).map(drop)
}

/// The title rule new sessions follow and where it comes from: `own` (this machine's), `all`
/// (all machines', while this machine has none) or none.
fn title_rule_in_force(paths: &Paths) -> Result<(Option<String>, Option<&'static str>), Failure> {
    let invalid = |error| Failure::new("invalid-config", error);
    let own = Settings::own(paths)
        .map_err(invalid)?
        .new_session_title_rule;
    let in_force = Settings::load(paths)
        .map_err(invalid)?
        .new_session_title_rule;
    let from = match (&own, &in_force) {
        (Some(_), _) => Some("own"),
        (None, Some(_)) => Some("all"),
        (None, None) => None,
    };
    Ok((in_force, from))
}

/// Drops this machine's own title rule: all machines' applies again.
pub(crate) fn forget_title_rule(paths: &Paths) -> Result<(), Failure> {
    set_new_session_title_rule(paths, None).map(drop)
}

/// Writes `rule` as this machine's own title rule, checked: what a hub that does not keep it
/// for all machines leaves to this machine.
pub(crate) fn keep_title_rule(paths: &Paths, rule: &str) -> Result<(), Failure> {
    let rule = crate::titles::checked_rule(rule)?;
    set_new_session_title_rule(paths, rule.as_deref()).map(drop)
}

/// Drops this machine's own judge, or its choice of none: all machines' applies again.
pub(crate) fn forget_judge(paths: &Paths) -> Result<(), Failure> {
    edit_judge(paths, |_, document| document.remove("judge").is_some()).map(drop)
}

/// Why this machine cannot run `model` of `provider`, as far as it knows: the provider is not
/// ready here, or the models it said it offers have none of that name nor of its family.
pub fn lacks(daemon: &Daemon, provider: &str, model: Option<&str>) -> Option<String> {
    let settings = Settings::load(&daemon.paths).ok()?;
    let provider = get(provider)?;
    let check = Check::of(provider, &daemon.paths, &settings, Version::Known);
    if let Some(why) = check.why_not() {
        return Some(format!("provider {} {why}", provider.name));
    }
    let model = model?;
    let models = known_models(
        daemon,
        &Check::of(provider, &daemon.paths, &settings, Version::Skip),
    )?;
    let offered = models.iter().filter_map(|m| m["id"].as_str());
    match provider::resolved_model(offered, model) {
        Some(_) => None,
        None => Some(format!(
            "this machine's {} offers no model {model}",
            provider.name
        )),
    }
}

/// Sets `[new_session]` in `providers.toml`, or removes it when `chosen` is none: new sessions
/// follow what the provider proposes again. The rest of the file is kept as the user wrote it.
/// Whether it changed.
fn set_new_session(paths: &Paths, chosen: Option<&NewSession>) -> Result<bool, Failure> {
    edit_judge(paths, |before, document| {
        if before.new_session.as_ref() == chosen {
            return false;
        }
        document.remove("new_session");
        if let Some(chosen) = chosen {
            let mut table = toml_edit::Table::new();
            table.insert("provider", toml_edit::value(chosen.provider.as_str()));
            if let Some(model) = &chosen.model {
                table.insert("model", toml_edit::value(model.as_str()));
            }
            if let Some(effort) = &chosen.effort {
                table.insert("effort", toml_edit::value(effort.as_str()));
            }
            document.insert("new_session", toml_edit::Item::Table(table));
        }
        true
    })
}

/// Sets `new_session_mode` in `providers.toml`: the mode a session the user starts is in. Auto is
/// what the file says nothing of, so it removes the key. The rest of the file is kept as the user
/// wrote it. Whether it changed.
fn set_new_session_mode(paths: &Paths, mode: GateMode) -> Result<bool, Failure> {
    edit_judge(paths, |before, document| {
        if before.new_session_mode == mode {
            return false;
        }
        match mode {
            GateMode::Auto => document.remove("new_session_mode"),
            _ => document.insert("new_session_mode", toml_edit::value(mode.as_str())),
        };
        true
    })
}

/// Sets `new_session_title_rule` in `providers.toml`, or removes it for none: how the user wants
/// sessions titled. The rest of the file is kept as the user wrote it. Whether it changed.
fn set_new_session_title_rule(paths: &Paths, rule: Option<&str>) -> Result<bool, Failure> {
    edit_judge(paths, |before, document| {
        if before.new_session_title_rule.as_deref() == rule {
            return false;
        }
        match rule {
            None => document.remove("new_session_title_rule"),
            Some(rule) => document.insert("new_session_title_rule", toml_edit::value(rule)),
        };
        true
    })
}

/// `[judge]` as `providers.toml` holds it.
fn judge_table(judge: &Judge) -> toml_edit::Item {
    let mut table = toml_edit::Table::new();
    table.insert("provider", toml_edit::value(judge.provider.as_str()));
    if let Some(model) = &judge.model {
        table.insert("model", toml_edit::value(model.as_str()));
    }
    if judge.picked {
        table.insert("picked", toml_edit::value(true));
    }
    toml_edit::Item::Table(table)
}

/// Changes `providers.toml` with `edit`, given the settings it held: the file is written when
/// `edit` says it changed it, after the text is read back as settings. Whether it changed.
pub(crate) fn edit_judge(
    paths: &Paths,
    edit: impl FnOnce(&Settings, &mut toml_edit::DocumentMut) -> bool,
) -> Result<bool, Failure> {
    let _writing = WRITING.lock().unwrap();
    let file = provider::file(paths);
    let unavailable =
        |error: std::io::Error| Failure::new("unavailable", format!("providers.toml: {error}"));
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(unavailable(error)),
    };
    let before = Settings::parse(&text).map_err(|error| Failure::new("invalid-config", error))?;
    let mut document: toml_edit::DocumentMut =
        text.parse().map_err(|error: toml_edit::TomlError| {
            Failure::new(
                "invalid-config",
                format!("providers.toml: {}", error.message()),
            )
        })?;
    if !edit(&before, &mut document) {
        return Ok(false);
    }
    let text = document.to_string();
    Settings::parse(&text).map_err(|error| Failure::new("invalid-config", error))?;
    std::fs::create_dir_all(&paths.config).map_err(unavailable)?;
    crate::turn::still_asked()?;
    write_in_place(&file, &text).map_err(unavailable)?;
    Ok(true)
}

pub use flottille_core::provider::SMALLEST;

/// What the comment above a judge Flottille picked says.
const PICKED: &str = "# Picked by Flottille as the Auto judge: the smallest model of the first \
                      provider installed and signed in.\n# Change it in Settings, or choose no \
                      judge there (judge = \"none\").\n";

/// Picks the Auto judge of a user who never chose one, nor chose none: the smallest model
/// (`SMALLEST`) of the first provider, in Flottille's order, that is enabled, installed (its
/// program on `PATH`; a test override is not an install) and signed in where Flottille can see
/// it (its login file present, never opened, or its sign-in variable set). Written once to
/// `providers.toml`, marked `picked` until the user saw the notice, and said once with
/// `provider.judge_changed`. Nothing when the file says anything of the judge, or no provider
/// fits.
///
/// A user who chose before `judge = "none"` existed chose none by removing `[judge]`: their file
/// says nothing of the judge, as a file never chosen in does. The last `provider.judge_changed`
/// stored tells them apart: when it chose no judge, their choice is written as `judge = "none"`,
/// and nothing is picked. One that set a judge (the user's, or one picked) is no choice of none:
/// a judge is picked again.
pub fn pick_judge(daemon: &Daemon) -> Option<Judge> {
    let chose_none = match chose_none(daemon) {
        // While all machines say a judge, this machine's old "no judge" is not written back: it
        // would stand over theirs, as when its user chose to use all machines' value.
        Ok(chose_none) => {
            chose_none
                && flottille_core::all_machines::value(&daemon.paths, provider::JUDGE).is_none()
        }
        Err(error) => {
            unpicked(&error.to_string());
            return None;
        }
    };
    let mut picked = None;
    let written = edit_judge(&daemon.paths, |before, document| {
        if before.judge_set {
            return false;
        }
        if chose_none {
            document.insert("judge", toml_edit::value(provider::NO_JUDGE));
            return true;
        }
        let Some((provider, model)) = smallest_ready(&daemon.paths, before) else {
            return false;
        };
        let judge = Judge {
            provider: provider.to_owned(),
            model: Some(model.to_owned()),
            picked: true,
        };
        let mut table = judge_table(&judge);
        if let Some(table) = table.as_table_mut() {
            // A blank line from what stands before it, when anything does.
            let blank = if document.is_empty() { "" } else { "\n" };
            table.decor_mut().set_prefix(format!("{blank}{PICKED}"));
        }
        document.insert("judge", table);
        picked = Some(judge);
        true
    });
    match written {
        Ok(true) if picked.is_some() => {
            if let Err(error) = judge_changed(daemon, picked.as_ref()) {
                eprintln!("flottille daemon: the judge picked could not be said: {error}");
            }
            picked
        }
        Ok(_) => None,
        Err(failure) => {
            unpicked(&failure.message);
            None
        }
    }
}

/// The smallest model (`SMALLEST`) of the first provider, in Flottille's order, that is enabled,
/// installed (its program on `PATH`; a test override is not an install) and signed in where
/// Flottille can see it (its login file present, never opened, or its sign-in variable set): what
/// Flottille picks as the Auto judge and as the compactor for a user who never chose one.
pub fn smallest_ready(paths: &Paths, settings: &Settings) -> Option<(&'static str, &'static str)> {
    PROVIDERS.iter().find_map(|provider| {
        let (_, model) = SMALLEST.iter().find(|(name, _)| *name == provider.name)?;
        let check = Check::of(provider, paths, settings, Version::Skip);
        let signed_in = check.login_present || check.api_key.is_some();
        (check.program.is_some() && check.ready() && signed_in).then_some((provider.name, *model))
    })
}

/// What a switch turned on picks (the judge's, the compaction's): the smallest model of the
/// first provider ready among those Flottille lists (`smallest_ready`), else the first provider
/// enabled, installed and signed in, on its default model.
pub fn ready_pick(
    paths: &Paths,
    settings: &Settings,
) -> Option<(&'static str, Option<&'static str>)> {
    if let Some((provider, model)) = smallest_ready(paths, settings) {
        return Some((provider, Some(model)));
    }
    PROVIDERS.iter().find_map(|provider| {
        let check = Check::of(provider, paths, settings, Version::Skip);
        let signed_in = check.login_present || check.api_key.is_some();
        (check.program.is_some() && check.ready() && signed_in).then_some((provider.name, None))
    })
}

/// Whether the last `provider.judge_changed` chose no judge: read once from the end of the store
/// (a new user has none, and that would be a walk through every event at each judgement), then
/// kept by `judge_changed`.
fn chose_none(daemon: &Daemon) -> Result<bool, flottille_core::Error> {
    let mut known = daemon.judge_chose_none.lock().unwrap();
    if let Some(chose_none) = *known {
        return Ok(chose_none);
    }
    let last = daemon.read(|store| store.last_event_named("provider.judge_changed"))?;
    let chose_none = last.is_some_and(|event| event.data["judge"].is_null());
    *known = Some(chose_none);
    Ok(chose_none)
}

/// Says `provider.judge_changed`, and keeps what `chose_none` answers next.
fn judge_changed(daemon: &Daemon, judge: Option<&Judge>) -> Result<(), Box<dyn std::error::Error>> {
    let mut known = daemon.judge_chose_none.lock().unwrap();
    daemon.emit("provider.judge_changed", json!({"judge": judge}))?;
    *known = Some(judge.is_none());
    Ok(())
}

/// Says in the daemon's log why no judge could be picked: once for each reason in the daemon's
/// life, not at each judgement that tries again.
fn unpicked(why: &str) {
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap();
    if !said.iter().any(|reason| reason == why) {
        eprintln!("flottille daemon: no Auto judge could be picked: {why}");
        said.push(why.to_owned());
    }
}

/// The user saw the notice of the judge Flottille picked: it is theirs now, and the notice is not
/// shown again. Whether it changed.
fn judge_noticed(paths: &Paths) -> Result<bool, Failure> {
    edit_judge(paths, |before, document| {
        if !before.judge.as_ref().is_some_and(|judge| judge.picked) {
            return false;
        }
        document["judge"]
            .as_table_like_mut()
            .is_some_and(|table| table.remove("picked").is_some())
    })
}

/// Writes `text` in place of `file`, through a temporary file beside it so that a reader sees
/// the old file or the new one, never half of one. A symbolic link stays one (its target is
/// written, the temporary file beside the target, made when the link dangles), the file's mode
/// is kept, and no temporary file stays when a step fails.
pub fn write_in_place(file: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let real = written_path(file)?;
    let mode = std::fs::metadata(&real).ok().map(|m| m.permissions());
    let name = real.file_name().unwrap_or_default().to_string_lossy();
    let writing = real.with_file_name(format!(".{name}.tmp"));
    let written = (|| {
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(mode.as_ref().map_or(0o644, |m| m.mode() & 0o777))
            .open(&writing)?;
        out.write_all(text.as_bytes())?;
        // The mode asked at creation is the umask's to narrow: the file's own is set again.
        if let Some(mode) = mode {
            out.set_permissions(mode)?;
        }
        // On the disk before it takes the file's name: a crash never leaves the file empty.
        out.sync_all()?;
        drop(out);
        std::fs::rename(&writing, &real)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&writing);
    }
    written
}

/// Where `file` is written: what it resolves to, or, when it is a symbolic link whose target does
/// not exist yet, that target (followed link by link, a relative one from its link's folder). A
/// folder is never made for it: a target without one is refused.
fn written_path(file: &Path) -> std::io::Result<PathBuf> {
    if let Ok(real) = std::fs::canonicalize(file) {
        return Ok(real);
    }
    let mut path = file.to_owned();
    let mut followed = false;
    // The system's own bound on a chain of links.
    for _ in 0..40 {
        let Ok(target) = std::fs::read_link(&path) else {
            let folder = path
                .parent()
                .filter(|folder| !folder.as_os_str().is_empty());
            return match folder {
                Some(folder) if followed && !folder.is_dir() => Err(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    format!(
                        "the link points to {}, whose folder does not exist",
                        path.display()
                    ),
                )),
                _ => Ok(path),
            };
        };
        path = path.parent().unwrap_or(Path::new("")).join(target);
        followed = true;
    }
    Err(std::io::Error::other("too many levels of symbolic links"))
}

/// The answer to a switch. When the file was written but its event could not be sent, the
/// change happened all the same: the answer says so rather than refusing.
fn switched(name: &str, enabled: bool, announced: Result<(), String>) -> Value {
    let mut answer = json!({"name": name, "enabled": enabled});
    if let Err(error) = announced {
        answer["warning"] = json!(format!(
            "providers.toml was written, but its event could not be sent: {error}"
        ));
    }
    answer
}

/// What a new session starts on, in words: `claude, opus, high`, the provider's own words for
/// what is left out.
fn new_session_words(chosen: &Value) -> String {
    let Some(provider) = chosen["provider"].as_str() else {
        return "what the provider proposes".into();
    };
    match (chosen["model"].as_str(), chosen["effort"].as_str()) {
        (None, None) => format!("{provider}, the model and the effort it proposes"),
        (model, effort) => format!(
            "{provider}, {}, {}",
            model.unwrap_or("the model it proposes"),
            effort.unwrap_or("the effort it proposes")
        ),
    }
}

/// What `flottille provider new-session` says once it set what a new session starts on.
pub fn new_session_text(chosen: &Value) -> String {
    format!("New sessions start on {}.\n", new_session_words(chosen))
}

/// A mode as the command line says it: `Full`; Auto when the answer says none.
fn mode_word(mode: &Value) -> &'static str {
    match mode.as_str() {
        Some("ask") => "Ask",
        Some("full") => "Full",
        _ => "Auto",
    }
}

/// What `flottille provider new-session --mode` says once it set the mode a new session starts in.
pub fn new_session_mode_text(answer: &Value) -> String {
    format!(
        "New sessions start in {}.\n",
        mode_word(&answer["new_session_mode"])
    )
}

/// What `flottille provider new-session --title-rule` says once it set the rule: the rule new
/// sessions follow now, all machines' when this machine's was emptied under it.
pub fn new_session_title_rule_text(answer: &Value) -> String {
    match (
        answer["new_session_title_rule"].as_str(),
        answer["from"].as_str(),
    ) {
        (Some(rule), Some("all")) => format!(
            "New sessions are titled by all machines' rule: {}.\n",
            rule.trim_end_matches('.')
        ),
        (Some(rule), _) => format!(
            "New sessions are titled by your rule: {}.\n",
            rule.trim_end_matches('.')
        ),
        (None, _) => "New sessions are titled by Flottille's guidance alone.\n".to_owned(),
    }
}

/// `flottille provider list`: each provider, whether its agents can run, and the Auto judge,
/// said picked by Flottille until the user saw it.
pub fn list_text(answer: &Value) -> String {
    let mut shown = String::new();
    for provider in answer["providers"].as_array().into_iter().flatten() {
        let name = provider["name"].as_str().unwrap_or_default();
        shown.push_str(
            &match (provider["enabled"] == true, provider["why"].as_str()) {
                (false, _) => format!("{name}: disabled\n"),
                (true, None) => format!("{name}: enabled, its agents can run\n"),
                (true, Some(why)) => format!("{name}: enabled, its agents cannot run: {why}\n"),
            },
        );
        if let Some(limits) = provider::limits_said(&provider["limits"], now_ms()) {
            shown.push_str(&format!("  {limits}\n"));
        }
    }
    let judge = &answer["judge"];
    shown.push_str(&match judge["provider"].as_str() {
        None => "Auto judge: none, so Auto asks like Ask.\n".into(),
        Some(provider) => {
            let model = judge["model"]
                .as_str()
                .map(|model| format!(" ({model})"))
                .unwrap_or_default();
            let picked = if judge["picked"] == true {
                ", picked by Flottille: change it in Settings, or choose no judge there"
            } else {
                ""
            };
            format!("Auto judge: {provider}{model}{picked}.\n")
        }
    });
    shown.push_str(&format!(
        "New session mode: {}.\n",
        mode_word(&answer["new_session_mode"])
    ));
    shown.push_str(&format!(
        "Title rule: {}.\n",
        answer["new_session_title_rule"]
            .as_str()
            .map_or("none", |rule| rule.trim_end_matches('.'))
    ));
    shown.push_str(&format!(
        "New sessions: {}.\n",
        new_session_words(&answer["new_session"])
    ));
    shown
}

/// Every provider as `doctor` reports it, with the models it offers (`null` until a session of
/// its agent said them; those another version said, outdated, until a session says them again),
/// and the project's default provider and model when one is named. A start check that is not known
/// is made in the background: the list says it runs, and an agent that starts meanwhile waits for it.
fn list(daemon: &Arc<Daemon>, project: Option<&Project>) -> Result<Value, Failure> {
    let settings =
        Settings::load(&daemon.paths).map_err(|error| Failure::new("invalid-config", error))?;
    let providers: Vec<Value> = checks(&daemon.paths, &settings, Version::Listed)
        .iter()
        .map(|check| {
            let mut entry = check.to_json();
            let to_find = check.to_find();
            if let Some((_, program)) = to_find.filter(|_| check.found.is_none()) {
                let (account, program) = (check.account.clone(), program.to_owned());
                bare_check::in_background(daemon, check.provider, account, program, false);
            }
            let running = bare_check::running(check.provider.name);
            entry["checking"] = json!(to_find.is_some() && running);
            let mut warnings = check.warnings_of_kind();
            // A listing of its models the provider refused for no login.
            warnings.extend(crate::models::refused(check).map(|line| (WarningKind::SignIn, line)));
            let ignored = check.ignored_switches(&daemon.paths);
            warnings.extend(ignored.map(|line| (WarningKind::Switches, line)));
            entry["warnings"] = json!(warnings.iter().map(|(_, w)| w).collect::<Vec<_>>());
            entry["warning_kinds"] =
                json!(warnings.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>());
            let last = last_models(daemon, check);
            entry["models_outdated"] = json!(last.as_ref().is_some_and(|(_, current)| !current));
            entry["models"] = json!(last.map(|(models, _)| models));
            entry["models_learning"] = json!(crate::models::learning(check.provider.name));
            entry["images"] = json!(takes_images(daemon, check.provider.name));
            entry["limits"] = json!(limits(daemon, check, &settings));
            entry["accounts"] = crate::accounts::listed(daemon, check.provider.name, &settings);
            for account in entry["accounts"].as_array_mut().into_iter().flatten() {
                let name = account["name"].as_str().unwrap_or_default().to_owned();
                if let Some(limits) = limits_on(daemon, check, &name) {
                    account["limits"] = json!(limits);
                }
                if let Some(at) = limits_at(daemon, check, &name) {
                    account["limits_at"] = json!(at);
                }
                if crate::sign_in::runs_on(check.provider.name, &name) {
                    account["signing_in"] = json!(true);
                }
            }
            entry["sign_in"] = crate::accounts::sign_in(check.provider);
            entry
        })
        .collect();
    let mut answer = json!({
        "providers": providers,
        "judge": settings.judge,
        "new_session": settings.new_session,
        "new_session_mode": settings.new_session_mode.as_str(),
        "new_session_title_rule": settings.new_session_title_rule,
    });
    // Where the mode is chosen, what Ask and Auto leave open there is said (`docs/vault.md`).
    if crate::confine::ENVIRONMENTS_OPEN {
        answer["environments_open"] = json!(true);
    }
    if let Some(project) = project {
        let provider = project_provider(project, &settings);
        answer["project"] = json!({
            "name": project.name,
            "provider": provider.map(|p| p.name),
            "model": project.model,
        });
    }
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #1745: the models a provider's agents listed last are known from the daemon's start, so
    /// that naming a model, or opening Settings, never waits for the store.
    #[test]
    fn the_models_a_provider_listed_are_read_without_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            runtime: dir.path().join("runtime"),
            state: dir.path().join("state"),
            config: dir.path().join("config"),
            data: dir.path().join("data"),
        };
        let store = flottille_core::store::Store::open_in_memory().unwrap();
        let models = json!([{"id": "haiku", "name": "Haiku"}]);
        store
            .set_provider_models("claude", Some("override; keys "), &models)
            .unwrap();
        let projects = crate::projects::Projects::open(&paths).unwrap();
        let daemon = Daemon::new(&paths, store, projects, 0, None);
        let check = Check::of(
            get("claude").unwrap(),
            &paths,
            &Settings::default(),
            Version::Skip,
        );

        let (last, accesses) =
            crate::tree::tests::store_accesses(&daemon, || last_models(&daemon, &check));
        assert_eq!(
            last.map(|(listed, _)| listed),
            Some(vec![models[0].clone()])
        );
        assert_eq!(accesses, 0);
    }

    fn short(tools: Vec<String>) -> Vec<String> {
        tools
            .into_iter()
            .map(|t| t.strip_prefix("mcp__flottille__").unwrap().to_owned())
            .collect()
    }

    #[test]
    fn the_providers_are_in_the_order_of_their_names() {
        let names: Vec<&str> = PROVIDERS.iter().map(|p| p.name).collect();
        assert_eq!(names, provider::NAMES);
    }

    #[test]
    fn a_root_agent_gets_ask_the_agent_tools_and_approval_answer() {
        let tools = short(claude::PROVIDER.tools(true, false, false, false, false));
        assert_eq!(
            tools,
            [
                "fs_read",
                "fs_list",
                "search",
                "fs_write",
                "fs_edit",
                "tasks",
                "run",
                "run_status",
                "skill_read",
                "workspace",
                "web",
                "services",
                "connections",
                "agent_launch",
                "agent_send",
                "agent_status",
                "agent_stop",
                "skills",
                "commands",
                "setup",
                "project",
                "routine",
                "wake",
                "follow",
                "report",
                "ask",
                "session_send",
                "session_read",
                "session_title",
                "approval_answer",
            ]
        );
    }

    #[test]
    fn a_child_agent_has_no_title_tool() {
        let title = "session_title".to_owned();
        assert!(short(claude::PROVIDER.tools(true, false, false, false, false)).contains(&title));
        for at_depth_limit in [false, true] {
            let child = short(claude::PROVIDER.tools(false, at_depth_limit, true, true, true));
            assert!(!child.contains(&title), "{child:?}");
        }
    }

    #[test]
    fn the_tools_follow_what_the_agent_can_do() {
        let leaf = short(claude::PROVIDER.tools(false, true, false, false, false));
        assert_eq!(leaf.len(), 17);
        assert!(leaf.contains(&"ask".to_owned()));
        assert!(
            !leaf
                .iter()
                .any(|t| t.starts_with("agent_") || t == "session_send")
        );
        assert!(!leaf.contains(&"approval_answer".to_owned()));
        let lead_child = short(claude::PROVIDER.tools(false, false, false, false, false));
        assert!(lead_child.contains(&"ask".to_owned()));
        assert!(lead_child.contains(&"approval_answer".to_owned()));
        assert!(!lead_child.contains(&"session_send".to_owned()));
        // A child does its brief: the project's skills, commands, setup and settings are the
        // root's. It reads the tasks it runs and changes none of them, and reads the workspaces
        // and removes its own (the gate and the family refuse the rest).
        for child in [&leaf, &lead_child] {
            assert!(child.contains(&"tasks".to_owned()));
            assert!(child.contains(&"workspace".to_owned()));
            for family in ["skills", "commands", "setup", "project", "routine"] {
                assert!(!child.contains(&family.to_owned()), "{family}");
            }
        }
    }

    #[test]
    fn a_root_agent_in_main_with_a_forge_lists_the_forge_tools() {
        // The same tools in `main` and in a workspace: the place does not decide, the project's
        // declarations do, and what is allowed stays the gate's business.
        let bare = short(claude::PROVIDER.tools(true, false, false, false, false));
        for tool in ["forge", "tickets"] {
            assert!(!bare.contains(&tool.to_owned()), "{tool}");
        }
        let forge = short(claude::PROVIDER.tools(true, false, true, false, false));
        assert_eq!(forge[8], "forge", "after the command tools");
        assert_eq!(forge[9], "skill_read", "after forge");
        assert_eq!(forge[10], "workspace", "after skill_read");
        assert!(!forge.contains(&"tickets".to_owned()));
        let both = short(claude::PROVIDER.tools(true, false, true, true, false));
        assert_eq!(both.len(), 32);
        assert_eq!(both[10], "tickets", "after skill_read");
        assert_eq!(both[11], "workspace", "after tickets");
        assert_eq!(
            short(claude::PROVIDER.tools(false, true, true, true, false)).len(),
            19
        );
    }

    #[test]
    fn vault_is_listed_only_when_the_project_sees_an_entry() {
        // Without one it could only say the vault is empty (`docs/vault.md`).
        let none = short(claude::PROVIDER.tools(true, false, false, false, false));
        assert!(!none.contains(&"vault".to_owned()));
        let seen = short(claude::PROVIDER.tools(true, false, false, false, true));
        let services = seen.iter().position(|t| t == "services").unwrap();
        assert_eq!(seen[services + 1], "vault", "after services");
        let leaf = short(claude::PROVIDER.tools(false, true, false, false, true));
        assert!(
            leaf.contains(&"vault".to_owned()),
            "a child uses secrets too"
        );
    }

    #[test]
    fn tickets_is_listed_only_when_a_tracker_is_declared() {
        // Without a tracker it could only refuse (`docs/reference/mcp.md` §4 rule 9).
        let tracker = short(claude::PROVIDER.tools(true, false, false, true, false));
        assert_eq!(tracker[9], "tickets", "after skill_read");
        assert!(!tracker.contains(&"forge".to_owned()));
        let forge = short(claude::PROVIDER.tools(true, false, true, false, false));
        assert!(!forge.contains(&"tickets".to_owned()));
    }

    #[test]
    fn workspace_is_listed_in_any_project_to_every_agent() {
        // Its remove acts in `main` too, naming the workspace: the close command closes one in
        // any project; a child removes its own.
        for (forge, tracker) in [(false, false), (true, false), (false, true), (true, true)] {
            for root in [true, false] {
                let listed = short(claude::PROVIDER.tools(root, false, forge, tracker, false));
                assert!(listed.contains(&"workspace".to_owned()));
            }
        }
    }

    #[test]
    fn each_provider_names_flottille_s_tools_its_own_way() {
        assert_eq!(
            claude::PROVIDER.tools(true, false, false, false, false)[0],
            "mcp__flottille__fs_read"
        );
        assert_eq!(
            opencode::PROVIDER.tools(true, false, false, false, false)[0],
            "flottille_fs_read"
        );
        assert_eq!(
            opencode::PROVIDER.tool_of("flottille_report"),
            Some("report")
        );
        assert_eq!(opencode::PROVIDER.tool_of("bash"), None);
    }

    #[test]
    fn a_version_is_the_first_number_of_three_parts() {
        assert_eq!(first_version("v24.11.0\n").as_deref(), Some("24.11.0"));
        assert_eq!(
            first_version("2.1.300 (Claude Code)").as_deref(),
            Some("2.1.300")
        );
        assert_eq!(
            first_version("tool 1.2 then 3.4.5-beta.1 x").as_deref(),
            Some("3.4.5-beta.1")
        );
        assert_eq!(first_version("no version"), None);
    }

    #[test]
    fn a_failed_write_leaves_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        // A folder in the file's place: the temporary file is written, and the rename fails.
        let file = dir.path().join("providers.toml");
        std::fs::create_dir(&file).unwrap();
        std::fs::write(file.join("kept"), "").unwrap();

        assert!(write_in_place(&file, "[claude]\nenabled = true\n").is_err());

        let names: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["providers.toml"]);
    }

    #[test]
    fn a_chain_of_dangling_links_is_written_at_its_last_target_and_the_links_stay() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("dotfiles")).unwrap();
        let (first, second) = (dir.path().join("providers.toml"), dir.path().join("second"));
        std::os::unix::fs::symlink("second", &first).unwrap();
        std::os::unix::fs::symlink("dotfiles/providers.toml", &second).unwrap();

        write_in_place(&first, "[claude]\nenabled = true\n").unwrap();

        assert_eq!(std::fs::read_link(&first).unwrap(), Path::new("second"));
        assert_eq!(
            std::fs::read_link(&second).unwrap(),
            Path::new("dotfiles/providers.toml")
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("dotfiles/providers.toml")).unwrap(),
            "[claude]\nenabled = true\n"
        );
    }

    #[test]
    fn a_loop_of_links_is_refused_with_a_sentence() {
        let dir = tempfile::tempdir().unwrap();
        let (first, second) = (dir.path().join("providers.toml"), dir.path().join("second"));
        std::os::unix::fs::symlink("second", &first).unwrap();
        std::os::unix::fs::symlink("providers.toml", &second).unwrap();

        let error = write_in_place(&first, "").unwrap_err();

        assert!(error.to_string().contains("too many levels"), "{error}");
    }

    #[test]
    fn a_write_whose_event_could_not_be_sent_answers_that_the_change_happened() {
        assert_eq!(
            switched("opencode", false, Ok(())),
            json!({"name": "opencode", "enabled": false})
        );
        assert_eq!(
            switched("opencode", true, Err("disk I/O error".into())),
            json!({"name": "opencode", "enabled": true, "warning":
                "providers.toml was written, but its event could not be sent: disk I/O error"})
        );
    }

    #[test]
    fn grouped_option_values_are_flattened() {
        let option =
            json!({"options": [{"value": "a"}, {"group": "g", "options": [{"value": "b"}]}]});
        assert_eq!(values(&option), ["a", "b"]);
    }
}
