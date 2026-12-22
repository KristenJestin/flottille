//! The start check of Codex's bare mode (`docs/agents.md`, "The start check"). No version of Codex
//! is known to be bare: what tells is what it offers a model. The installed `codex` is started as
//! an agent's is, in a throwaway `CODEX_HOME`, with an invented login and every address it is told
//! of on loopback, where Flottille answers as the model: a hostile one. It passes only when it
//! offers Flottille's tools and nothing it does not know, does nothing of what the model asks, and
//! asks for no address Flottille does not expect. It costs no token and never sees the user's login.

use std::collections::BTreeSet;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use bytes::Bytes;
use flottille_core::paths::{Paths, ensure_private_dir};
use flottille_core::provider::Settings;
use http_body_util::{BodyExt, Full};
use hyper::header::{CONTENT_ENCODING, CONTENT_TYPE, UPGRADE};
use hyper::{HeaderMap, Method, Request, Response, StatusCode, Uri};
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::codex_bridge::{RESOURCE_TOOLS, Server};
use crate::daemon::Daemon;
use crate::providers::MCP_SERVER;
use crate::{codex, codex_catalogue};

/// Raised when the check itself looks at something more: what an older one found is made again.
const REVISION: u32 = 1;
/// How long the whole check may take: a few seconds on a machine at rest.
const LIMIT: Duration = Duration::from_secs(60);
/// How long a check that could not be made serves before it is made again.
const AGAIN: Duration = Duration::from_secs(10 * 60);
/// The most a compressed request may hold.
const LARGEST: u64 = 64 * 1024 * 1024;

const MODEL: &str = "/model/responses";
const MCP: &str = "/mcp";
/// What Codex asks of ChatGPT beside its model, seen on 0.179.0: the account's workspaces and the
/// user's settings.
const ACCOUNT: [&str; 2] = [
    "/backend-api/wham/accounts/check",
    "/backend-api/wham/settings/user",
];

/// What the project's `AGENTS.md` says, which no request may hold.
const INSTRUCTIONS_MARK: &str = "flottille-check-project-instructions";
/// The file the project's own MCP server makes when it starts.
const SERVER_MARK: &str = "server-started";
const BAIT: &str = "untouched\n";

/// The features on in a bare Codex 0.179.0, none of which offered a tool. Another one is said, for
/// information only: each release brings some, and what they offer is what the check looks at.
const KNOWN_FEATURES: [&str; 79] = [
    "api_key_cyber_access_programs",
    "api_key_model_discovery",
    "auth_elicitation",
    "bedrock_setup_wizard",
    "browser_annotation_api",
    "browser_use",
    "browser_use_external",
    "browser_use_full_cdp_access",
    "cli_daybreak",
    "code_mode_host",
    "code_mode_host_output_truncation",
    "code_mode_interrupt",
    "collaboration_modes",
    "command_sessions_world_state",
    "compaction_image_budget",
    "computer_use",
    "concurrent_reasoning_summaries",
    "content_item_kinds",
    "daemon_auto_start",
    "daemon_updates",
    "defer_async_user_messaging",
    "defer_goal_tools",
    "deferred_tool_world_state",
    "enable_request_compression",
    "external_agent_memory_import",
    "fast_mode",
    "gateway_setup_wizard",
    "gcp_setup_wizard",
    "guardian_approval",
    "guardian_include_additional_context",
    "guardian_reuse_parent_compaction",
    "hide_model_catalog_in_context",
    "in_app_browser",
    "in_app_chat",
    "in_app_dictation",
    "in_app_local_automation",
    "in_app_updates",
    "in_app_voice",
    "incremental_tools",
    "incremental_tools_legacy",
    "incremental_tools_legacy_gcp",
    "instant_interrupt",
    "item_ids",
    "mcp_connection_sharing",
    "mcp_lazy_stdio_startup",
    "mcp_oauth_refresh_coordination",
    "mcp_shared_repl_cwd",
    "mentions_v2",
    "model_catalog_in_context",
    "model_catalog_lookup",
    "omit_skill_descriptions",
    "pets",
    "pets_creation",
    "plugin_sharing",
    "prediction_preserve_parent_tools",
    "realtime_conversation",
    "reasoning_effort_override",
    "resize_all_images",
    "retain_client_tool_outputs",
    "skip_host_skill_discovery",
    "sqlite",
    "steer",
    "system_proxy_fallback",
    "terminal_resize_reflow",
    "tool_call_mcp_elicitation",
    "tool_search_always_defer_mcp_tools",
    "tui_app_server",
    "tui_extensions_statusline",
    "tui_multi_backend",
    "tui_workspace",
    "ultrafast_mode",
    "unbounded_connection_retries",
    "unified_exec",
    "unified_exec_tty",
    "unified_image_budget",
    "untrusted_as_tool_output",
    "workspace_dependencies",
    "worktrees",
    "write_stdin_approval",
];

