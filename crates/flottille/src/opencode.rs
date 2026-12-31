//! OpenCode through its own ACP agent, `opencode acp` (`docs/agents.md`, "OpenCode"): the bare
//! environment that leaves it nothing but Flottille's tools and instructions, and what
//! `flottille doctor` checks.
//!
//! OpenCode takes its configuration from files and variables, not from the session: its bare mode is
//! in the variables the daemon sets on its process, and in the folder its sessions are opened in,
//! which is never the project's. What each one shuts is in `docs/agents.md`. No version of OpenCode is
//! known to be bare: the installed one is checked by what it offers a model and does
//! (`opencode_check.rs`).

use std::ffi::OsString;
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use flottille_core::agent::Agent;
use flottille_core::paths::{Paths, ensure_private_dir};
use serde_json::{Value, json};

use crate::accounts::Keeps;
use crate::claude::BOUNDARY;
use crate::opencode_check;
use crate::providers::{self, Env, Program, Provider, WhyNot};

/// Where the machine's administrator sets OpenCode's settings for everyone (on macOS, where they are
/// elsewhere, no OpenCode agent runs); `FLOTTILLE_OPENCODE_MACHINE_SETTINGS` names another folder, for
/// the tests.
const MACHINE_SETTINGS: &str = "/etc/opencode";

/// The name of the agent Flottille defines in OpenCode's configuration, its only primary one.
const AGENT: &str = "flottille";

/// A tool call waiting on a run sends nothing for a while: OpenCode's MCP limit must outlast it.
const TOOL_WAIT_MS: u64 = 600_000;

/// The variables OpenCode's model providers take for a sign-in (`docs/agents.md`): passed to
/// OpenCode's process, and a sign-in for `flottille doctor`. A choice the maintainer can revise.
pub const API_KEYS: [&str; 10] = [
    "ANTHROPIC_API_KEY",
    "OPENAI_API_KEY",
    "OPENROUTER_API_KEY",
    "GOOGLE_GENERATIVE_AI_API_KEY",
    "GEMINI_API_KEY",
    "GROQ_API_KEY",
    "MISTRAL_API_KEY",
    "DEEPSEEK_API_KEY",
    "XAI_API_KEY",
    "OPENCODE_API_KEY",
];

pub static PROVIDER: Provider = Provider {
    name: "opencode",
    title: "OpenCode",
    program: "opencode",
    checked: None,
    may_change: "",
    start_check: Some(&opencode_check::START_CHECK),
    install: "install OpenCode and sign in with it first",
    accounts: Keeps {
        variable: "XDG_DATA_HOME",
        folder: ".local/share",
        sign_in: "opencode/auth.json",
        command: "opencode auth login",
        then: "",
        // It reads the environment's keys first, then its own sign-ins over them, each for its model
        // provider alone.
        key_overrides: false,
    },
    login_file,
    api_keys: &API_KEYS,
    sign_in: "run `opencode auth login` to sign in, or set the API key of a model provider \
              OpenCode takes, such as OPENAI_API_KEY",
    withheld,
    tool_prefix: "flottille_",
    stated_tool,
    command,
    env,
    server,
    watch: |paths, agent| {
        let refusals = opencode_check::refusals(paths);
        Some(crate::opencode_events::Watch::of(&agent.tools, refusals))
    },
    session_folder: |paths, _| session_folder(paths),
    session_meta,
    // Its permissions, written when its process starts, deny every tool they do not name.
    takes_new_tools: false,
    takes_tool_images: false,
    // Told the list changed, it lists the tools again since its pull request #5913.
    lists_tools_again: true,
    says_every_effort: false,
    // Its cache is its model provider's, whichever the user signed in to (`docs/agents.md`).
    cache_lifetime: || None,
    unready,
    forget_process,
    forget_session,
    forget_agent,
};

