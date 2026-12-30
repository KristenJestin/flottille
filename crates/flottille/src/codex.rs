//! Codex through Flottille's own bridge, `flottille bridge codex` (`docs/agents.md`, "Bare mode
//! for Codex"): how the daemon starts the bridge, the bare configuration, environment and
//! thread that leave Codex nothing but Flottille's tools, and what `flottille doctor` checks.
//!
//! Codex has no ACP mode of its own: the bridge drives `codex app-server` on stdio. Codex has no
//! allowlist of tools either: its bare mode is the switches below, each with the place in
//! Codex's source that shows what it shuts in `docs/agents.md`. No version is known to hold them:
//! the installed program is checked by what it offers a model (`codex_check.rs`).

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use flottille_core::agent::Agent;
use flottille_core::paths::{Paths, ensure_private_dir};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::accounts::Keeps;
use crate::claude::BOUNDARY;
use crate::providers::{self, Env, MCP_SERVER, Program, Provider};

/// A tool call waiting on a run sends nothing for a while: Codex's MCP limit must outlast it.
const TOOL_WAIT_SEC: u64 = 600;

/// The variable `codex app-server` takes for a sign-in (`login/src/auth/manager.rs:1536`):
/// passed to Codex's process, and a sign-in for `flottille doctor`. `CODEX_API_KEY` is not one:
/// the app-server does not read it (`app-server/src/lib.rs:550`).
pub const SIGN_IN: [&str; 1] = ["CODEX_ACCESS_TOKEN"];

/// The machine's own Codex settings, which every `codex app-server` loads and nothing turns off;
/// `FLOTTILLE_CODEX_MACHINE_SETTINGS` names another folder, for the tests.
const MACHINE_SETTINGS: &str = "/etc/codex";

/// A Codex certificate authority, which passes as `SSL_CERT_FILE` does
/// (`http-client/src/custom_ca.rs:61`).
const CA_CERTIFICATE: &str = "CODEX_CA_CERTIFICATE";

pub static PROVIDER: Provider = Provider {
    name: "codex",
    title: "Codex",
    program: "codex",
    checked: None,
    may_change: "",
    install: "install Codex and sign in with it first",
    accounts: Keeps {
        variable: "CODEX_HOME",
        folder: ".codex",
        sign_in: "auth.json",
        command: "codex login",
        then: "",
        key_overrides: true,
    },
    login_file,
    api_keys: &SIGN_IN,
    sign_in: "run `codex login` with its login kept in a file (Codex's default), or set \
              CODEX_ACCESS_TOKEN; a login kept in the system's keyring does not reach Flottille's \
              agents",
    withheld,
    tool_prefix: "mcp__flottille__",
    stated_tool,
    command,
    env,
    server: |_| None,
    session_meta,
    // The server's `enabled_tools`, set when its thread starts, filter out every tool they do not
    // name.
    takes_new_tools: false,
    takes_tool_images: true,
    // It keeps the list it first read: `notifications/tools/list_changed` is not taken by default.
    lists_tools_again: false,
    says_every_effort: false,
    // OpenAI keeps a prompt's prefix "5 to 10 minutes of inactivity, up to an hour off-peak": no
    // lifetime to count on (`docs/agents.md`).
    cache_lifetime: || None,
    unready,
    forget_process,
    forget_session,
    forget_agent,
};

/// Whether a variable of the daemon's environment stays out of Codex's (`docs/agents.md`). The
/// user's own Codex settings (`CODEX_HOME` among them) would undo the bare mode, and other
/// sign-ins than Codex's own would reach what bare mode turns off (the realtime voice, a cloud
/// provider's models, `OTEL_*` exports with their headers).
pub fn withheld(name: &str) -> bool {
    if SIGN_IN.contains(&name) || name == CA_CERTIFICATE {
        return false;
    }
    ["CODEX_", "OPENAI_", "AWS_", "OTEL_"]
        .iter()
        .any(|prefix| name.starts_with(prefix))
        || providers::secret_or_forge(name)
}

/// The bridge never asks a permission: Codex's own requests are refused in the bridge.
fn stated_tool(_call: &Value) -> Option<&str> {
    None
}

/// Flottille's own bridge, `flottille bridge codex`, which drives the user's `codex`.
fn command() -> Result<Program, String> {
    crate::codex_program::on_path()?;
    let program = crate::program::own(crate::program::Started::Here)
        .map_err(|e| format!("cannot find Flottille itself: {e}"))?;
    Ok((program, vec!["bridge".into(), "codex".into()]))
}