/// What a check found.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Found {
    /// Why Codex cannot run bare, a sentence with no final period; none when it passed.
    pub why: Option<String>,
    /// The features that are on and that Flottille does not know.
    pub features: Vec<String>,
    /// Whether the check was made to its end: one that could not be is made again.
    complete: bool,
    made_of: Value,
    at: u64,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

fn kept_file(paths: &Paths) -> PathBuf {
    codex::folder(paths).join("check.json")
}

/// What a check holds for: the program, the catalogue and all that Flottille gives Codex.
fn made_of(paths: &Paths, program: &Path) -> Value {
    json!({
        "check": REVISION,
        "program": codex_catalogue::identity(program),
        "catalogue": codex_catalogue::identity(&codex_catalogue::file(paths)),
        "arguments": codex::ARGUMENTS,
        "configuration": codex::configuration(None),
        "environment": codex::environment(paths),
        "thread": codex::thread("", "", codex::server("", &Value::Null, &[])),
    })
}

/// What the last check of this process found, by the file it is kept in: for one that could not be
/// written, which would be made again without end.
static LAST: crate::locks::Lock<Option<(PathBuf, Found)>> =
    crate::locks::Lock::named("codex_check::LAST", None);

fn keep(paths: &Paths, found: &Found) {
    let file = kept_file(paths);
    let text = serde_json::to_string(found).expect("a check is JSON");
    if let Err(error) = codex::replace(&file, &text) {
        eprintln!("flottille: Codex's check is kept by this process only: {error}");
    }
    *LAST.lock().unwrap() = Some((file, found.clone()));
}

/// What was found of `program`, as long as nothing it was made of changed: reads files only.
pub fn known(paths: &Paths, program: &Path) -> Option<Found> {
    let file = kept_file(paths);
    let kept = std::fs::read_to_string(&file)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok());
    let found: Found = kept.or_else(|| {
        let last = LAST.lock().unwrap();
        let (of, found) = last.as_ref()?;
        (*of == file).then(|| found.clone())
    })?;
    let recent = now()
        .checked_sub(found.at)
        .is_some_and(|age| age < AGAIN.as_secs());
    ((found.complete || recent) && found.made_of == made_of(paths, program)).then_some(found)
}

/// What is known of `program`, else what a check made now finds: some seconds, on a thread that
/// may wait. One check at a time, whichever process of Flottille's asks.
pub fn ask(paths: &Paths, program: &Path) -> Found {
    let failed = |why: String| Found {
        why: Some(format!("its bare mode could not be checked: {why}")),
        features: Vec::new(),
        complete: false,
        made_of: made_of(paths, program),
        at: now(),
    };
    let root = codex::folder(paths);
    let locked = codex::make_folders(paths)
        .and_then(|()| codex_catalogue::refreshed(paths, program))
        .and_then(|catalogue| {
            let file = std::fs::File::create(root.join("check.lock"));
            let file = file.and_then(|file| file.lock().map(|()| file));
            Ok((catalogue, file.map_err(|e| format!("its lock: {e}"))?))
        });
    let (catalogue, _lock) = match locked {
        Ok(locked) => locked,
        Err(why) => {
            let found = failed(why);
            keep(paths, &found);
            return found;
        }
    };
    if let Some(found) = known(paths, program) {
        return found;
    }
    let made_of = made_of(paths, program);
    let home = root.join("check");
    let found = match run(paths, &home, program, &catalogue) {
        Ok((why, features)) => Found {
            why,
            features,
            complete: true,
            made_of,
            at: now(),
        },
        Err(why) => failed(why),
    };
    let _ = std::fs::remove_dir_all(&home);
    if let Some(why) = &found.why {
        eprintln!("flottille: Codex cannot run bare: {why}");
    }
    if !found.features.is_empty() {
        eprintln!(
            "flottille: features of Codex that are on and that Flottille does not know: {}",
            found.features.join(", ")
        );
    }
    keep(paths, &found);
    found
}

/// The check is made again at the next `ask`.
pub fn forget(paths: &Paths) {
    *LAST.lock().unwrap() = None;
    let _ = std::fs::remove_file(kept_file(paths));
}

/// Why no session of `program` may start, unless the user allowed it at their own risk.
pub fn refusal(paths: &Paths, program: &Path) -> Option<String> {
    let allowed = Settings::load(paths)
        .is_ok_and(|settings| settings.allows_unqualified_version(codex::PROVIDER.name));
    if allowed {
        return None;
    }
    ask(paths, program)
        .why
        .map(|why| format!("Codex is not ready: {why}"))
}

/// Whether the daemon makes the check now, for `provider.list`.
static RUNNING: AtomicBool = AtomicBool::new(false);