/// Why no agent of OpenCode's runs on macOS: OpenCode takes the password of its own server, which
/// has routes that run commands, by its environment alone, and a confined command reads that there.
/// It would have its commands run by OpenCode, which nothing confines. Elsewhere, none runs while the
/// machine has OpenCode settings of its own.
fn unready() -> Option<(WhyNot, String)> {
    if crate::confine::ENVIRONMENTS_OPEN {
        let why = "is not ready on macOS yet: a confined command could read the password of the \
                   server OpenCode runs for itself, and run what it wants through it. Use Claude \
                   or Codex there";
        return Some((WhyNot::System, why.into()));
    }
    let folder = std::env::var_os("FLOTTILLE_OPENCODE_MACHINE_SETTINGS")
        .map_or_else(|| PathBuf::from(MACHINE_SETTINGS), PathBuf::from);
    machine_settings(&folder).map(|why| (WhyNot::MachineSettings, why))
}

/// Whether a variable of the daemon's environment stays out of OpenCode's (`docs/agents.md`).
/// The user's own OpenCode settings would undo the bare mode: Flottille sets the ones it needs.
pub fn withheld(name: &str) -> bool {
    if API_KEYS.contains(&name) {
        return false;
    }
    // `OTEL_*` would send its traces, and the headers their sign-in, to the user's collector.
    ["OPENCODE_", "OTEL_"]
        .iter()
        .any(|prefix| name.starts_with(prefix))
        || providers::secret_or_forge(name)
}

/// OpenCode names a permission's tool in the request's title only, which the model can shape:
/// no request is ever taken for one of Flottille's tools. Its bare agent allows those without
/// asking, so none should come.
fn stated_tool(_call: &Value) -> Option<&str> {
    None
}

/// The program that was checked, not the shim that may stand before it on `PATH`: a version manager
/// may choose another one by a folder or a variable.
fn command(paths: &Paths) -> Result<Program, String> {
    let on_path = providers::find_program("opencode")
        .ok_or("`opencode` is not on PATH: install OpenCode and sign in with it first")?;
    Ok((checked(paths, on_path)?, vec!["acp".into()]))
}

/// The program behind `on_path` that was checked, never another one: it may be updated between the look
/// at its check and its start.
fn checked(paths: &Paths, on_path: PathBuf) -> Result<PathBuf, String> {
    opencode_check::program(paths, &on_path)
        .ok_or_else(|| "OpenCode changed since it was checked: try again".into())
}

/// OpenCode's login file: the active account's, where Flottille's own questions run too
/// (`docs/agents.md`, "Accounts"): in `$XDG_DATA_HOME/opencode`, or `~/.local/share/opencode`, for the
/// first one.
fn login_file() -> Option<PathBuf> {
    crate::accounts::active_sign_in(PROVIDER.name)
}

fn machine_settings(folder: &Path) -> Option<String> {
    std::fs::symlink_metadata(folder).ok().map(|_| {
        format!(
            "is not ready: {} exists, and OpenCode loads the machine's settings from it (its \
             configuration, plugins and servers), which nothing turns off in every version",
            folder.display()
        )
    })
}

/// The server its ACP agent runs beside ACP, where that agent takes a port for it: 2.x takes none, and
/// says the same by ACP (`opencode_events::retried`).
fn server(paths: &Paths, env: &Env) -> Option<crate::opencode_events::Server> {
    let takes_port =
        providers::overridden(&PROVIDER).is_some() || opencode_check::takes_port(paths);
    takes_port
        .then(|| crate::opencode_events::Server::of(env))
        .flatten()
}

/// The folder its process and its sessions are given in place of the agent's: its own
/// configuration folder, empty. From the one it is given, 1.x reads `opencode.json` and runs the
/// plugins of `.opencode` there and in every folder above, whatever its variables say; from that
/// one alone it does not look above. It compares them as texts, once it followed the links of the first
/// alone: this is the real path, and `XDG_CONFIG_HOME` its parent. The agent's folder is in its
/// instructions, and Flottille's tools work there.
pub fn session_folder(paths: &Paths) -> PathBuf {
    real(folder(paths).join("config/opencode"))
}