/// Codex's login file: the active account's, where Flottille's own questions run too
/// (`docs/agents.md`, "Accounts"): in `$CODEX_HOME`, or `~/.codex`, for the first one.
fn login_file() -> Option<PathBuf> {
    crate::accounts::active_sign_in(PROVIDER.name)
}

/// Flottille's folder for Codex: what is the program's, whatever the account, and the first
/// account's.
pub fn folder(paths: &Paths) -> PathBuf {
    paths.data.join("agents/codex")
}

/// Names the folder of the account the bridge runs on, when it is not the first one's.
const ACCOUNT: &str = "FLOTTILLE_CODEX_ACCOUNT";

/// Flottille's folders for Codex on one account: a `CODEX_HOME` of its own, which holds the link to
/// the account's sign-in and Codex's threads, and the catalogue OpenAI's server gives that account.
#[derive(Clone, Debug)]
pub struct Folders {
    pub paths: Paths,
    own: PathBuf,
}

impl Folders {
    /// The account whose sign-in is in `account`, a folder of the user's: none for the first one.
    fn of(paths: &Paths, account: Option<&Path>) -> Folders {
        let own = match account {
            None => folder(paths),
            // By its folder, not its name: another account may take the name.
            Some(account) => {
                let hash = Sha256::digest(account.as_os_str().as_encoded_bytes());
                let name: String = hash[..8].iter().map(|byte| format!("{byte:02x}")).collect();
                folder(paths).join("accounts").join(name)
            }
        };
        Folders {
            paths: paths.clone(),
            own,
        }
    }

    pub fn first(paths: &Paths) -> Folders {
        Folders::of(paths, None)
    }

    /// The account of that name, signed in or not.
    pub fn on(paths: &Paths, account: Option<&str>) -> Result<Folders, String> {
        let folder = crate::accounts::folder_of(paths, &PROVIDER, account)?;
        Ok(Folders::of(paths, folder.as_deref()))
    }

    /// The active account.
    pub fn active(paths: &Paths) -> Folders {
        let active = crate::accounts::active(paths, PROVIDER.name).ok();
        Folders::on(paths, active.as_deref()).unwrap_or_else(|_| Folders::first(paths))
    }

    #[cfg(test)]
    pub fn given_as(paths: &Paths, own: &Path) -> Folders {
        Folders {
            paths: paths.clone(),
            own: own.to_owned(),
        }
    }

    /// The account the daemon started this bridge on.
    pub fn given(paths: &Paths) -> Folders {
        match std::env::var_os(ACCOUNT) {
            Some(own) => Folders {
                paths: paths.clone(),
                own: own.into(),
            },
            None => Folders::first(paths),
        }
    }

    /// Every account an agent ran on, the first one's too.
    pub fn all(paths: &Paths) -> Vec<Folders> {
        let added = std::fs::read_dir(folder(paths).join("accounts"));
        let added = added.into_iter().flatten().flatten().map(|entry| Folders {
            paths: paths.clone(),
            own: entry.path(),
        });
        std::iter::once(Folders::first(paths))
            .chain(added)
            .collect()
    }

    /// What is the account's alone.
    pub fn own(&self) -> &Path {
        &self.own
    }

    /// Its `CODEX_HOME`.
    pub fn home(&self) -> PathBuf {
        self.own.join("codex")
    }