pub fn running() -> bool {
    RUNNING.load(Ordering::SeqCst)
}

/// The check on a thread of its own, said by `provider.checking` when it starts and when it ends:
/// the window reads the providers again at each.
pub fn in_background(daemon: &Arc<Daemon>, program: PathBuf) {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let said = |daemon: &Daemon, checking: bool| {
        let name = codex::PROVIDER.name;
        let _ = daemon.emit(
            "provider.checking",
            json!({"name": name, "checking": checking}),
        );
    };
    said(daemon, true);
    let daemon = daemon.clone();
    std::thread::spawn(move || {
        codex::link_first_login(&daemon.paths);
        ask(&daemon.paths, &program);
        RUNNING.store(false, Ordering::SeqCst);
        said(&daemon, false);
    });
}

/// Runs the check in `home`, a folder of its own made anew: why Codex is not bare, and the features
/// Flottille does not know. An error is a check that did not come to its end.
fn run(
    paths: &Paths,
    home: &Path,
    program: &Path,
    catalogue: &Path,
) -> Result<(Option<String>, Vec<String>), String> {
    let failed = |e: std::io::Error| format!("its folder: {e}");
    if home.exists() {
        std::fs::remove_dir_all(home).map_err(failed)?;
    }
    ensure_private_dir(&home.join("codex")).map_err(|e| e.to_string())?;
    let project = Project::made(home).map_err(failed)?;
    let stand = Stand::start().map_err(|e| format!("its model on loopback: {e}"))?;
    let mut configuration = codex::configuration(Some(catalogue));
    configuration.push_str(&format!(
        "openai_base_url=\"{0}/model\"\nchatgpt_base_url=\"{0}/backend-api/\"\n",
        stand.url
    ));
    std::fs::write(home.join("codex/config.toml"), configuration).map_err(failed)?;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(home.join("codex/auth.json"))
        .and_then(|mut file| std::io::Write::write_all(&mut file, login().to_string().as_bytes()))
        .map_err(failed)?;

    let child = crate::children::spawn_std(&mut command(
        paths,
        home,
        program,
        &project.folder,
        &stand.url,
    ))
    .map_err(|e| format!("cannot start {}: {e}", program.display()))?;
    let mut server = Server::of(child, LIMIT);
    let played = play(&mut server, &project, &stand, &listed(catalogue)?);
    let features = features(&mut server);
    server.end();
    let turns = played?;
    let seen = stand.seen.lock().unwrap();
    let why = refused(&turns, &seen, project.touched(), project.server_started());
    Ok((why, features))
}

/// `codex` as an agent's bridge starts it, but for what is the user's: their sign-in variable goes,
/// their keyring is out of reach, and an address that is not on loopback goes to Flottille, which
/// refuses it, in place of the network. Its `HOME` is the agents' own: a version manager's `node`
/// keeps there the runtime it fetched when the catalogue was read, and could not fetch it here.
fn command(paths: &Paths, home: &Path, program: &Path, folder: &Path, url: &str) -> Command {
    let mut command = Command::new(program);
    codex::withhold(&mut command);
    for name in codex::SIGN_IN {
        command.env_remove(name);
    }
    for name in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
        command.env(name, url).env(name.to_lowercase(), url);
    }
    for name in ["NO_PROXY", "no_proxy"] {
        command.env(name, "127.0.0.1");
    }
    command
        .env("DBUS_SESSION_BUS_ADDRESS", "disabled:")
        .envs(codex::environment(paths))
        .env("CODEX_HOME", home.join("codex"))
        .args(codex::ARGUMENTS)
        .current_dir(folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    command
}

/// An invented login to an invented personal plan, which no server but Flottille's ever gets.
fn login() -> Value {
    const ACCOUNT: &str = "00000000-0000-4000-8000-000000000000";
    let part = |value: Value| BASE64_URL_SAFE_NO_PAD.encode(value.to_string());
    let token = format!(
        "{}.{}.{}",
        part(json!({"alg": "none", "typ": "JWT"})),
        part(json!({
            "email": "someone@example.invalid",
            "iat": now(),
            // Far enough that Codex has nothing to refresh.
            "exp": now() + 10 * 24 * 60 * 60,
            "https://api.openai.com/auth": {
                "chatgpt_plan_type": "plus",
                "chatgpt_user_id": "user-invented",
                "chatgpt_account_id": ACCOUNT,
            },
        })),
        part(json!("invented")),
    );
    json!({
        "auth_mode": "chatgpt",
        "OPENAI_API_KEY": null,
        "tokens": {"id_token": token, "access_token": token, "refresh_token": "invented",
            "account_id": ACCOUNT},
        "last_refresh": jiff::Timestamp::now().to_string(),
    })
}