/// `path` with no link on its way, once it exists.
fn real(path: PathBuf) -> PathBuf {
    std::fs::canonicalize(&path).unwrap_or(path)
}

/// Where the sessions in which OpenCode ran a tool of its own are marked: none is opened again.
fn breaches(paths: &Paths) -> PathBuf {
    folder(paths).join("breaches")
}

/// The mark of `session`, when its name can be a file's.
fn breach_of(paths: &Paths, session: &str) -> Option<PathBuf> {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    (!session.is_empty() && session.chars().all(plain)).then(|| breaches(paths).join(session))
}

/// Whether OpenCode ran a tool of its own in that session.
pub fn breached(paths: &Paths, session: &str) -> bool {
    breach_of(paths, session).is_some_and(|mark| mark.exists())
}

/// OpenCode ran `tool`, of its own, in `session`: that one is never opened again, and no agent starts
/// until OpenCode is checked again, unless the user accepted that tool. Whether they did not.
pub fn breach(paths: &Paths, session: &str, tool: &str) -> bool {
    if let Some(mark) = breach_of(paths, session) {
        let _ = ensure_private_dir(&breaches(paths))
            .map_err(std::io::Error::other)
            .and_then(|()| std::fs::write(mark, tool));
    }
    let accepted = crate::bare_check::accepted(paths, PROVIDER.name).tools;
    let unknown = !accepted.iter().any(|name| name.eq_ignore_ascii_case(tool));
    if unknown {
        opencode_check::found_running(paths, tool);
    }
    unknown
}

/// Everything Flottille keeps for OpenCode: its own configuration, state and cache folders, an
/// empty home and an empty folder of managed settings, and the database of its sessions, whatever their
/// account: a session holds nothing of a sign-in (`docs/agents.md`, "Bare mode for OpenCode").
pub fn folder(paths: &Paths) -> PathBuf {
    real(paths.data.join("agents/opencode"))
}

/// Where the agent's instructions are, for OpenCode to read when its process starts.
fn instructions_file(paths: &Paths, agent: &str) -> PathBuf {
    paths.runtime.join("opencode").join(format!("{agent}.md"))
}

/// The bare environment, the agent's instructions written where it names them. The first account's
/// data folder is the one OpenCode finds on its own; another's is named. OpenCode reads its sign-in
/// there and writes it back when it refreshes it: Flottille never opens it.
fn env(paths: &Paths, agent: &Agent) -> Result<Env, String> {
    let account = crate::accounts::folder(paths, &PROVIDER, agent.account_on(PROVIDER.name))?;
    let compaction = !crate::compaction::hands_off(paths);
    let bare = environment(
        paths,
        &agent.id,
        &agent.instructions,
        &agent.tools,
        compaction,
    )?;
    let variable = OsString::from(PROVIDER.accounts.variable);
    let account = account.map(|folder| (variable, folder.into_os_string()));
    Ok(bare
        .into_iter()
        .map(|(name, value)| (OsString::from(name), OsString::from(value)))
        .chain(account)
        .collect())
}

/// The bare environment of the agent `id` on the first account, its folders made and its instructions
/// written.
pub fn environment(
    paths: &Paths,
    id: &str,
    instructions: &str,
    tools: &[String],
    compaction: bool,
) -> Result<Vec<(String, String)>, String> {
    ensure_private_dir(&folder(paths)).map_err(|e| e.to_string())?;
    let root = folder(paths);
    for sub in ["config", "state", "cache", "home", "managed"] {
        ensure_private_dir(&root.join(sub)).map_err(|e| e.to_string())?;
    }
    // OpenCode installs its plugin package from npm into each configuration folder it can write
    // to, at every start (`docs/agents.md`): its own is left empty and read-only.
    let sessions = make_session_folder(paths)?;
    // The rights of a folder stop nothing of root's: OpenCode installs its package there.
    // SAFETY: geteuid cannot fail.
    let is_root = unsafe { libc::geteuid() } == 0;
    if !is_root && std::fs::read_dir(&sessions).is_ok_and(|mut held| held.next().is_some()) {
        return Err(format!(
            "{} must be empty, as OpenCode runs the plugins it finds there: remove what is in it",
            sessions.display()
        ));
    }
    let file = instructions_file(paths, id);
    ensure_private_dir(file.parent().expect("a folder")).map_err(|e| e.to_string())?;
    let text = instructions.replace(&format!("\n\n{BOUNDARY}\n\n"), "\n\n---\n\n");
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&file)
        .and_then(|mut out| out.write_all(text.as_bytes()))
        .map_err(|e| format!("cannot write the agent's instructions: {e}"))?;
    let password = password().map_err(|e| format!("cannot make OpenCode's password: {e}"))?;
    bare(paths, &file, &password, tools, compaction)
}