    /// Its `CODEX_HOME` and the empty home made.
    pub fn make(&self) -> Result<(), String> {
        for made in [self.home(), folder(&self.paths).join("home")] {
            ensure_private_dir(&made).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// The variables set on `codex` on this account.
    pub fn environment(&self) -> Vec<(String, String)> {
        let mut variables = environment(&self.paths);
        for (name, value) in &mut variables {
            if name == "CODEX_HOME" {
                *value = self.home().to_string_lossy().into_owned();
            }
        }
        variables
    }
}

/// The folders of the account its tree runs on made, and the user's login linked there: Codex reads
/// and refreshes it itself, Flottille never opens it. An account this machine lacks, or that is not
/// signed in here, starts nothing. The bare mode is the bridge's to set on `codex`.
fn env(paths: &Paths, agent: &Agent) -> Result<Env, String> {
    let account = crate::accounts::folder(paths, &PROVIDER, agent.account_on(PROVIDER.name))?;
    let folders = Folders::of(paths, account.as_deref());
    folders.make()?;
    let keeps = &PROVIDER.accounts;
    if let Some(folder) = account.clone().or_else(|| keeps.first_folder()) {
        let login = keeps.sign_in_file(&folder);
        link_login(&folders.home().join("auth.json"), &login)
            .map_err(|e| format!("cannot link Codex's login: {e}"))?;
    }
    Ok(account
        .map(|_| (ACCOUNT.into(), folders.own.into_os_string()))
        .into_iter()
        .collect())
}

/// `link` names `login`. A file that is not a link is a login made there, and stays.
pub fn link_login(link: &Path, login: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(link) {
        Ok(metadata) if !metadata.file_type().is_symlink() => return Ok(()),
        Ok(_) if std::fs::read_link(link)? == login => return Ok(()),
        Ok(_) => match std::fs::remove_file(link) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    match symlink(login, link) {
        // Another start of the same account made it meanwhile.
        Err(e)
            if e.kind() == std::io::ErrorKind::AlreadyExists
                && std::fs::read_link(link).is_ok_and(|linked| linked == login) =>
        {
            Ok(())
        }
        linked => linked,
    }
}

/// Not ready while the machine has Codex settings of its own.
fn unready() -> Option<String> {
    let folder = std::env::var_os("FLOTTILLE_CODEX_MACHINE_SETTINGS")
        .map_or_else(|| PathBuf::from(MACHINE_SETTINGS), PathBuf::from);
    machine_settings(&folder)
}

fn machine_settings(folder: &Path) -> Option<String> {
    std::fs::symlink_metadata(folder).ok().map(|_| {
        format!(
            "is not ready: {} exists, and Codex loads the machine's settings from it (its \
             configuration, requirements, rules, skills and hooks) before Flottille's, which \
             nothing turns off",
            folder.display()
        )
    })
}

/// `_meta` of `session/new` and `session/resume`: the agent's instructions and tools, which the
/// bridge gives Codex (`codex_bridge.rs`).
fn session_meta(instructions: &str, tools: &[String]) -> Value {
    json!({"codex": {
        "instructions": instructions.replace(&format!("\n\n{BOUNDARY}\n\n"), "\n\n---\n\n"),
        "tools": tools,
    }})
}

fn forget_process(_paths: &Paths, _pid: u32) {}

/// The session's thread goes from the folder of the account it ran on, with the raw output of its tools: Codex deletes it itself, in the
/// background. It stays while Codex's agents cannot run; a test's stand-in for Codex is never
/// asked to.
fn forget_session(paths: &Paths, account: Option<&str>, session: &str) {
    if !crate::claude::is_session_id(session) {
        return;
    }
    let _ = std::fs::remove_file(breaches(paths).join(session));
    if providers::overridden(&PROVIDER).is_some() {
        return;
    }
    let (paths, thread) = (paths.clone(), session.to_owned());
    let folders = Folders::on(&paths, account);
    let account = crate::accounts::counted(account);
    // Its version may be asked, which can take seconds: off the daemon's thread.
    std::thread::spawn(move || {
        let deleted = providers::startable(&paths, &PROVIDER, Some(&account))
            .and_then(|()| crate::codex_bridge::delete_thread(&folders?, &thread));
        if let Err(error) = deleted {
            eprintln!("flottille daemon: Codex's thread {thread} stays: {error}");
        }
    });
}

/// Where the bridge marks a thread in which Codex started a tool of its own, so that its session
/// is not resumed.
pub fn breaches(paths: &Paths) -> PathBuf {
    folder(paths).join("breaches")
}

/// Whether Codex started a tool of its own in that session.
pub fn breached(paths: &Paths, session: &str) -> bool {
    crate::claude::is_session_id(session) && breaches(paths).join(session).exists()
}

fn forget_agent(_paths: &Paths, _agent: &str) {}

/// `codex`'s arguments: its app server on stdio. No switch goes there: one Codex does not know
/// stops it at its start, where the same one in its configuration is ignored, and named.
pub const ARGUMENTS: [&str; 3] = ["app-server", "--listen", "stdio://"];

/// The switches of the bare mode, each a line of the configuration of Flottille's Codex.
const SWITCHES: [&str; 32] = [
    // Nothing runs without Flottille's gate: no approval to ask, nothing written by Codex.
    "approval_policy=\"never\"",
    "sandbox_mode=\"read-only\"",
    "web_search=\"disabled\"",
    // No `AGENTS.md` of the project's.
    "project_doc_max_bytes=0",
    "allow_login_shell=false",
    "include_permissions_instructions=false",
    "include_apps_instructions=false",
    "analytics.enabled=false",
    "feedback.enabled=false",
    // No sub-agent.
    "agents.enabled=false",
    "tools.experimental_request_user_input.enabled=false",
    "skills.include_instructions=false",
    "skills.bundled.enabled=false",
    "features.shell_tool=false",
    "features.shell_snapshot=false",
    "features.view_image=false",
    "features.image_generation=false",
    "features.goals=false",
    "features.apps=false",
    "features.plugins=false",
    "features.remote_plugin=false",
    "features.tool_suggest=false",
    "features.sleep_tool=false",
    "features.memories=false",
    "features.hooks=false",
    "features.skill_mcp_dependency_install=false",
    "features.skip_host_skill_discovery=true",
    "features.stable_environment_tools=false",
    "features.code_mode=false",
    "features.code_mode_only=false",
    "features.multi_agent=false",
    "features.multi_agent_v2=false",
];

/// The setting that names the catalogue Codex reads in place of its own.
const CATALOGUE: &str = "model_catalog_json";

/// The `config.toml` of Flottille's Codex: every switch of the bare mode, and the edited catalogue
/// (`codex_catalogue.rs`), with the features Flottille does not know turned off (`off`, the check's).
pub fn configuration(catalogue: Option<&Path>, off: &[String]) -> String {
    let mut text = String::from("# Written by Flottille at each start of its Codex.\n");
    for switch in SWITCHES {
        text.push_str(switch);
        text.push('\n');
    }
    for feature in off {
        text.push_str(&format!("features.{feature}=false\n"));
    }
    if let Some(catalogue) = catalogue {
        let file = toml_edit::Value::from(catalogue.to_string_lossy().into_owned());
        text.push_str(&format!("{CATALOGUE}={file}\n"));
    }
    text
}

/// Whether a switch of the bare mode sets that feature: named twice, Codex cannot read its
/// configuration.
pub fn sets_feature(name: &str) -> bool {
    SWITCHES.iter().any(|switch| {
        let key = switch.split('=').next().unwrap_or_default();
        key.strip_prefix("features.") == Some(name)
    })
}

/// Before each start of `codex app-server`: the program to start (`codex_program.rs`), its folders,
/// the catalogue without its own tools and the configuration that names it, whatever Codex wrote
/// there since. Refused unless the program was found bare with exactly these, the features the check
/// turned off among them, and is the same one in `folder`, a session's (`codex_check.rs`).
pub fn prepare(folders: &Folders, folder: Option<&Path>) -> Result<PathBuf, String> {
    folders.make()?;
    let program = crate::codex_program::program(&folders.paths)?;
    let catalogue = crate::codex_catalogue::refreshed(folders, &program)?;
    let off = crate::codex_check::passed(folders, &program, folder)?;
    replace(
        &folders.home().join("config.toml"),
        &configuration(Some(&catalogue), &off),
    )?;
    Ok(program)
}

/// `file` holds `text`, whole at any moment: another `codex` may be reading it.
pub fn replace(file: &Path, text: &str) -> Result<(), String> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    if std::fs::read(file).is_ok_and(|now| now == text.as_bytes()) {
        return Ok(());
    }
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    let beside = file.with_extension(format!("{}-{next}.new", std::process::id()));
    std::fs::write(&beside, text)
        .and_then(|()| std::fs::rename(&beside, file))
        .map_err(|e| format!("cannot write {}: {e}", file.display()))
}

/// The switches of its bare mode that Codex says it ignores.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ignored {
    pub switches: Vec<String>,
    /// Those it only counts: it names three.
    pub unnamed: u64,
}

impl Ignored {
    /// What a `configWarning` says. Codex names the table of a switch whose table it does not know.
    pub fn of(warning: &Value) -> Ignored {
        let text = ["summary", "details"].map(|part| warning[part].as_str().unwrap_or_default());
        let text = text.join("\n");
        if !text.contains("ignor") {
            return Ignored::default();
        }
        let ours = |name: &str| {
            SWITCHES.iter().chain([&CATALOGUE]).any(|switch| {
                let key = switch.split('=').next().unwrap_or_default();
                key.strip_prefix(name)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
            })
        };
        let count = |before: &str| -> Option<u64> {
            let (_, after) = text.split_once(before)?;
            after.split_whitespace().next()?.parse().ok()
        };
        let named = text.matches("` is ignored").count() as u64;
        // "Codex is ignoring 5 unrecognized …", three of them named, "... and 2 more …".
        let unnamed = count("ignoring ").map_or(0, |all| all.saturating_sub(named));
        Ignored {
            switches: text
                .split('`')
                .skip(1)
                .step_by(2)
                .filter(|name| !name.is_empty() && ours(name))
                .map(str::to_owned)
                .collect(),
            unnamed: unnamed.max(count("... and ").unwrap_or(0)),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.switches.is_empty() && self.unnamed == 0
    }

    pub fn add(&mut self, more: Ignored) {
        self.switches.extend(more.switches);
        self.unnamed += more.unnamed;
    }

    fn words(&self) -> String {
        let mut names = self.switches.join(", ");
        if self.unnamed > 0 {
            let and = if names.is_empty() { "" } else { ", and " };
            names.push_str(&format!("{and}{} more it does not name", self.unnamed));
        }
        format!("Codex ignores these switches of its bare mode, which it does not know: {names}")
    }

    /// Why no session opens: without its catalogue Codex offers tools of its own, and what it does
    /// not name may be the catalogue.
    pub fn refusal(&self) -> Option<String> {
        let why = if self.switches.iter().any(|switch| switch == CATALOGUE) {
            format!("without `{CATALOGUE}` it offers the model tools of its own")
        } else if self.unnamed > 0 {
            "what it does not name may be what keeps its own tools from the model".to_owned()
        } else {
            return None;
        };
        Some(format!(
            "{}; {why}, so its sessions are refused",
            self.words()
        ))
    }
}

fn ignored_file(paths: &Paths) -> PathBuf {
    folder(paths).join("ignored-switches.json")
}

/// Keeps the switches `program` said it ignores, for `flottille doctor`, and says them in the log.
pub fn keep_ignored(paths: &Paths, program: &Path, ignored: &Ignored) {
    let file = ignored_file(paths);
    if ignored.is_empty() {
        let _ = std::fs::remove_file(file);
        return;
    }
    let said = ignored.refusal().unwrap_or_else(|| ignored.words());
    eprintln!("flottille: {said}");
    let kept = json!({"program": crate::codex_catalogue::identity(program), "said": said});
    if let Err(error) = replace(&file, &kept.to_string()) {
        eprintln!("flottille: {error}");
    }
}

/// The warning of the switches the program behind `on_path` ignored at its last start.
pub fn ignored_warning(paths: &Paths, on_path: &Path) -> Option<String> {
    let program = crate::codex_program::last(paths, on_path, None)?;
    let kept: Value =
        serde_json::from_str(&std::fs::read_to_string(ignored_file(paths)).ok()?).ok()?;
    (kept["program"] == crate::codex_catalogue::identity(&program))
        .then(|| kept["said"].as_str().map(str::to_owned))?
}

/// Takes what `withheld` names out of a command's environment.
pub fn withhold(command: &mut std::process::Command) {
    for (name, _) in std::env::vars_os() {
        if name.to_str().is_some_and(withheld) {
            command.env_remove(name);
        }
    }
}

/// `program` as an agent's, but with none of the user's sign-ins: not their variable, nor their
/// keyring, and `home` for its `CODEX_HOME`.
pub fn signed_out(paths: &Paths, program: &Path, home: &Path) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    withhold(&mut command);
    for name in SIGN_IN {
        command.env_remove(name);
    }
    command
        .env("DBUS_SESSION_BUS_ADDRESS", "disabled:")
        .envs(environment(paths))
        .env("CODEX_HOME", home);
    command
}

/// The variables set on `codex`, on the first account: Flottille's own Codex folder and an empty home, so that none of
/// the user's Codex configuration, skills, plugins or shell files is read, no Git configuration
/// of theirs, and no remote control.
pub fn environment(paths: &Paths) -> Vec<(String, String)> {
    let root = folder(paths);
    let path = |sub: &str| root.join(sub).to_string_lossy().into_owned();
    vec![
        ("CODEX_HOME".into(), path("codex")),
        ("HOME".into(), path("home")),
        ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
        ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
        (
            "CODEX_INTERNAL_APP_SERVER_REMOTE_CONTROL_DISABLED".into(),
            "1".into(),
        ),
    ]
}

/// Flottille's MCP server as the thread's configuration names it, with the agent's tools only
/// (`tools`, as Codex names them) and its header, which goes through Codex's input, never its
/// command line: every call approved by Codex, the gate being Flottille's; listed upfront, not
/// searched for nor called from code.
pub fn server(url: &str, headers: &Value, tools: &[String]) -> Value {
    let tools: Vec<&str> = tools
        .iter()
        .filter_map(|tool| tool.strip_prefix(PROVIDER.tool_prefix))
        .collect();
    json!({MCP_SERVER: {
        "url": url,
        "http_headers": headers,
        "enabled_tools": tools,
        "required": true,
        "default_tools_approval_mode": "approve",
        "omit_tools_from": ["deferred", "code_mode"],
        "tool_timeout_sec": TOOL_WAIT_SEC,
    }})
}

/// The parameters of `thread/start` (and of `thread/resume`, with the thread's id): no
/// environment, so no command, file or image tool; the agent's instructions in place of
/// Codex's own; Flottille's server the only one.
pub fn thread(cwd: &str, instructions: &str, server: Value) -> Value {
    json!({
        "cwd": cwd,
        "approvalPolicy": "never",
        "sandbox": "read-only",
        "baseInstructions": instructions,
        "environments": [],
        "config": {"mcp_servers": server},
    })
}

/// The sign-ins whose workspace settings Codex loads from the cloud before Flottille's, which
/// nothing turns off (`cloud-config/src/service.rs:52-60`): a business, education or enterprise
/// ChatGPT plan. Personal plans and API keys are taken; a plan Flottille does not know is not.
pub fn refused_account(account: &Value) -> Option<String> {
    const PERSONAL: [&str; 6] = ["free", "go", "plus", "pro", "prolite", "promax"];
    if account["type"] != "chatgpt" {
        return None;
    }
    let plan = account["planType"].as_str().unwrap_or("unknown");
    (!PERSONAL.contains(&plan)).then(|| {
        format!(
            "Codex is signed in to a ChatGPT {plan} plan, whose workspace settings Codex loads \
             before Flottille's and nothing turns off: sign Codex in with a personal plan or an \
             API key to run its agents under Flottille"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> Paths {
        Paths {
            runtime: "/run/user/1000/flottille".into(),
            state: "/home/u/.local/state/flottille".into(),
            config: "/home/u/.config/flottille".into(),
            data: "/home/u/.local/share/flottille".into(),
        }
    }

    #[test]
    fn codex_s_bare_configuration_environment_and_thread_are_exactly_these() {
        assert_eq!(ARGUMENTS, ["app-server", "--listen", "stdio://"]);
        let text = configuration(Some(Path::new("/data/a \"b\"/models.json")), &[]);
        let read: toml_edit::DocumentMut = text.parse().unwrap();
        assert_eq!(
            read["model_catalog_json"].as_str(),
            Some("/data/a \"b\"/models.json")
        );
        assert_eq!(read["features"]["shell_tool"].as_bool(), Some(false));
        let lines: Vec<&str> = text.lines().skip(1).collect();
        assert_eq!(configuration(None, &[]).lines().count(), lines.len());
        // The features turned off come with its own switches.
        let off = configuration(None, &["a_new_one".into()]);
        let off: toml_edit::DocumentMut = off.parse().unwrap();
        assert_eq!(off["features"]["a_new_one"].as_bool(), Some(false));
        assert_eq!(off["features"]["shell_tool"].as_bool(), Some(false));
        assert!(sets_feature("shell_tool") && !sets_feature("shell") && !sets_feature("a_new_one"));
        assert_eq!(
            lines[..lines.len() - 1],
            [
                "approval_policy=\"never\"",
                "sandbox_mode=\"read-only\"",
                "web_search=\"disabled\"",
                "project_doc_max_bytes=0",
                "allow_login_shell=false",
                "include_permissions_instructions=false",
                "include_apps_instructions=false",
                "analytics.enabled=false",
                "feedback.enabled=false",
                "agents.enabled=false",
                "tools.experimental_request_user_input.enabled=false",
                "skills.include_instructions=false",
                "skills.bundled.enabled=false",
                "features.shell_tool=false",
                "features.shell_snapshot=false",
                "features.view_image=false",
                "features.image_generation=false",
                "features.goals=false",
                "features.apps=false",
                "features.plugins=false",
                "features.remote_plugin=false",
                "features.tool_suggest=false",
                "features.sleep_tool=false",
                "features.memories=false",
                "features.hooks=false",
                "features.skill_mcp_dependency_install=false",
                "features.skip_host_skill_discovery=true",
                "features.stable_environment_tools=false",
                "features.code_mode=false",
                "features.code_mode_only=false",
                "features.multi_agent=false",
                "features.multi_agent_v2=false",
            ]
        );

        let data = "/home/u/.local/share/flottille/agents/codex";
        assert_eq!(
            environment(&paths()),
            [
                ("CODEX_HOME", format!("{data}/codex")),
                ("HOME", format!("{data}/home")),
                ("GIT_CONFIG_GLOBAL", "/dev/null".into()),
                ("GIT_CONFIG_NOSYSTEM", "1".into()),
                (
                    "CODEX_INTERNAL_APP_SERVER_REMOTE_CONTROL_DISABLED",
                    "1".into()
                ),
            ]
            .map(|(name, value)| (name.to_owned(), value))
        );

        let tools = [
            "mcp__flottille__fs_read".to_owned(),
            "mcp__flottille__report".to_owned(),
        ];
        let server = server(
            "http://127.0.0.1:4100/mcp",
            &json!({"Authorization": "Bearer t"}),
            &tools,
        );
        assert_eq!(
            thread("/w/app", "Be brief.", server),
            json!({
                "cwd": "/w/app",
                "approvalPolicy": "never",
                "sandbox": "read-only",
                "baseInstructions": "Be brief.",
                "environments": [],
                "config": {"mcp_servers": {"flottille": {
                    "url": "http://127.0.0.1:4100/mcp",
                    "http_headers": {"Authorization": "Bearer t"},
                    "enabled_tools": ["fs_read", "report"],
                    "required": true,
                    "default_tools_approval_mode": "approve",
                    "omit_tools_from": ["deferred", "code_mode"],
                    "tool_timeout_sec": 600,
                }}},
            })
        );
    }

    #[test]
    fn the_switches_codex_ignores_are_read_from_its_warning() {
        // As Codex 0.179.0 says it: three are named, the others counted.
        let warning = |all: u64, names: &[&str], more: &str| {
            let lines: String = names
                .iter()
                .map(|name| format!("\n  user (/d/config.toml): `{name}` is ignored."))
                .collect();
            json!({"details": null, "summary": format!("Codex is ignoring {all} unrecognized \
                configuration settings. Check for typos or deprecated settings.{lines}{more}")})
        };
        let table = "tools.experimental_request_user_input";
        let three = Ignored::of(&warning(3, &["features.goals", table, "feat"], ""));
        assert_eq!(three.switches, ["features.goals", table]);
        assert_eq!(three.unnamed, 0);
        assert_eq!(three.refusal(), None);

        let names = ["features.goals", "features.apps", "features.hooks"];
        let five = Ignored::of(&warning(5, &names, "\n  ... and 2 more ignored settings."));
        assert_eq!((five.switches.len(), five.unnamed), (3, 2));
        let why = five.refusal().unwrap();
        assert!(why.contains("and 2 more it does not name"), "{why}");

        let catalogue = Ignored::of(&warning(1, &["model_catalog_json"], ""));
        assert!(catalogue.refusal().unwrap().contains("model_catalog_json"));

        let other = json!({"summary": "`features.goals` is deprecated.", "details": null});
        assert!(Ignored::of(&other).is_empty());
    }

    #[test]
    fn each_account_has_its_folders_and_the_first_one_keeps_todays() {
        let paths = paths();
        let data = PathBuf::from("/home/u/.local/share/flottille/agents/codex");
        let first = Folders::first(&paths);
        assert_eq!(first.home(), data.join("codex"));
        assert_eq!(first.environment(), environment(&paths));
        let work = Folders::of(&paths, Some(Path::new("/home/u/.codex-work")));
        let home = Folders::of(&paths, Some(Path::new("/home/u/.codex-home")));
        assert!(work.own().starts_with(data.join("accounts")));
        assert_ne!(work.own(), home.own());
        // The same but for its `CODEX_HOME`.
        let differ: Vec<(String, String)> = work
            .environment()
            .into_iter()
            .filter(|variable| !environment(&paths).contains(variable))
            .collect();
        let its = work.home().to_string_lossy().into_owned();
        assert_eq!(differ, [("CODEX_HOME".to_owned(), its)]);
    }

    #[test]
    fn the_instructions_go_whole_with_the_tools() {
        let meta = session_meta(
            &format!("shared\n\n{BOUNDARY}\n\nthe project"),
            &["mcp__flottille__report".to_owned()],
        );
        assert_eq!(
            meta,
            json!({"codex": {"instructions": "shared\n\n---\n\nthe project",
                "tools": ["mcp__flottille__report"]}})
        );
    }

    #[test]
    fn codex_gets_its_sign_in_and_the_network_and_not_the_user_s_codex_settings_or_secrets() {
        for (name, gone) in [
            ("CODEX_ACCESS_TOKEN", false),
            ("CODEX_HOME", true),
            ("CODEX_API_KEY", true),
            ("CODEX_SQLITE_HOME", true),
            ("CODEX_CONNECTORS_TOKEN", true),
            ("OPENAI_API_KEY", true),
            ("OPENAI_BASE_URL", true),
            ("AWS_ACCESS_KEY_ID", true),
            ("AWS_BEARER_TOKEN_BEDROCK", true),
            ("OTEL_EXPORTER_OTLP_HEADERS", true),
            ("GH_TOKEN", true),
            ("ANTHROPIC_API_KEY", true),
            ("DB_PASSWORD", true),
            ("HTTPS_PROXY", false),
            ("SSL_CERT_FILE", false),
            ("CODEX_CA_CERTIFICATE", false),
            ("PATH", false),
            ("HOME", false),
            ("LANG", false),
        ] {
            assert_eq!(withheld(name), gone, "{name}");
        }
    }

    #[test]
    fn the_login_is_linked_never_read_and_a_login_made_there_stays() {
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("auth.json");
        let login = dir.path().join("user/auth.json");

        link_login(&link, &login).unwrap();
        assert_eq!(std::fs::read_link(&link).unwrap(), login);
        link_login(&link, &login).unwrap();
        let other = dir.path().join("other/auth.json");
        link_login(&link, &other).unwrap();
        assert_eq!(std::fs::read_link(&link).unwrap(), other);

        std::fs::remove_file(&link).unwrap();
        std::fs::write(&link, "made here").unwrap();
        link_login(&link, &login).unwrap();
        assert_eq!(std::fs::read_to_string(&link).unwrap(), "made here");
    }

    #[test]
    fn two_starts_at_once_link_the_login_of_a_new_account() {
        let dir = tempfile::tempdir().unwrap();
        let login = dir.path().join("user/auth.json");
        for round in 0..100 {
            let link = dir.path().join(format!("auth-{round}.json"));
            let together = std::sync::Barrier::new(2);
            std::thread::scope(|scope| {
                let start = || {
                    together.wait();
                    link_login(&link, &login)
                };
                let other = scope.spawn(start);
                start().unwrap();
                other.join().unwrap().unwrap();
            });
            assert_eq!(std::fs::read_link(&link).unwrap(), login);
        }
    }

    /// Two real Codexes that refresh at once stay signed in because they read one file
    /// (`docs/agents.md`, "Bare mode for Codex"): the one refused finds there what the other wrote.
    /// Codex replaces the file the link names, by a rename, as here.
    #[test]
    fn two_codexes_refresh_one_login_without_signing_out() {
        let dir = tempfile::tempdir().unwrap();
        let login = dir.path().join("user/auth.json");
        let ours = dir.path().join("ours.json");
        let catalogue = dir.path().join("catalogue.json");
        std::fs::create_dir(dir.path().join("user")).unwrap();
        std::fs::write(&login, "invented 0").unwrap();
        let link = || {
            link_login(&ours, &login).unwrap();
            link_login(&catalogue, &ours).unwrap();
        };
        link();

        // The user's Codex refreshes, then Flottille's, then the one that reads the catalogue.
        for (round, home) in [&login, &ours, &catalogue].into_iter().enumerate() {
            let refreshed = format!("invented {}", round + 1);
            let new = dir.path().join("user/.auth-new");
            std::fs::write(&new, &refreshed).unwrap();
            std::fs::rename(&new, std::fs::canonicalize(home).unwrap()).unwrap();
            link();
            for reader in [&login, &ours, &catalogue] {
                assert_eq!(std::fs::read_to_string(reader).unwrap(), refreshed);
            }
        }
    }

    #[test]
    fn machine_settings_of_codex_s_make_it_unready() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("codex");
        assert_eq!(machine_settings(&folder), None);
        std::fs::create_dir(&folder).unwrap();
        let why = machine_settings(&folder).unwrap();
        assert!(why.starts_with("is not ready: "), "{why}");
        assert!(why.contains("nothing turns off"), "{why}");
    }

    #[test]
    fn a_workspace_plan_s_sign_in_is_refused_and_a_personal_one_or_a_key_is_taken() {
        for plan in ["free", "go", "plus", "pro", "prolite", "promax"] {
            let account = json!({"type": "chatgpt", "email": null, "planType": plan});
            assert_eq!(refused_account(&account), None, "{plan}");
        }
        for plan in [
            "team",
            "business",
            "enterprise",
            "edu",
            "ent26",
            "unknown",
            "new_one",
        ] {
            let account = json!({"type": "chatgpt", "email": null, "planType": plan});
            let why = refused_account(&account).unwrap();
            assert!(why.contains(&format!("ChatGPT {plan} plan")), "{why}");
        }
        assert_eq!(refused_account(&json!({"type": "apiKey"})), None);
    }
}