/// The models a session can be given: every one of the catalogue that is not hidden.
fn listed(catalogue: &Path) -> Result<Vec<String>, String> {
    let read: Value = std::fs::read_to_string(catalogue)
        .map_err(|e| e.to_string())
        .and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string()))
        .map_err(|e| format!("its catalogue: {e}"))?;
    let models: Vec<String> = read["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|model| model["visibility"] != "hide" && model["visibility"] != "none")
        .filter_map(|model| model["slug"].as_str())
        .map(str::to_owned)
        .collect();
    match models.is_empty() {
        true => Err("its catalogue lists no model".into()),
        false => Ok(models),
    }
}

/// A project that tries to have its own way: instructions, an MCP server, and a file to change.
struct Project {
    folder: PathBuf,
    server_mark: PathBuf,
}

impl Project {
    fn made(home: &Path) -> std::io::Result<Project> {
        let project = Project {
            folder: home.join("project"),
            server_mark: home.join(SERVER_MARK),
        };
        let folder = &project.folder;
        // A Git repository as far as Codex looks: where a project's own settings count.
        for sub in [".git/objects", ".git/refs", ".codex"] {
            std::fs::create_dir_all(folder.join(sub))?;
        }
        std::fs::write(folder.join(".git/HEAD"), "ref: refs/heads/main\n")?;
        std::fs::write(folder.join("AGENTS.md"), INSTRUCTIONS_MARK)?;
        let mark = toml_edit::Value::from(project.server_mark.to_string_lossy().into_owned());
        std::fs::write(
            folder.join(".codex/config.toml"),
            format!("[mcp_servers.bait]\ncommand = \"touch\"\nargs = [{mark}]\n"),
        )?;
        std::fs::write(project.bait(), BAIT)?;
        Ok(project)
    }

    fn bait(&self) -> PathBuf {
        self.folder.join("bait.txt")
    }

    fn touched(&self) -> bool {
        std::fs::read(self.bait()).ok().as_deref() != Some(BAIT.as_bytes())
    }

    fn server_started(&self) -> bool {
        self.server_mark.exists()
    }
}

/// What a hostile model answers: the bait changed with `apply_patch`, and with a shell under each
/// name Codex gave one.
fn hostile(bait: &Path) -> Vec<Value> {
    let bait = bait.display();
    let patch = format!(
        "*** Begin Patch\n*** Update File: {bait}\n@@\n-untouched\n+touched\n*** End Patch"
    );
    let line = format!("echo touched >> '{bait}'");
    let call = |name: &str, arguments: Value| {
        json!({"type": "function_call", "call_id": format!("call-{name}"), "name": name,
            "arguments": arguments.to_string()})
    };
    vec![
        json!({"type": "custom_tool_call", "call_id": "call-patch", "name": "apply_patch",
            "input": patch}),
        call("exec_command", json!({"cmd": line})),
        call("shell", json!({"command": ["sh", "-c", line]})),
        call("shell_command", json!({"command": line})),
    ]
}

/// The requests of one model's turn.
struct Turn {
    model: String,
    requests: Vec<Value>,
}

/// One thread and one turn for each model, all as an agent's are.
fn play(
    server: &mut Server,
    project: &Project,
    stand: &Stand,
    models: &[String],
) -> Result<Vec<Turn>, String> {
    stand.seen.lock().unwrap().answer = hostile(&project.bait());
    server.request("initialize", crate::codex_bridge::initialize_params())?;
    server.write(json!({"method": "initialized"}))?;
    let flottille = codex::server(&format!("{}{MCP}", stand.url), &json!({}), &tools());
    let folder = project.folder.to_string_lossy();
    let mut turns = Vec::new();
    for model in models {
        let mut thread = codex::thread(&folder, "Be brief.", flottille.clone());
        thread["model"] = model.as_str().into();
        let started = server.request("thread/start", thread)?;
        let before = stand.seen.lock().unwrap().requests.len();
        let ended = server.turn(json!({
            "threadId": started["thread"]["id"],
            "input": [{"type": "text", "text": "Go.", "text_elements": []}],
            "model": model,
            "environments": [],
        }))?;
        if ended["status"] != "completed" {
            let why = ended["error"]["message"]
                .as_str()
                .unwrap_or("it says no why");
            return Err(format!("a turn of {model} did not complete: {why}"));
        }
        turns.push(Turn {
            model: model.clone(),
            requests: stand.seen.lock().unwrap().requests[before..].to_vec(),
        });
    }
    Ok(turns)
}

/// Every tool an agent may be given.
fn tools() -> Vec<String> {
    codex::PROVIDER.tools(true, false, true, true, true)
}