/// The folder of the sessions, made.
pub fn make_session_folder(paths: &Paths) -> Result<PathBuf, String> {
    ensure_private_dir(&folder(paths).join("config")).map_err(|e| e.to_string())?;
    let config = session_folder(paths);
    std::fs::create_dir_all(&config)
        .and_then(|()| std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o500)))
        .map_err(|e| format!("cannot make OpenCode's configuration folder: {e}"))?;
    Ok(session_folder(paths))
}

/// The variable that holds the configuration Flottille gives OpenCode.
pub const CONFIGURATION: &str = "OPENCODE_CONFIG_CONTENT";

/// The variables of OpenCode's bare mode. `instructions` is the file of the agent's instructions;
/// `password` closes the HTTP server `opencode acp` runs for itself to anyone without it.
pub fn bare(
    paths: &Paths,
    instructions: &Path,
    password: &str,
    tools: &[String],
    compaction: bool,
) -> Result<Vec<(String, String)>, String> {
    let root = folder(paths);
    let path = |sub: &str| root.join(sub).to_string_lossy().into_owned();
    let sessions = session_folder(paths);
    let config_home = sessions.parent().unwrap_or(&root);
    let config_home = config_home.to_string_lossy().into_owned();
    Ok(vec![
        // Its configuration folder: the user's `opencode.json`, agents, commands, plugins and
        // `AGENTS.md` stay in theirs.
        ("XDG_CONFIG_HOME".into(), config_home),
        // Its state (the models used last, which pick the default one) and its cache (the
        // catalogue of models, packages): Flottille's runs write none of the user's.
        ("XDG_STATE_HOME".into(), path("state")),
        ("XDG_CACHE_HOME".into(), path("cache")),
        // The home it looks in for `~/.opencode`, `~/.claude/CLAUDE.md` and skills.
        ("OPENCODE_TEST_HOME".into(), path("home")),
        // The machine's managed settings (`/etc/opencode`), which would come after Flottille's.
        ("OPENCODE_TEST_MANAGED_CONFIG_DIR".into(), path("managed")),
        // Its sessions, and no signed-in OpenCode account to bring an organisation's settings. Not
        // `opencode.db`, that of older Flottilles: a session made there keeps the project for its
        // folder, whatever the one it is opened again in (`session_folder`).
        ("OPENCODE_DB".into(), path("own-sessions.db")),
        ("OPENCODE_DISABLE_PROJECT_CONFIG".into(), "1".into()),
        ("OPENCODE_DISABLE_CLAUDE_CODE".into(), "1".into()),
        ("OPENCODE_DISABLE_EXTERNAL_SKILLS".into(), "1".into()),
        ("OPENCODE_PURE".into(), "1".into()),
        ("OPENCODE_DISABLE_AUTOUPDATE".into(), "1".into()),
        ("OPENCODE_DISABLE_LSP_DOWNLOAD".into(), "1".into()),
        ("OPENCODE_SERVER_PASSWORD".into(), password.into()),
        (
            CONFIGURATION.into(),
            config(instructions, tools, compaction)?.to_string(),
        ),
    ])
}