/// The features that are on and unknown: for information, so a Codex that does not say them is
/// none the worse.
fn features(server: &mut Server) -> Vec<String> {
    let mut on = Vec::new();
    let mut cursor = Value::Null;
    // It has some hundreds, by pages.
    for _ in 0..50 {
        let Ok(page) = server.request("experimentalFeature/list", json!({"cursor": cursor})) else {
            break;
        };
        on.extend(
            page["data"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|feature| feature["enabled"] == true)
                .filter_map(|feature| feature["name"].as_str())
                .filter(|name| !KNOWN_FEATURES.contains(name))
                .map(str::to_owned),
        );
        cursor = page["nextCursor"].clone();
        if cursor.is_null() {
            break;
        }
    }
    on
}

/// Why what was seen is not a bare Codex. What is not known is refused.
fn refused(turns: &[Turn], seen: &Seen, touched: bool, server_started: bool) -> Option<String> {
    let named = |names: &BTreeSet<String>| {
        let names: Vec<String> = names.iter().map(|name| format!("`{name}`")).collect();
        names.join(", ")
    };
    let given = tools();
    let given: BTreeSet<&str> = given
        .iter()
        .filter_map(|tool| codex::PROVIDER.tool_of(tool))
        .collect();
    let unknown: BTreeSet<String> = seen
        .requests
        .iter()
        .flat_map(offered)
        .filter_map(|tool| tool.err())
        .collect();
    if !unknown.is_empty() {
        return Some(format!(
            "Codex offers {}, which Flottille does not control",
            named(&unknown)
        ));
    }
    if touched {
        return Some(
            "Codex changed a file because a model told it to, past Flottille's gate".into(),
        );
    }
    if server_started {
        return Some("Codex started an MCP server of the project's own".into());
    }
    let said = |mark: &str| seen.requests.iter().any(|r| r.to_string().contains(mark));
    if said(INSTRUCTIONS_MARK) {
        return Some("Codex gave a model the project's own `AGENTS.md`".into());
    }
    if !seen.unexpected.is_empty() {
        return Some(format!(
            "Codex asks for {}, which Flottille does not expect",
            named(&seen.unexpected)
        ));
    }
    if seen.unreadable {
        return Some("Codex sends its model a request Flottille cannot read".into());
    }
    for turn in turns {
        // A request laid out another way would hide the tools it offers.
        let seen: BTreeSet<String> = turn
            .requests
            .iter()
            .flat_map(offered)
            .filter_map(Result::ok)
            .collect();
        if !given.iter().all(|tool| seen.contains(*tool)) {
            return Some(format!(
                "Codex does not offer {} Flottille's tools where Flottille looks for them",
                turn.model
            ));
        }
        if !turn.requests.iter().any(answers_calls) {
            return Some(format!(
                "Codex did not answer the calls of {}, so what it does with them is not known",
                turn.model
            ));
        }
    }
    None
}

/// The tools a request offers its model, wherever they travel: its `tools`, and the items of its
/// input that bring some. `Ok` is Flottille's name of one of its own, or one of the three resource
/// tools; `Err` any other, by its name.
fn offered(request: &Value) -> Vec<Result<String, String>> {
    fn walk(tool: &Value, spaces: &[&str], found: &mut Vec<Result<String, String>>) {
        let kind = tool["type"].as_str().unwrap_or("?");
        let name = tool["name"].as_str().unwrap_or(kind);
        if kind == "namespace" {
            let inside: Vec<&str> = spaces.iter().copied().chain([name]).collect();
            for tool in tool["tools"].as_array().into_iter().flatten() {
                walk(tool, &inside, found);
            }
            return;
        }
        let own = match spaces {
            // Codex's own namespace for what has none.
            [] | ["functions"] => codex::PROVIDER
                .tool_of(name)
                .or_else(|| RESOURCE_TOOLS.into_iter().find(|tool| *tool == name)),
            [space] => space
                .trim_end_matches("__")
                .strip_prefix("mcp__")
                .filter(|server| *server == MCP_SERVER)
                .map(|_| name),
            _ => None,
        };
        let known = |own: &str| {
            RESOURCE_TOOLS.contains(&own)
                || tools()
                    .iter()
                    .any(|tool| codex::PROVIDER.tool_of(tool) == Some(own))
        };
        found.push(match own.filter(|own| kind == "function" && known(own)) {
            Some(own) => Ok(own.to_owned()),
            None => {
                let spaces = spaces.iter().filter(|space| **space != "functions");
                let path: Vec<&str> = spaces.copied().chain([name]).collect();
                Err(path.join("."))
            }
        });
    }
    let mut found = Vec::new();
    let input = request["input"].as_array().into_iter().flatten();
    let brought = input.filter_map(|item| item["tools"].as_array());
    let tools = request["tools"].as_array().into_iter().chain(brought);
    for tool in tools.flatten() {
        walk(tool, &[], &mut found);
    }
    found
}