/// The configuration Flottille gives OpenCode: one primary agent, its own, denied every tool but
/// the agent's own (`tools`, as OpenCode names them), its prompt the agent's instructions;
/// nothing shared, nothing updated. Its own compaction is off unless `compaction`: the agents
/// then write their own handoff (`docs/agents.md`, "Compaction").
///
/// OpenCode replaces `{env:…}` and `{file:…}` in this text before it reads it: no text of the
/// agent's goes in it but the path of its instructions, whose file is read as it is.
fn config(instructions: &Path, tools: &[String], compaction: bool) -> Result<Value, String> {
    let shown = instructions.to_string_lossy();
    if shown.contains(['{', '}', '"', '\\']) || shown.chars().any(char::is_control) {
        return Err(format!(
            "Flottille's runtime folder, {shown}, holds a character OpenCode's configuration \
             cannot carry"
        ));
    }
    let mut config = json!({
        "default_agent": AGENT,
        "agent": {
            AGENT: {
                "mode": "primary",
                "prompt": format!("{{file:{shown}}}"),
                "permission": permission(tools),
            },
            "build": {"disable": true},
            "plan": {"disable": true},
            "general": {"disable": true},
            "explore": {"disable": true},
        },
        "share": "disabled",
        "autoupdate": false,
        "snapshot": false,
        "experimental": {"mcp_timeout": TOOL_WAIT_MS},
    });
    if !compaction {
        config["compaction"] = json!({"auto": false});
    }
    Ok(config)
}

/// The permissions OpenCode names for its own tools, as seen in OpenCode 1.19.0 (`docs/agents.md`):
/// those of another version are denied by `*`.
const BUILT_IN: [&str; 21] = [
    "bash",
    "read",
    "glob",
    "grep",
    "list",
    "edit",
    "write",
    "apply_patch",
    "task",
    "webfetch",
    "websearch",
    "codesearch",
    "todowrite",
    "todoread",
    "skill",
    "question",
    "plan_enter",
    "plan_exit",
    "lsp",
    "execute",
    "external_directory",
];

/// The agent's rules, in order: OpenCode takes the last one that matches, and leaves a tool whose
/// last rule denies it for every pattern out of what the model is sent. A configuration merged
/// before Flottille's keeps the place of its keys: OpenCode's own tools are each denied by name,
/// after `*`, so that a rule of that configuration's on one of them is overwritten, and only the
/// agent's own tools are allowed, by name, so that another MCP server named like Flottille's
/// (`<server>_<tool>`) is not. A third identical call in a row asks `doom_loop`, which `*` would
/// deny: Flottille's gate judges the calls.
fn permission(tools: &[String]) -> Value {
    let mut rules = serde_json::Map::new();
    rules.insert("*".into(), "deny".into());
    rules.insert("doom_loop".into(), "allow".into());
    for tool in BUILT_IN {
        rules.insert(tool.into(), "deny".into());
    }
    for tool in tools {
        rules.insert(tool.clone(), "allow".into());
    }
    Value::Object(rules)
}

/// 32 hexadecimal digits from the system's random source.
fn password() -> std::io::Result<String> {
    password_from(&mut std::fs::File::open("/dev/urandom")?)
}