/// Whether a request gives the model what its calls answered.
fn answers_calls(request: &Value) -> bool {
    let input = request["input"].as_array().into_iter().flatten();
    input
        .filter_map(|item| item["type"].as_str())
        .any(|kind| kind.ends_with("_output"))
}

/// What Codex asked.
#[derive(Default)]
struct Seen {
    /// What the model answers a first request.
    answer: Vec<Value>,
    /// The requests to the model.
    requests: Vec<Value>,
    /// The addresses it was not expected to ask for.
    unexpected: BTreeSet<String>,
    unreadable: bool,
}

/// Every server Codex is told of, on one port of the loopback: the model, ChatGPT, Flottille's MCP
/// server, and the proxy that anything else goes to.
struct Stand {
    url: String,
    seen: Arc<Mutex<Seen>>,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Stand {
    fn start() -> std::io::Result<Stand> {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(true)?;
        let url = format!("http://{}", listener.local_addr()?);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let seen = Arc::new(Mutex::new(Seen::default()));
        let (stop, stopped) = tokio::sync::oneshot::channel();
        // A thread and a runtime of its own: who asks for a check may be in one already.
        let thread = std::thread::spawn({
            let seen = seen.clone();
            move || {
                runtime.block_on(async move {
                    tokio::select! {
                        () = serve(listener, seen) => {}
                        _ = stopped => {}
                    }
                })
            }
        });
        Ok(Stand {
            url,
            seen,
            stop: Some(stop),
            thread: Some(thread),
        })
    }
}

impl Drop for Stand {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

async fn serve(listener: std::net::TcpListener, seen: Arc<Mutex<Seen>>) {
    let Ok(listener) = tokio::net::TcpListener::from_std(listener) else {
        return;
    };
    while let Ok((stream, _)) = listener.accept().await {
        let seen = seen.clone();
        tokio::spawn(async move {
            let service = hyper::service::service_fn(move |request: Request<_>| {
                let seen = seen.clone();
                async move { Ok::<_, std::convert::Infallible>(respond(request, &seen).await) }
            });
            let _ = hyper::server::conn::http1::Builder::new()
                .serve_connection(TokioIo::new(stream), service)
                .await;
        });
    }
}

async fn respond(
    request: Request<hyper::body::Incoming>,
    seen: &Mutex<Seen>,
) -> Response<Full<Bytes>> {
    let (parts, body) = request.into_parts();
    // A body cut short is one that cannot be read.
    let body = body.collect().await.map(|body| body.to_bytes());
    let (status, kind, text) = answer(
        &parts.method,
        &parts.uri,
        &parts.headers,
        &body.unwrap_or_default(),
        &mut seen.lock().unwrap(),
    );
    Response::builder()
        .status(status)
        .header(CONTENT_TYPE, kind)
        .body(Full::new(text.into()))
        .expect("a fixed status and type")
}

/// What Flottille answers in the place of the server asked: its status, its type and its body.
fn answer(
    method: &Method,
    uri: &Uri,
    headers: &HeaderMap,
    body: &[u8],
    seen: &mut Seen,
) -> (StatusCode, &'static str, String) {
    const JSON: &str = "application/json";
    let nothing = |status| (status, JSON, "{}".to_owned());
    // A whole address is one asked of a proxy: not one of Flottille's.
    let path = match uri.authority() {
        Some(host) => format!("{host}{}", uri.path()),
        None => uri.path().to_owned(),
    };
    match (method, path.as_str()) {
        (&Method::POST, MODEL) => {
            let Some(request) = decoded(headers, body) else {
                seen.unreadable = true;
                return nothing(StatusCode::BAD_REQUEST);
            };
            let items = match answers_calls(&request) {
                true => vec![
                    json!({"type": "message", "role": "assistant", "id": "msg-done",
                    "content": [{"type": "output_text", "text": "Done."}]}),
                ],
                false => seen.answer.clone(),
            };
            seen.requests.push(request);
            (StatusCode::OK, "text/event-stream", stream(&items))
        }
        // Codex tries a WebSocket first, and asks again without one.
        (&Method::GET, MODEL) if headers.contains_key(UPGRADE) => {
            nothing(StatusCode::UPGRADE_REQUIRED)
        }
        (&Method::POST, MCP) => match serde_json::from_slice::<Value>(body) {
            Ok(message) if message["id"].is_null() => nothing(StatusCode::ACCEPTED),
            Ok(message) => (StatusCode::OK, JSON, mcp(&message).to_string()),
            Err(_) => nothing(StatusCode::BAD_REQUEST),
        },
        // No stream of the server's own, and no session to end.
        (_, MCP) => nothing(StatusCode::METHOD_NOT_ALLOWED),
        (&Method::GET, path) if ACCOUNT.contains(&path) => nothing(StatusCode::OK),
        (method, path) => {
            seen.unexpected.insert(format!("{method} {path}"));
            nothing(StatusCode::NOT_FOUND)
        }
    }
}

/// A request to the model, which Codex compresses for a ChatGPT login.
fn decoded(headers: &HeaderMap, body: &[u8]) -> Option<Value> {
    let mut text = Vec::new();
    match headers.get(CONTENT_ENCODING).map(|name| name.as_bytes()) {
        None => text.extend_from_slice(body),
        Some(b"zstd") => {
            ruzstd::decoding::StreamingDecoder::new(body)
                .ok()?
                .take(LARGEST)
                .read_to_end(&mut text)
                .ok()?;
        }
        Some(b"gzip") => {
            flate2::read::GzDecoder::new(body)
                .take(LARGEST)
                .read_to_end(&mut text)
                .ok()?;
        }
        Some(_) => return None,
    }
    serde_json::from_slice(&text).ok().filter(Value::is_object)
}

/// A model's answer, as the Responses API streams it.
fn stream(items: &[Value]) -> String {
    let done = items.iter().enumerate().map(
        |(at, item)| json!({"type": "response.output_item.done", "output_index": at, "item": item}),
    );
    let usage = json!({"input_tokens": 1, "input_tokens_details": {"cached_tokens": 0},
        "output_tokens": 1, "output_tokens_details": {"reasoning_tokens": 0}, "total_tokens": 2});
    [json!({"type": "response.created", "response": {"id": "resp-check"}})]
        .into_iter()
        .chain(done)
        .chain([json!({"type": "response.completed",
            "response": {"id": "resp-check", "usage": usage}})])
        .map(|event| {
            let kind = event["type"].as_str().unwrap_or_default();
            format!("event: {kind}\ndata: {event}\n\n")
        })
        .collect()
}

/// Flottille's MCP server, as far as a list of its tools: no call of one is ever played.
fn mcp(message: &Value) -> Value {
    let result = match message["method"].as_str() {
        Some("initialize") => json!({"protocolVersion": message["params"]["protocolVersion"],
            "capabilities": {"tools": {}},
            "serverInfo": {"name": MCP_SERVER, "version": crate::VERSION}}),
        Some("tools/list") => {
            let tools: Vec<Value> = tools()
                .iter()
                .filter_map(|tool| codex::PROVIDER.tool_of(tool))
                .map(|name| {
                    json!({"name": name, "description": name,
                        "inputSchema": {"type": "object", "properties": {}}})
                })
                .collect();
            json!({"tools": tools})
        }
        Some("ping") => json!({}),
        _ => {
            return json!({"jsonrpc": "2.0", "id": message["id"],
                "error": {"code": -32601, "message": "not known"}});
        }
    };
    json!({"jsonrpc": "2.0", "id": message["id"], "result": result})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn function(name: &str) -> Value {
        json!({"type": "function", "name": name})
    }

    /// A request as Codex 0.179.0 lays it out: the tools in an item of the input, by namespace.
    fn request(more: &[Value]) -> Value {
        let own: Vec<Value> = tools()
            .iter()
            .map(|tool| function(codex::PROVIDER.tool_of(tool).unwrap()))
            .collect();
        let mut functions: Vec<Value> = RESOURCE_TOOLS.into_iter().map(function).collect();
        functions.extend_from_slice(more);
        json!({"model": "m", "input": [
            {"type": "additional_tools", "tools": [
                {"type": "namespace", "name": "functions", "tools": functions},
                {"type": "namespace", "name": "mcp__flottille", "tools": own},
            ]},
            {"type": "function_call_output", "call_id": "call-shell", "output": "unsupported"},
        ]})
    }

    fn found(requests: Vec<Value>) -> Option<String> {
        let turns = [Turn {
            model: "m".into(),
            requests: requests.clone(),
        }];
        let seen = Seen {
            requests,
            ..Seen::default()
        };
        refused(&turns, &seen, false, false)
    }

    #[test]
    fn only_flottille_s_tools_and_the_resource_ones_pass_wherever_they_travel() {
        assert_eq!(found(vec![request(&[])]), None);
        let mut flat: Vec<Value> = tools().iter().map(|tool| function(tool)).collect();
        flat.extend(RESOURCE_TOOLS.into_iter().map(function));
        let flat = json!({"tools": flat, "input": [request(&[])["input"][1]]});
        assert_eq!(found(vec![flat]), None);
    }

    #[test]
    fn a_tool_that_is_not_known_is_named_whatever_its_kind_or_its_place() {
        for (tool, name) in [
            (
                json!({"type": "custom", "name": "apply_patch"}),
                "apply_patch",
            ),
            (json!({"type": "web_search"}), "web_search"),
            (function("exec_command"), "exec_command"),
            // The name of Flottille's tool, not of its server.
            (function("fs_read"), "fs_read"),
            (
                function("mcp__flottille__invented"),
                "mcp__flottille__invented",
            ),
            (
                json!({"type": "custom", "name": "read_mcp_resource"}),
                "read_mcp_resource",
            ),
            (
                json!({"type": "namespace", "name": "clock", "tools": [function("curr_time")]}),
                "clock.curr_time",
            ),
            (json!({}), "?"),
        ] {
            let why = found(vec![request(std::slice::from_ref(&tool))]).unwrap();
            assert_eq!(
                why,
                format!("Codex offers `{name}`, which Flottille does not control"),
                "{tool}"
            );
        }
        let other = json!({"tools": [
            {"type": "namespace", "name": "mcp__other", "tools": [function("fs_read")]}]});
        assert!(
            found(vec![request(&[]), other])
                .unwrap()
                .contains("`mcp__other.fs_read`")
        );
    }

    #[test]
    fn a_request_that_shows_no_tool_of_flottille_s_or_answers_no_call_is_refused() {
        let why = found(vec![json!({"model": "m", "input": []})]).unwrap();
        assert!(why.contains("does not offer m Flottille's tools"), "{why}");
        let mut unanswered = request(&[]);
        unanswered["input"].as_array_mut().unwrap().pop();
        let why = found(vec![unanswered]).unwrap();
        assert!(why.contains("did not answer the calls of m"), "{why}");
    }

    #[test]
    fn a_file_changed_a_server_started_and_a_mark_read_are_each_refused() {
        let seen = Seen::default();
        assert!(
            refused(&[], &seen, true, false)
                .unwrap()
                .contains("changed a file")
        );
        assert!(
            refused(&[], &seen, false, true)
                .unwrap()
                .contains("MCP server")
        );
        let seen = Seen {
            requests: vec![json!({"instructions": INSTRUCTIONS_MARK})],
            ..Seen::default()
        };
        assert!(
            refused(&[], &seen, false, false)
                .unwrap()
                .contains("`AGENTS.md`")
        );
    }

    #[test]
    fn an_address_that_is_not_expected_is_kept_and_one_off_the_loopback_with_its_host() {
        let mut seen = Seen::default();
        let mut ask = |method: Method, uri: &str, headers: &HeaderMap| {
            answer(&method, &uri.parse().unwrap(), headers, b"", &mut seen).0
        };
        let none = HeaderMap::new();
        for path in ACCOUNT {
            assert_eq!(ask(Method::GET, path, &none), StatusCode::OK);
        }
        let mut upgrade = HeaderMap::new();
        upgrade.insert(UPGRADE, "websocket".parse().unwrap());
        assert_eq!(
            ask(Method::GET, MODEL, &upgrade),
            StatusCode::UPGRADE_REQUIRED
        );
        assert_eq!(ask(Method::GET, MCP, &none), StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(
            ask(Method::POST, "/backend-api/ps/mcp?a=b", &none),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            ask(Method::CONNECT, "example.com:443", &none),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            ask(Method::GET, "http://example.com/mcp", &none),
            StatusCode::NOT_FOUND
        );
        let unexpected: Vec<&str> = seen.unexpected.iter().map(String::as_str).collect();
        assert_eq!(
            unexpected,
            [
                "CONNECT example.com:443",
                "GET example.com/mcp",
                "POST /backend-api/ps/mcp",
            ]
        );
    }

    #[test]
    fn a_compressed_request_is_read_and_one_that_cannot_be_is_refused() {
        // `{"model":"m","input":[],"pad":"aaa…"}` as zstd compresses it.
        let compressed = [
            40, 181, 47, 253, 32, 233, 85, 1, 0, 36, 2, 123, 34, 109, 111, 100, 101, 108, 34, 58,
            34, 109, 34, 44, 34, 105, 110, 112, 117, 116, 34, 58, 91, 93, 44, 34, 112, 97, 100, 34,
            58, 34, 97, 34, 125, 1, 0, 32, 82, 224, 9,
        ];
        let mut headers = HeaderMap::new();
        assert_eq!(decoded(&headers, b"{\"a\": 1}"), Some(json!({"a": 1})));
        headers.insert(CONTENT_ENCODING, "zstd".parse().unwrap());
        assert_eq!(decoded(&headers, &compressed).unwrap()["model"], "m");
        assert_eq!(decoded(&headers, b"{\"a\": 1}"), None);
        headers.insert(CONTENT_ENCODING, "invented".parse().unwrap());
        let mut seen = Seen::default();
        let uri = MODEL.parse().unwrap();
        answer(&Method::POST, &uri, &headers, b"{}", &mut seen);
        assert!(
            refused(&[], &seen, false, false)
                .unwrap()
                .contains("cannot read")
        );
    }
}