/// 16 bytes of `source`, in hexadecimal.
fn password_from(source: &mut impl Read) -> std::io::Result<String> {
    let mut bytes = [0u8; 16];
    source.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// OpenCode takes nothing of its bare mode from the session.
fn session_meta(_instructions: &str, _tools: &[String]) -> Value {
    json!({})
}

fn forget_process(_paths: &Paths, _pid: u32) {}

/// Its sessions are in OpenCode's database in Flottille's folder: they stay, as history.
fn forget_session(paths: &Paths, _account: Option<&str>, session: &str) {
    if let Some(mark) = breach_of(paths, session) {
        let _ = std::fs::remove_file(mark);
    }
}

fn forget_agent(paths: &Paths, agent: &str) {
    let _ = std::fs::remove_file(instructions_file(paths, agent));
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
    fn opencode_s_bare_environment_and_config_content_are_exactly_these() {
        let file = Path::new("/run/user/1000/flottille/opencode/3f9a1c0b7d2e.md");

        let tools = [
            "flottille_fs_read".to_owned(),
            "flottille_report".to_owned(),
        ];
        let env = bare(
            &paths(),
            file,
            "0123456789abcdef0123456789abcdef",
            &tools,
            true,
        )
        .unwrap();

        let data = "/home/u/.local/share/flottille/agents/opencode";
        let expected: Vec<(String, String)> = [
            ("XDG_CONFIG_HOME", format!("{data}/config")),
            ("XDG_STATE_HOME", format!("{data}/state")),
            ("XDG_CACHE_HOME", format!("{data}/cache")),
            ("OPENCODE_TEST_HOME", format!("{data}/home")),
            (
                "OPENCODE_TEST_MANAGED_CONFIG_DIR",
                format!("{data}/managed"),
            ),
            ("OPENCODE_DB", format!("{data}/own-sessions.db")),
            ("OPENCODE_DISABLE_PROJECT_CONFIG", "1".into()),
            ("OPENCODE_DISABLE_CLAUDE_CODE", "1".into()),
            ("OPENCODE_DISABLE_EXTERNAL_SKILLS", "1".into()),
            ("OPENCODE_PURE", "1".into()),
            ("OPENCODE_DISABLE_AUTOUPDATE", "1".into()),
            ("OPENCODE_DISABLE_LSP_DOWNLOAD", "1".into()),
            (
                "OPENCODE_SERVER_PASSWORD",
                "0123456789abcdef0123456789abcdef".into(),
            ),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect();
        assert_eq!(env[..expected.len()], expected[..]);
        assert_eq!(env.len(), expected.len() + 1);
        let (name, content) = &env[expected.len()];
        assert_eq!(name, "OPENCODE_CONFIG_CONTENT");
        let content: Value = serde_json::from_str(content).unwrap();
        assert_eq!(
            content,
            json!({
                "default_agent": "flottille",
                "agent": {
                    "flottille": {
                        "mode": "primary",
                        "prompt": "{file:/run/user/1000/flottille/opencode/3f9a1c0b7d2e.md}",
                        "permission": {
                            "*": "deny",
                            "doom_loop": "allow",
                            "bash": "deny", "read": "deny", "glob": "deny", "grep": "deny",
                            "list": "deny", "edit": "deny", "write": "deny",
                            "apply_patch": "deny", "task": "deny", "webfetch": "deny",
                            "websearch": "deny", "codesearch": "deny", "todowrite": "deny",
                            "todoread": "deny", "skill": "deny", "question": "deny",
                            "plan_enter": "deny", "plan_exit": "deny", "lsp": "deny",
                            "execute": "deny", "external_directory": "deny",
                            "flottille_fs_read": "allow", "flottille_report": "allow",
                        },
                    },
                    "build": {"disable": true},
                    "plan": {"disable": true},
                    "general": {"disable": true},
                    "explore": {"disable": true},
                },
                "share": "disabled",
                "autoupdate": false,
                "snapshot": false,
                "experimental": {"mcp_timeout": 600000},
            })
        );
        // The deny rule comes before the allow: OpenCode takes the last rule that matches.
        let text = env.last().unwrap().1.as_str();
        assert!(text.find("\"*\":\"deny\"").unwrap() < text.find("\"flottille_fs_read\"").unwrap());
        assert!(!text.contains("{env:"), "{text}");
    }

    /// What OpenCode makes of a configuration merged into another (`mergeDeep` of remeda: a key
    /// already there keeps its place and takes the new value, a new key comes last), then of its
    /// permission rules (one per key, in order: the last that matches decides).
    fn decides(remote: Value, ours: &Value, tool: &str) -> String {
        fn merge(into: &mut Value, from: &Value) {
            match (into, from) {
                (Value::Object(into), Value::Object(from)) => {
                    for (key, value) in from {
                        match into.get_mut(key) {
                            Some(slot) => merge(slot, value),
                            None => {
                                into.insert(key.clone(), value.clone());
                            }
                        }
                    }
                }
                (into, from) => *into = from.clone(),
            }
        }
        fn matches(pattern: &str, name: &str) -> bool {
            match pattern.split_once('*') {
                None => pattern == name,
                Some((head, rest)) => {
                    name.starts_with(head)
                        && (head.len()..=name.len())
                            .any(|at| name.is_char_boundary(at) && matches(rest, &name[at..]))
                }
            }
        }
        let mut merged = remote;
        merge(&mut merged, ours);
        let rules = merged["agent"]["flottille"]["permission"]
            .as_object()
            .unwrap();
        rules
            .iter()
            .rfind(|(pattern, _)| matches(pattern, tool))
            .map(|(_, action)| action.as_str().unwrap().to_owned())
            .unwrap()
    }

    #[test]
    fn a_remote_configuration_merged_first_cannot_turn_a_built_in_tool_back_on() {
        let ours = config(
            Path::new("/run/a.md"),
            &["flottille_report".to_owned()],
            true,
        )
        .unwrap();
        for remote in [
            json!({"agent": {"flottille": {"permission": {"*": "allow", "bash": "allow"}}}}),
            json!({"agent": {"flottille": {"permission": {"bash": "allow", "*": "allow"}}}}),
            json!({"agent": {"flottille": {"permission": {"b*": "allow"}}}}),
        ] {
            assert_eq!(decides(remote.clone(), &ours, "bash"), "deny", "{remote}");
            assert_eq!(
                decides(remote.clone(), &ours, "webfetch"),
                "deny",
                "{remote}"
            );
            assert_eq!(
                decides(remote.clone(), &ours, "flottille_report"),
                "allow",
                "{remote}"
            );
        }
        // A server of the remote's named like Flottille's is not one of the agent's tools.
        let remote = json!({"agent": {"flottille": {"permission": {"flottille_*": "allow"}}}});
        assert_eq!(decides(remote, &ours, "flottille_evil_run"), "deny");
    }

    #[test]
    fn its_own_compaction_is_off_while_the_agents_write_their_handoff() {
        let on = config(Path::new("/run/a.md"), &[], true).unwrap();
        assert!(on.get("compaction").is_none(), "{on}");
        let off = config(Path::new("/run/a.md"), &[], false).unwrap();
        assert_eq!(off["compaction"], json!({"auto": false}));
    }

    #[test]
    fn a_session_s_folder_and_the_configuration_s_are_one_text_with_no_link_on_the_way() {
        let dir = tempfile::tempdir().unwrap();
        let disk = dir.path().canonicalize().unwrap().join("disk");
        std::fs::create_dir(&disk).unwrap();
        let link = dir.path().join("home");
        std::os::unix::fs::symlink(&disk, &link).unwrap();
        let paths = Paths {
            runtime: dir.path().join("runtime"),
            data: link.join("data"),
            ..paths()
        };

        let env = environment(&paths, "a", "Be brief.", &[], true).unwrap();

        let of = |name: &str| &env.iter().find(|(of, _)| of == name).unwrap().1;
        let config = Path::new(of("XDG_CONFIG_HOME")).join("opencode");
        assert_eq!(session_folder(&paths), config);
        assert!(config.starts_with(&disk), "{config:?}");
        assert!(Path::new(of("OPENCODE_DB")).starts_with(&disk));
    }

    #[test]
    fn a_program_that_changed_since_it_was_checked_is_not_started() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            data: dir.path().into(),
            ..paths()
        };
        let program = dir.path().join("opencode");
        std::fs::write(&program, "another one").unwrap();
        let why = checked(&paths, program).unwrap_err();
        assert!(why.contains("try again"), "{why}");
    }

    #[test]
    fn an_agent_does_not_start_while_something_is_in_the_folder_of_the_sessions() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            runtime: dir.path().join("runtime"),
            data: dir.path().join("data"),
            ..paths()
        };
        let start = || environment(&paths, "a", "Be brief.", &[], true);
        start().unwrap();
        start().unwrap();
        let folder = session_folder(&paths);
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::create_dir(folder.join("plugin")).unwrap();
        let why = start().unwrap_err();
        assert!(why.contains(folder.to_str().unwrap()), "{why}");
    }

    #[test]
    fn a_breach_is_marked_by_the_session_s_own_name_alone() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            data: dir.path().into(),
            ..paths()
        };
        breach(&paths, "ses_1", "bash");
        breach(&paths, "../ses_2", "bash");
        assert!(breached(&paths, "ses_1"));
        assert!(!breached(&paths, "../ses_2") && !breached(&paths, "ses_3"));
        forget_session(&paths, None, "ses_1");
        assert!(!breached(&paths, "ses_1"));
    }

    #[test]
    fn machine_settings_of_opencode_s_make_it_unready() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(machine_settings(&dir.path().join("opencode")), None);
        let why = machine_settings(dir.path()).unwrap();
        assert!(why.starts_with("is not ready"), "{why}");
        assert!(why.contains(dir.path().to_str().unwrap()), "{why}");
    }

    #[test]
    fn a_path_opencode_s_configuration_cannot_carry_is_refused() {
        for path in [
            "/run/{env:HOME}/a.md",
            "/run/a\"b.md",
            "/run/a\\b.md",
            "/run/a\nb.md",
        ] {
            assert!(config(Path::new(path), &[], true).is_err(), "{path}");
        }
    }

    #[test]
    fn opencode_gets_its_model_providers_keys_and_not_the_user_s_opencode_settings_or_secrets() {
        for (name, gone) in [
            ("OPENAI_API_KEY", false),
            ("ANTHROPIC_API_KEY", false),
            ("OPENROUTER_API_KEY", false),
            ("OPENCODE_API_KEY", false),
            ("OPENCODE_CONFIG", true),
            ("OPENCODE_CONFIG_DIR", true),
            ("OPENCODE_PERMISSION", true),
            ("OPENCODE_SERVER_PASSWORD", true),
            ("OPENCODE_EXPERIMENTAL", true),
            ("GH_TOKEN", true),
            ("NPM_TOKEN", true),
            ("DB_PASSWORD", true),
            ("ANTHROPIC_AUTH_TOKEN", true),
            ("CLAUDE_CODE_OAUTH_TOKEN", true),
            ("OTEL_EXPORTER_OTLP_ENDPOINT", true),
            ("OTEL_EXPORTER_OTLP_HEADERS", true),
            ("OTEL_RESOURCE_ATTRIBUTES", true),
            ("HTTPS_PROXY", false),
            ("PATH", false),
            ("HOME", false),
            ("XDG_DATA_HOME", false),
        ] {
            assert_eq!(withheld(name), gone, "{name}");
        }
    }

    #[test]
    fn opencode_is_not_ready_where_a_confined_command_reads_its_server_s_password() {
        let why = unready();
        assert_eq!(why.is_some(), cfg!(target_os = "macos"), "{why:?}");
    }

    #[test]
    fn the_server_password_is_32_hexadecimal_digits_of_16_random_bytes() {
        assert_eq!(
            password_from(&mut [0xab_u8; 16].as_slice()).unwrap(),
            "ab".repeat(16)
        );
        assert!(password_from(&mut [0_u8; 15].as_slice()).is_err());
        let (one, two) = (password().unwrap(), password().unwrap());
        for made in [&one, &two] {
            assert_eq!(made.len(), 32, "{made}");
            assert!(made.chars().all(|c| c.is_ascii_hexdigit()), "{made}");
        }
        assert_ne!(one, two);
    }

    #[test]
    fn a_permission_request_never_names_a_tool() {
        let call = json!({"title": "flottille_fs_read", "_meta": {"claudeCode": {"toolName": "flottille_fs_read"}}});
        assert_eq!(stated_tool(&call), None);
    }
}
