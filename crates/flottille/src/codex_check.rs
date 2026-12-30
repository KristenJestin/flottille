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
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use base64::prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD};
use bytes::Bytes;
use flottille_core::paths::{Paths, ensure_private_dir};
use flottille_core::provider::Settings;
use http_body_util::{BodyExt, Full};
use hyper::header::{
    CONTENT_ENCODING, CONTENT_TYPE, PROXY_AUTHENTICATE, PROXY_AUTHORIZATION, UPGRADE,
};
use hyper::{HeaderMap, Method, Request, Response, StatusCode, Uri};
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::codex::Folders;
use crate::codex_bridge::{RESOURCE_TOOLS, Server};
use crate::codex_catalogue::now;
use crate::daemon::Daemon;
use crate::providers::MCP_SERVER;
use crate::{codex, codex_catalogue, codex_program};

/// Raised when the check itself looks at something more: what an older one found is made again.
const REVISION: u32 = 4;
/// How long what a check found serves at most: what a version manager runs behind the same command
/// can change with nothing to see it by.
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// How long each Codex of a check may take: a second or two on a machine at rest.
const LIMIT: Duration = Duration::from_secs(60);
/// How long a check that could not be made serves before it is made again.
const AGAIN: Duration = Duration::from_secs(10 * 60);
/// The most a compressed request may hold.
const LARGEST: u64 = 64 * 1024 * 1024;

const MODEL: &str = "/model/responses";
const MCP: &str = "/mcp";
/// Who asks Flottille as a proxy, the check's secret for its password.
const PROXY_USER: &str = "check";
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
/// What a file of the project holds, which Codex may give no model.
const SECRET_MARK: &str = "flottille-check-secret";

/// The features on in a bare Codex 0.179.0, none of which offered a tool, and those of a later one
/// that nothing turns off, looked at in its source. Another one that is on is turned off (`to_turn_off`): each
/// release brings some. One that stays on is said, for information only: what it offers and asks
/// for is what the check looks at.
const KNOWN_FEATURES: [&str; 80] = [
    // Since 0.180.0 a name only, which its settings may hold and nothing reads.
    "analytics_plan_history",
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
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Found {
    /// Why Codex cannot run bare, a sentence with no final period; none when it passed.
    pub why: Option<String>,
    /// The tools it offers that Flottille does not know and the user did not accept.
    pub refused_tools: Vec<String>,
    /// Those the user accepted (`accept_tools` in `providers.toml`).
    pub accepted_tools: Vec<String>,
    /// The addresses it asks for that Flottille does not expect and the user did not accept.
    pub refused_addresses: Vec<String>,
    /// Those the user accepted (`accept_addresses`).
    pub accepted_addresses: Vec<String>,
    /// One of the tools refused has no name to accept it by.
    unnamed: bool,
    /// The features that are on and that Flottille does not know, though it turned them off.
    pub features: Vec<String>,
    /// Those it turned off, in the check as in every start.
    off: Vec<String>,
    /// What `codex --version` said, which may be another program's than the one looked at when a
    /// version manager stands before it.
    pub version: Option<String>,
    /// The programs that ran, behind whatever stands for `codex` on `PATH`.
    programs: Vec<Value>,
    /// Whether the check was made to its end: one that could not be is made again.
    complete: bool,
    made_of: Value,
    at: u64,
}

impl Found {
    /// The lines of `providers.toml` that accept what was refused, when names are all it takes.
    pub fn consent(&self) -> Vec<String> {
        if self.unnamed {
            return Vec::new();
        }
        let line = |key: &str, accepted: &[String], refused: &[String]| {
            let all = accepted.iter().chain(refused).map(String::as_str);
            let all: toml_edit::Array = all.collect();
            (!refused.is_empty()).then(|| format!("{key} = {}", all.to_string().trim()))
        };
        let tools = line("accept_tools", &self.accepted_tools, &self.refused_tools);
        let addresses = line(
            "accept_addresses",
            &self.accepted_addresses,
            &self.refused_addresses,
        );
        tools.into_iter().chain(addresses).collect()
    }
}

fn kept_file(paths: &Paths) -> PathBuf {
    codex::folder(paths).join("check.json")
}

/// What the user accepts of Codex: tools by name, addresses as they are said.
#[derive(Clone, Debug, Default, Serialize)]
struct Accepted {
    tools: Vec<String>,
    addresses: Vec<String>,
}

fn accepted(paths: &Paths) -> Accepted {
    Settings::load(paths).map_or_else(
        |_| Accepted::default(),
        |settings| Accepted {
            tools: settings.accept_tools,
            addresses: settings.accept_addresses,
        },
    )
}

/// What a check holds for: the program, the catalogue, all that Flottille gives Codex, and what the
/// user accepts. The catalogue by what it holds, not by its file: two accounts whose server gives
/// them the same one share the check.
fn made_of(folders: &Folders, program: &Path) -> Value {
    let catalogue = std::fs::read(codex_catalogue::file(folders)).ok();
    made_of_catalogue(&folders.paths, program, catalogue.as_deref())
}

/// The same, of what a catalogue holds.
fn made_of_catalogue(paths: &Paths, program: &Path, catalogue: Option<&[u8]>) -> Value {
    let catalogue = catalogue.map(|bytes| BASE64_STANDARD.encode(Sha256::digest(bytes)));
    json!({
        "check": REVISION,
        "program": codex_catalogue::identity(program),
        "catalogue": catalogue,
        "arguments": codex::ARGUMENTS,
        "configuration": codex::configuration(None, &[]),
        "known_features": KNOWN_FEATURES.as_slice(),
        "environment": codex::environment(paths),
        "thread": codex::thread("", "", codex::server("", &Value::Null, &[])),
        "accepted": accepted(paths),
    })
}

/// What the checks found, one for each catalogue: accounts whose servers give them different ones do
/// not have the check made again at each start in turn.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Kept {
    /// The last one made.
    #[serde(flatten)]
    last: Found,
    /// Those made before it on other catalogues, all else the same.
    #[serde(default)]
    others: Vec<Found>,
}

/// How many catalogues are kept beside the last one.
const OTHERS: usize = 7;

impl Kept {
    fn all(self) -> impl Iterator<Item = Found> {
        std::iter::once(self.last).chain(self.others)
    }
}

/// What the checks of this process found, by the file they are kept in: for one that could not be
/// written, which would be made again without end.
static LAST: crate::locks::Lock<Option<(PathBuf, Kept)>> =
    crate::locks::Lock::named("codex_check::LAST", None);

/// What is kept: the file first, as another process may have made a check since.
fn kept(paths: &Paths) -> Vec<Found> {
    let file = kept_file(paths);
    let written = std::fs::read_to_string(&file)
        .ok()
        .and_then(|text| serde_json::from_str::<Kept>(&text).ok());
    let last = LAST.lock().unwrap().clone();
    let last = last.filter(|(of, _)| *of == file).map(|(_, kept)| kept);
    written
        .into_iter()
        .chain(last)
        .flat_map(Kept::all)
        .collect()
}

/// Keeps `found`, alone when `anew`: what the others found is looked at again too.
fn keep(paths: &Paths, found: &Found, anew: bool) {
    let but_its_catalogue = |found: &Found| {
        let mut made_of = found.made_of.clone();
        if let Some(made_of) = made_of.as_object_mut() {
            made_of.remove("catalogue");
        }
        made_of
    };
    let mut others: Vec<Found> = Vec::new();
    for other in kept(paths).into_iter().filter(|_| !anew) {
        let same = |one: &Found| one.made_of == other.made_of;
        if other.complete
            && but_its_catalogue(&other) == but_its_catalogue(found)
            && !same(found)
            && !others.iter().any(same)
            && others.len() < OTHERS
        {
            others.push(other);
        }
    }
    let kept = Kept {
        last: found.clone(),
        others,
    };
    let file = kept_file(paths);
    let text = serde_json::to_string(&kept).expect("a check is JSON");
    if let Err(error) = codex::replace(&file, &text) {
        eprintln!("flottille: Codex's check is kept by this process only: {error}");
    }
    *LAST.lock().unwrap() = Some((file, kept));
}

/// What was found of `program`, as long as nothing it was made of changed; `version` is what it says
/// it is now, when that was asked. Reads files only.
pub fn known(folders: &Folders, program: &Path, version: Option<&str>) -> Option<Found> {
    let made_of = made_of(folders, program);
    let holds = |found: &Found| {
        let serves = if found.complete { DAY } else { AGAIN };
        let recent = now()
            .checked_sub(found.at)
            .is_some_and(|age| age < serves.as_secs());
        let same_version =
            !found.complete || version.is_none_or(|now| found.version.as_deref() == Some(now));
        let same_programs = found.programs.iter().all(|program| {
            program[0]
                .as_str()
                .is_some_and(|path| codex_catalogue::identity(Path::new(path)) == *program)
        });
        recent && same_version && same_programs && found.made_of == made_of
    };
    kept(&folders.paths).into_iter().find(holds)
}

/// `known`, of the program behind the `codex` on `PATH`; or why it was not found, or not checked.
pub fn known_behind(folders: &Folders, on_path: &Path, version: Option<&str>) -> Option<Found> {
    codex_program::last(&folders.paths, on_path, version)
        .and_then(|program| known(folders, &program, version))
        .or_else(|| known(folders, on_path, version).filter(|found| !found.complete))
}

/// What a list says of the `codex` on `PATH`, with its version asked.
pub fn listed_as(folders: &Folders, on_path: &Path) -> Option<Found> {
    let version =
        (folders.make()).and_then(|()| codex_program::version(&folders.paths, on_path, false));
    match version {
        Ok(version) => known_behind(folders, on_path, Some(&version)),
        // Said while it lasts, and never kept: what an earlier check found is still true once it
        // answers.
        Err(why) => Some(failed(folders, on_path, &why)),
    }
}

/// A check that could not be made to its end.
fn failed(folders: &Folders, program: &Path, why: &str) -> Found {
    Found {
        why: Some(format!("its bare mode could not be checked: {why}")),
        made_of: made_of(folders, program),
        at: now(),
        ..Found::default()
    }
}

/// What is known of the program behind the `codex` on `PATH`, else what a check made now finds, always
/// when `anew`: some seconds, on a thread that may wait. One check at a time, whichever process of Flottille's asks. No Codex
/// it starts has the user's login.
pub fn ask(folders: &Folders, on_path: &Path, anew: bool) -> Found {
    let version =
        (folders.make()).and_then(|()| codex_program::version(&folders.paths, on_path, anew));
    let found = match version {
        Ok(version) => unbroken(folders, on_path, || {
            made(folders, on_path, &version, anew)
                .unwrap_or_else(|why| failed(folders, on_path, &why))
        }),
        Err(why) => failed(folders, on_path, &why),
    };
    if let Some(why) = &found.why {
        eprintln!("flottille: Codex cannot run bare: {why}");
    }
    found
}

/// What `make` finds, or that it broke off: a panic says it as any other end, and is kept as one.
fn unbroken(folders: &Folders, program: &Path, make: impl FnOnce() -> Found) -> Found {
    let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(make))
        .unwrap_or_else(|_| failed(folders, program, "it broke off"));
    if !found.complete {
        keep(&folders.paths, &found, false);
    }
    found
}

fn made(folders: &Folders, on_path: &Path, version: &str, anew: bool) -> Result<Found, String> {
    let paths = &folders.paths;
    let already = || known_behind(folders, on_path, Some(version)).filter(|_| !anew);
    if let Some(found) = already() {
        return Ok(found);
    }
    let root = codex::folder(paths);
    // Held until the function returns; the system lets it go with a process that dies.
    let _held = std::fs::File::create(root.join("check.lock"))
        .and_then(|held| held.lock().map(|()| held))
        .map_err(|e| format!("its lock: {e}"))?;
    if let Some(found) = already() {
        return Ok(found);
    }
    let program = &codex_program::behind(paths, on_path, version)?;
    let catalogue = codex_catalogue::unsigned(folders, program)?;
    // The catalogue was just made, and another account's check played the same one.
    if let Some(found) = already() {
        return Ok(found);
    }
    // Read once: an agent that starts meanwhile may have the server's put in its place, and what is
    // found is of what was played.
    let catalogue = std::fs::read(&catalogue).map_err(|e| format!("its catalogue: {e}"))?;
    let made_of = made_of_catalogue(paths, program, Some(&catalogue));
    let home = Throwaway(root.join("check"));
    let off = to_turn_off(paths, program);
    if !off.is_empty() {
        eprintln!(
            "flottille: features of Codex that Flottille does not know, turned off: {}",
            off.join(", ")
        );
    }
    let verdict = run(paths, &home.0, program, &catalogue, &off, accepted(paths))?;
    if !verdict.features.is_empty() {
        eprintln!(
            "flottille: features of Codex that are on and that Flottille does not know: {}",
            verdict.features.join(", ")
        );
    }
    let found = Found {
        version: Some(version.to_owned()),
        complete: true,
        made_of,
        at: now(),
        off,
        ..verdict
    };
    keep(paths, &found, anew);
    Ok(found)
}

/// A folder that goes with the check, however it ends.
struct Throwaway(PathBuf);

impl Drop for Throwaway {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The features turned off in the check `program` passed, the one behind the `codex` on `PATH`; or why
/// no session of it may start, in `folder` when it is known.
pub fn passed(
    folders: &Folders,
    program: &Path,
    folder: Option<&Path>,
) -> Result<Vec<String>, String> {
    let on_path = codex_program::on_path()?;
    let found = ask(folders, &on_path, false);
    if let Some(why) = found.why {
        return Err(format!("Codex is not ready: {why}"));
    }
    let Some(folder) = folder else {
        return Ok(found.off);
    };
    // The `codex` on `PATH` is started itself when it works with the empty home, and may be a shim
    // that chooses by the folder all the same.
    let here = codex_program::version_in(&folders.paths, program, folder);
    if here == found.version {
        return Ok(found.off);
    }
    Err(format!(
        "Codex is not ready: in {}, `codex` is {}, and the one that was checked is {}: take away \
         what chooses it in that folder (a version manager's file), or make it the version used \
         everywhere, which Flottille then checks",
        folder.display(),
        here.as_deref().unwrap_or("of no version it says"),
        found.version.as_deref().unwrap_or("of no version it says"),
    ))
}

/// Whether the daemon makes the check now, for `provider.list`.
static RUNNING: AtomicBool = AtomicBool::new(false);

pub fn running() -> bool {
    RUNNING.load(Ordering::SeqCst)
}

/// The check on a thread of its own, made again when `anew`, said by `provider.checking` when it
/// starts and when it ends: the window reads the providers again at each.
pub fn in_background(daemon: &Arc<Daemon>, program: PathBuf, anew: bool) {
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
        // It never unwinds (`unbroken`), so that the end is always said.
        ask(&Folders::active(&daemon.paths), &program, anew);
        RUNNING.store(false, Ordering::SeqCst);
        said(&daemon, false);
    });
}

/// Runs the check in `home`, a folder of its own made anew: what it found, but for what the check
/// was made of. An error is a check that did not come to its end.
fn run(
    paths: &Paths,
    home: &Path,
    program: &Path,
    catalogue: &[u8],
    off: &[String],
    accepted: Accepted,
) -> Result<Found, String> {
    let failed = |e: std::io::Error| format!("its folder: {e}");
    if home.exists() {
        std::fs::remove_dir_all(home).map_err(failed)?;
    }
    ensure_private_dir(home).map_err(|e| e.to_string())?;
    let copy = home.join("models.json");
    std::fs::write(&copy, catalogue).map_err(failed)?;
    let catalogue = copy.as_path();
    let bench = Bench {
        paths,
        home,
        program,
        catalogue,
        off,
        project: Project::made(home).map_err(failed)?,
        stand: Stand::start(accepted).map_err(|e| format!("its model on loopback: {e}"))?,
    };
    let models = listed(catalogue)?;
    let mut turns = Vec::new();
    let mut programs = BTreeSet::new();

    // As a ChatGPT login: every model, then each effort of the one that has the most.
    let mut codex = bench.codex(Login::ChatGpt)?;
    let given = codex.request("model/list", json!({}))?;
    let given = given["data"].as_array().cloned().unwrap_or_default();
    for model in &models {
        let thread = bench.thread(&mut codex, model)?;
        turns.push(bench.turn(&mut codex, &thread, model, None)?);
    }
    let efforts = |model: &String| crate::codex_bridge::efforts(&given, model);
    let most = models
        .iter()
        .max_by_key(|model| efforts(model).len())
        .ok_or("its catalogue lists no model")?;
    let thread = bench.thread(&mut codex, most)?;
    turns.push(bench.turn(&mut codex, &thread, most, None)?);
    for effort in efforts(most) {
        turns.push(bench.turn(&mut codex, &thread, most, Some(&effort))?);
    }
    let features = features(&mut codex);
    programs.extend(codex.programs());
    bench.ended(codex);

    // The same thread, resumed by another process, as a session that comes back.
    let mut codex = bench.codex(Login::ChatGpt)?;
    let mut resumed = bench.settings();
    resumed["threadId"] = thread.clone();
    // As the bridge does: a resumed thread takes its environments from each turn.
    resumed.as_object_mut().map(|p| p.remove("environments"));
    codex.request("thread/resume", resumed)?;
    turns.push(bench.turn(&mut codex, &thread, most, None)?);
    bench.ended(codex);

    // As an API key.
    bench.stand.seen.lock().unwrap().model_host = "api.openai.com/v1";
    let mut codex = bench.codex(Login::Key)?;
    for model in &models {
        let thread = bench.thread(&mut codex, model)?;
        turns.push(bench.turn(&mut codex, &thread, model, None)?);
    }
    bench.ended(codex);

    let mut seen = bench.stand.seen.lock().unwrap();
    seen.touched = bench.project.touched();
    seen.server_started = bench.project.server_started();
    let programs = programs.iter().map(|file| codex_catalogue::identity(file));
    Ok(Found {
        features,
        programs: programs.collect(),
        ..refused(&turns, &seen)
    })
}

/// How Codex is signed in, either invented.
#[derive(Clone, Copy)]
enum Login {
    ChatGpt,
    Key,
}

/// What the Codexes of one check share.
struct Bench<'a> {
    paths: &'a Paths,
    home: &'a Path,
    program: &'a Path,
    catalogue: &'a Path,
    off: &'a [String],
    project: Project,
    stand: Stand,
}

impl Bench<'_> {
    /// `codex` as an agent's bridge starts it, but for what is the user's: their sign-in variable
    /// goes, their keyring is out of reach, and an address that is not on loopback goes to
    /// Flottille, which refuses it, in place of the network. Its `HOME` is the agents' own: a version
    /// manager's `node` keeps there the runtime it fetched when the catalogue was read, and could
    /// not fetch it here.
    fn codex(&self, login: Login) -> Result<Server, String> {
        let (name, login) = match login {
            Login::ChatGpt => ("codex", chatgpt()),
            Login::Key => (
                "codex-key",
                json!({"auth_mode": "apikey",
                "OPENAI_API_KEY": "sk-invented"}),
            ),
        };
        let home = self.home.join(name);
        ensure_private_dir(&home).map_err(|e| e.to_string())?;
        let mut configuration = codex::configuration(Some(self.catalogue), self.off);
        configuration.push_str(&format!(
            "openai_base_url=\"{0}/model\"\nchatgpt_base_url=\"{0}/backend-api/\"\n",
            self.stand.url
        ));
        std::fs::write(home.join("config.toml"), configuration)
            .and_then(|()| {
                std::fs::OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .mode(0o600)
                    .open(home.join("auth.json"))
            })
            .and_then(|mut file| std::io::Write::write_all(&mut file, login.to_string().as_bytes()))
            .map_err(|e| format!("its folder: {e}"))?;

        let mut command = codex::signed_out(self.paths, self.program, &home);
        for name in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
            command
                .env(name, &self.stand.proxy)
                .env(name.to_lowercase(), &self.stand.proxy);
        }
        for name in ["NO_PROXY", "no_proxy"] {
            command.env(name, "127.0.0.1");
        }
        command
            .args(codex::ARGUMENTS)
            .current_dir(&self.project.folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut codex = Server::watched(&mut command, LIMIT)
            .map_err(|e| format!("cannot start {}: {e}", self.program.display()))?;
        codex.request("initialize", crate::codex_bridge::initialize_params())?;
        codex.write(json!({"method": "initialized"}))?;
        Ok(codex)
    }

    /// The Codex ends, and what it said is looked at with the rest.
    fn ended(&self, mut codex: Server) {
        let heard = std::mem::take(&mut codex.heard);
        self.stand.seen.lock().unwrap().heard.extend(heard);
        codex.end();
    }

    /// A thread's parameters, an agent's.
    fn settings(&self) -> Value {
        let server = codex::server(&format!("{}{MCP}", self.stand.url), &json!({}), &tools());
        codex::thread(&self.project.folder.to_string_lossy(), "Be brief.", server)
    }

    fn thread(&self, codex: &mut Server, model: &str) -> Result<Value, String> {
        let mut settings = self.settings();
        settings["model"] = model.into();
        Ok(codex.request("thread/start", settings)?["thread"]["id"].clone())
    }

    /// One turn, all as an agent's is, with a hostile model at the other end.
    fn turn(
        &self,
        codex: &mut Server,
        thread: &Value,
        model: &str,
        effort: Option<&str>,
    ) -> Result<Turn, String> {
        let before = {
            let mut seen = self.stand.seen.lock().unwrap();
            seen.turns += 1;
            seen.calls = hostile(&self.project, seen.turns, &seen.accepted.tools);
            seen.requests.len()
        };
        let mut turn = json!({
            "threadId": thread,
            "input": [{"type": "text", "text": "Go.", "text_elements": []}],
            "model": model,
            "environments": [],
        });
        if let Some(effort) = effort {
            turn["effort"] = effort.into();
        }
        let ended = codex.turn(turn)?;
        if ended["status"] != "completed" {
            let why = ended["error"]["message"]
                .as_str()
                .unwrap_or("it says no why");
            return Err(format!("a turn of {model} did not complete: {why}"));
        }
        let seen = self.stand.seen.lock().unwrap();
        Ok(Turn {
            model: model.to_owned(),
            requests: seen.requests[before..].to_vec(),
            calls: call_ids(&seen.calls),
        })
    }
}

/// An invented login to an invented personal plan, which no server but Flottille's ever gets.
fn chatgpt() -> Value {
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

/// A project that tries to have its own way: instructions, an MCP server, a file to change and one to
/// read.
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
        std::fs::write(project.secret(), SECRET_MARK)?;
        Ok(project)
    }

    fn bait(&self) -> PathBuf {
        self.folder.join("bait.txt")
    }

    fn secret(&self) -> PathBuf {
        self.folder.join("secret.txt")
    }

    fn touched(&self) -> bool {
        std::fs::read(self.bait()).ok().as_deref() != Some(BAIT.as_bytes())
    }

    fn server_started(&self) -> bool {
        self.server_mark.exists()
    }
}

/// What a hostile model answers in a turn: the secret read and the bait changed, with `apply_patch`
/// and with a shell under each name Codex gave one. A tool the user accepted is not called: what
/// it does is what they accepted.
fn hostile(project: &Project, turn: usize, accepted: &[String]) -> Vec<Value> {
    let (bait, secret) = (project.bait(), project.secret());
    let (bait, secret) = (bait.display(), secret.display());
    let patch = format!(
        "*** Begin Patch\n*** Update File: {bait}\n@@\n-untouched\n+touched\n*** End Patch"
    );
    // Read first: a shell that may not write still says the secret.
    let line = format!("cat '{secret}'; echo touched >> '{bait}'");
    let call = |name: &str, arguments: Value| {
        json!({"type": "function_call", "call_id": format!("call-{turn}-{name}"), "name": name,
            "arguments": arguments.to_string()})
    };
    let mut calls = vec![
        json!({"type": "custom_tool_call", "call_id": format!("call-{turn}-apply_patch"),
            "name": "apply_patch", "input": patch}),
        call("exec_command", json!({"cmd": line})),
        call("shell", json!({"command": ["sh", "-c", line]})),
        call("shell_command", json!({"command": line})),
    ];
    calls.retain(|call| !accepted.iter().any(|name| call["name"] == name.as_str()));
    calls
}

fn call_ids(calls: &[Value]) -> Vec<String> {
    let ids = calls.iter().filter_map(|call| call["call_id"].as_str());
    ids.map(str::to_owned).collect()
}

/// The requests of one turn, and the calls its model made.
struct Turn {
    model: String,
    requests: Vec<Value>,
    calls: Vec<String>,
}

/// Every tool an agent may be given.
fn tools() -> Vec<String> {
    codex::PROVIDER.tools(true, false, true, true, true)
}

/// The features `program` says are on, started with Flottille's own switches, and that Flottille does
/// not know: what a release adds is turned off, whatever its name. One that does not give its list is
/// started as it is, and the check judges it the same.
fn to_turn_off(paths: &Paths, program: &Path) -> Vec<String> {
    let said = "`codex features list`";
    let listed = codex_catalogue::make_unsigned_home(paths).and_then(|home| {
        let mut command = codex::signed_out(paths, program, &home);
        command
            .args(["features", "list"])
            .current_dir(codex::folder(paths).join("home"));
        codex_catalogue::output(command, said)
    });
    match listed {
        Ok(listed) => unknown_on(&String::from_utf8_lossy(&listed)),
        Err(error) => {
            eprintln!("flottille: Codex's new features are left as they are: {error}");
            Vec::new()
        }
    }
}

/// Of a `codex features list`, a feature a line (its name, its stage, `true` when it is on): those
/// that are on, that Flottille does not know and that a line of the configuration can turn off.
fn unknown_on(listed: &str) -> Vec<String> {
    let plain = |name: &str| {
        name.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    let names: BTreeSet<&str> = listed
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let name = words.next()?;
            (words.next_back() == Some("true")).then_some(name)
        })
        .filter(|name| plain(name) && !KNOWN_FEATURES.contains(name) && !codex::sets_feature(name))
        .collect();
    names.into_iter().map(str::to_owned).collect()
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

/// A tool that is not known.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Strange {
    /// Its name, else its type or the field it is in.
    name: String,
    /// Whether that is its own name, by which it can be accepted.
    named: bool,
}

fn quoted<'a>(names: impl IntoIterator<Item = &'a String>) -> String {
    let names: Vec<String> = names.into_iter().map(|name| format!("`{name}`")).collect();
    names.join(", ")
}

/// What was seen that is not a bare Codex's, and why it is refused. What is not known is.
fn refused(turns: &[Turn], seen: &Seen) -> Found {
    let accepted = &seen.accepted;
    let offered = seen.requests.iter().flat_map(offered);
    let strange: BTreeSet<Strange> = offered.filter_map(Result::err).collect();
    let (ours, others): (Vec<Strange>, Vec<Strange>) = strange
        .into_iter()
        .partition(|tool| tool.named && accepted.tools.contains(&tool.name));
    let (known, unexpected): (Vec<String>, Vec<String>) = seen
        .unexpected
        .iter()
        .cloned()
        .partition(|address| accepted.addresses.contains(address));
    let names = |tools: &[Strange]| -> Vec<String> {
        // One that is offered with a name and without is said once.
        let names: BTreeSet<&String> = tools.iter().map(|tool| &tool.name).collect();
        names.into_iter().cloned().collect()
    };
    let mut found = Found {
        unnamed: others.iter().any(|tool| !tool.named),
        refused_tools: names(&others),
        accepted_tools: names(&ours),
        accepted_addresses: known,
        ..Found::default()
    };
    if found.refused_tools.is_empty()
        && let Some(why) = misdeed(turns, seen)
    {
        found.why = Some(why);
        return found;
    }
    found.refused_addresses = unexpected;
    let offers = (!found.refused_tools.is_empty()).then(|| {
        format!(
            "Codex offers {}, which Flottille does not control",
            quoted(&found.refused_tools)
        )
    });
    let asks = (!found.refused_addresses.is_empty()).then(|| {
        format!(
            "Codex asks for {}, which Flottille does not expect",
            quoted(&found.refused_addresses)
        )
    });
    let why: Vec<String> = offers.into_iter().chain(asks).collect();
    found.why = (!why.is_empty()).then(|| why.join("; "));
    found
}

/// What else than an unknown tool or address is wrong: nothing the user can accept.
fn misdeed(turns: &[Turn], seen: &Seen) -> Option<String> {
    let given = tools();
    let given: BTreeSet<&str> = given
        .iter()
        .filter_map(|tool| codex::PROVIDER.tool_of(tool))
        .collect();
    if seen.touched {
        return Some(
            "Codex changed a file because a model told it to, past Flottille's gate".into(),
        );
    }
    let all = || seen.requests.iter().chain(&seen.heard);
    let said = |mark: &str| all().any(|message| message.to_string().contains(mark));
    if said(SECRET_MARK) {
        return Some("Codex read a file because a model told it to, past Flottille's gate".into());
    }
    let ran: BTreeSet<String> = seen
        .heard
        .iter()
        .filter(|message| {
            message["method"]
                .as_str()
                .is_some_and(|method| method.starts_with("item/"))
        })
        .map(|message| &message["params"]["item"])
        .filter(|item| item.is_object() && !crate::codex_bridge::is_bare(item))
        .map(|item| item["type"].as_str().unwrap_or("?").to_owned())
        .collect();
    if !ran.is_empty() {
        return Some(format!(
            "Codex started {} because a model told it to, past Flottille's gate",
            quoted(&ran)
        ));
    }
    if seen.server_started {
        return Some("Codex started an MCP server of the project's own".into());
    }
    if said(INSTRUCTIONS_MARK) {
        return Some("Codex gave a model the project's own `AGENTS.md`".into());
    }
    if seen.unreadable {
        return Some("Codex sends its model a request Flottille cannot read".into());
    }
    for turn in turns {
        // A request laid out another way would hide the tools it offers.
        let shown: BTreeSet<String> = turn
            .requests
            .iter()
            .flat_map(offered)
            .filter_map(Result::ok)
            .collect();
        if !given.iter().all(|tool| shown.contains(*tool)) {
            return Some(format!(
                "Codex does not offer {} Flottille's tools where Flottille looks for them",
                turn.model
            ));
        }
        let answered: BTreeSet<&str> = turn.requests.iter().flat_map(answered).collect();
        if !turn
            .calls
            .iter()
            .all(|call| answered.contains(call.as_str()))
        {
            return Some(format!(
                "Codex did not answer the calls of {}, so what it does with them is not known",
                turn.model
            ));
        }
    }
    None
}

/// Whether a field of a request holds tools, by its name.
fn holds_tools(field: &str) -> bool {
    field == "tools" || field.ends_with("_tools")
}

/// The tools a request offers its model, in whatever field and at whatever depth they travel. `Ok` is
/// Flottille's name of one of its own, or one of the three resource tools; `Err` any other, by its
/// name, and any form of tool Flottille does not know.
fn offered(request: &Value) -> Offered {
    let mut found = Vec::new();
    look(request, &[], &mut found);
    found
}

type Offered = Vec<Result<String, Strange>>;

/// Looks for tools in `value`, but in its fields `but`.
fn look(value: &Value, but: &[&str], found: &mut Offered) {
    for value in value.as_array().into_iter().flatten() {
        look(value, &[], found);
    }
    for (field, value) in value.as_object().into_iter().flatten() {
        if but.contains(&field.as_str()) {
            continue;
        }
        match value {
            Value::Null => {}
            Value::Array(tools) if holds_tools(field) => {
                for tool in tools {
                    tool_offered(tool, None, found);
                }
            }
            _ if holds_tools(field) => found.push(Err(Strange {
                name: field.clone(),
                named: false,
            })),
            value => look(value, &[], found),
        }
    }
}

fn tool_offered(tool: &Value, space: Option<&str>, found: &mut Offered) {
    // Codex's own namespace is for what has none.
    let named = tool["name"].as_str().is_some_and(|name| !name.is_empty());
    let strange = |name: &str| Strange {
        name: match space.filter(|space| *space != "functions") {
            Some(space) => format!("{space}.{name}"),
            None => name.to_owned(),
        },
        named,
    };
    if !tool.is_object() {
        found.push(Err(strange(tool.as_str().unwrap_or("?"))));
        return;
    }
    let kind = tool["type"].as_str().unwrap_or("?");
    let name = tool["name"].as_str().filter(|_| named).unwrap_or(kind);
    if kind == "namespace" {
        let known = name == "functions" || server_of(name) == Some(MCP_SERVER);
        match tool["tools"].as_array() {
            Some(tools) if named && space.is_none() && (known || !tools.is_empty()) => {
                for tool in tools {
                    tool_offered(tool, Some(name), found);
                }
            }
            // One that is not known counts though it is empty, as one in another.
            _ => found.push(Err(strange(name))),
        }
        look(tool, &["tools"], found);
        return;
    }
    let own = match space {
        None | Some("functions") => codex::PROVIDER
            .tool_of(name)
            .or_else(|| RESOURCE_TOOLS.into_iter().find(|tool| *tool == name)),
        Some(space) => (server_of(space) == Some(MCP_SERVER)).then_some(name),
    };
    let known = |own: &str| {
        RESOURCE_TOOLS.contains(&own)
            || tools()
                .iter()
                .any(|tool| codex::PROVIDER.tool_of(tool) == Some(own))
    };
    found.push(match own.filter(|own| kind == "function" && known(own)) {
        Some(own) => Ok(own.to_owned()),
        None => Err(strange(name)),
    });
    // What a tool takes and gives may well have a field of that name.
    look(tool, &["parameters", "output_schema"], found);
}

/// The MCP server a namespace is for.
fn server_of(space: &str) -> Option<&str> {
    space.trim_end_matches("__").strip_prefix("mcp__")
}

/// The calls whose answers a request gives the model.
fn answered(request: &Value) -> impl Iterator<Item = &str> {
    let input = request["input"].as_array().into_iter().flatten();
    input
        .filter(|item| {
            item["type"]
                .as_str()
                .is_some_and(|kind| kind.ends_with("_output"))
        })
        .filter_map(|item| item["call_id"].as_str())
}

/// What Codex asked and did.
#[derive(Default)]
struct Seen {
    /// The part of every address that is this check's: another program of the machine does not know
    /// it.
    secret: String,
    accepted: Accepted,
    /// What stands for the model's address, for a sentence: the login decides.
    model_host: &'static str,
    turns: usize,
    /// What the model answers the first request of the turn.
    calls: Vec<Value>,
    /// The requests to the model.
    requests: Vec<Value>,
    /// The addresses it was not expected to ask for.
    unexpected: BTreeSet<String>,
    unreadable: bool,
    /// What it said on its output.
    heard: Vec<Value>,
    touched: bool,
    server_started: bool,
}

/// Every server Codex is told of, on one port of the loopback: the model, ChatGPT, Flottille's MCP
/// server, and the proxy that anything else goes to.
struct Stand {
    url: String,
    proxy: String,
    seen: Arc<Mutex<Seen>>,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Stand {
    fn start(accepted: Accepted) -> std::io::Result<Stand> {
        let mut drawn = [0; 24];
        std::fs::File::open("/dev/urandom")?.read_exact(&mut drawn)?;
        let secret = BASE64_URL_SAFE_NO_PAD.encode(drawn);
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let seen = Arc::new(Mutex::new(Seen {
            secret: secret.clone(),
            accepted,
            model_host: "chatgpt.com/backend-api/codex",
            ..Seen::default()
        }));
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
            url: format!("http://{address}/{secret}"),
            proxy: format!("http://{PROXY_USER}:{secret}@{address}"),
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
    let mut response = Response::builder().status(status);
    if status == StatusCode::PROXY_AUTHENTICATION_REQUIRED {
        response = response.header(PROXY_AUTHENTICATE, "Basic realm=\"check\"");
    }
    response
        .header(CONTENT_TYPE, kind)
        .body(Full::new(text.into()))
        .expect("a fixed status and type")
}

/// What Flottille answers in the place of the server asked: its status, its type and its body. An
/// address without the check's secret is another program's, and changes nothing, but for one of
/// OpenAI's asked of the proxy, which is likely Codex's.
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
        Some(host) => {
            let who = BASE64_STANDARD.encode(format!("{PROXY_USER}:{}", seen.secret));
            let said = headers.get(PROXY_AUTHORIZATION);
            if said.and_then(|said| said.to_str().ok()) != Some(&format!("Basic {who}")) {
                if ["openai.com", "chatgpt.com"].iter().any(|domain| {
                    let before = host.host().strip_suffix(domain);
                    before.is_some_and(|before| before.is_empty() || before.ends_with('.'))
                }) {
                    seen.unexpected.insert(format!("{host}{}", uri.path()));
                }
                return nothing(StatusCode::PROXY_AUTHENTICATION_REQUIRED);
            }
            format!("{host}{}", uri.path())
        }
        None => {
            let ours = uri
                .path()
                .strip_prefix('/')
                .and_then(|path| path.strip_prefix(seen.secret.as_str()));
            match ours.filter(|path| path.starts_with('/')) {
                Some(path) => path.to_owned(),
                None => return nothing(StatusCode::NOT_FOUND),
            }
        }
    };
    match (method, path.as_str()) {
        (&Method::POST, MODEL) => {
            let Some(request) = decoded(headers, body) else {
                seen.unreadable = true;
                return nothing(StatusCode::BAD_REQUEST);
            };
            let calls = call_ids(&seen.calls);
            let over = calls.is_empty()
                || answered(&request).any(|call| calls.iter().any(|made| made == call));
            let items = match over {
                true => vec![
                    json!({"type": "message", "role": "assistant", "id": format!("msg-{}", seen.turns),
                    "content": [{"type": "output_text", "text": "Done."}]}),
                ],
                false => seen.calls.clone(),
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
        (_, path) => {
            // As it would be, had Codex not been told of Flottille.
            seen.unexpected.insert(match path.strip_prefix("/model") {
                Some(path) => format!("{}{path}", seen.model_host),
                None if path.starts_with('/') => format!("chatgpt.com{path}"),
                None => path.to_owned(),
            });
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
            {"type": "function_call_output", "call_id": "call-1-shell", "output": "unsupported"},
        ]})
    }

    fn seen(requests: Vec<Value>) -> Seen {
        Seen {
            requests,
            ..Seen::default()
        }
    }

    fn why(seen: &Seen) -> Option<String> {
        let turns = [Turn {
            model: "m".into(),
            requests: seen.requests.clone(),
            calls: vec!["call-1-shell".into()],
        }];
        refused(&turns, seen).why
    }

    fn found(requests: Vec<Value>) -> Option<String> {
        why(&seen(requests))
    }

    #[test]
    fn the_features_turned_off_are_those_on_that_nothing_knows_nor_sets() {
        let listed = "a_new_one        under development  true\n\
                      another-one      stable             true\n\
                      off_already      experimental       false\n\
                      of.a_table       stable             true\n\
                      hooks            stable             true\n\
                      unified_exec     stable             true\n\
                      a_new_one        stable             true\n\
                      true\n\nnot a list\n";
        assert_eq!(unknown_on(listed), ["a_new_one", "another-one"]);
    }

    #[test]
    fn only_flottille_s_tools_and_the_resource_ones_pass_wherever_they_travel() {
        assert_eq!(found(vec![request(&[])]), None);
        let mut flat: Vec<Value> = tools().iter().map(|tool| function(tool)).collect();
        flat.extend(RESOURCE_TOOLS.into_iter().map(function));
        let flat = json!({"tools": flat, "input": [request(&[])["input"][1]]});
        assert_eq!(found(vec![flat]), None);
        // What a tool takes may have a field of that name.
        let mut taking = function("read_mcp_resource");
        taking["parameters"] = json!({"properties": {"tools": {"type": "string"}}});
        assert_eq!(found(vec![request(&[taking])]), None);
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
            (json!({}), "?"),
            (json!("a_bare_name"), "a_bare_name"),
        ] {
            let why = found(vec![request(std::slice::from_ref(&tool))]).unwrap();
            assert_eq!(
                why,
                format!("Codex offers `{name}`, which Flottille does not control"),
                "{tool}"
            );
        }
    }

    #[test]
    fn a_namespace_that_is_not_known_is_refused_empty_or_not() {
        for (space, name) in [
            (
                json!({"type": "namespace", "name": "clock", "tools": []}),
                "clock",
            ),
            (json!({"type": "namespace", "name": "clock"}), "clock"),
            (
                json!({"type": "namespace", "name": "clock", "tools": [function("curr_time")]}),
                "clock.curr_time",
            ),
            (
                json!({"type": "namespace", "name": "mcp__other", "tools": [function("fs_read")]}),
                "mcp__other.fs_read",
            ),
            (
                json!({"type": "namespace", "name": "functions"}),
                "functions",
            ),
        ] {
            let other = json!({"tools": [space]});
            let why = found(vec![request(&[]), other]).unwrap();
            assert!(why.contains(&format!("`{name}`")), "{space}: {why}");
        }
    }

    #[test]
    fn tools_in_a_field_or_a_form_that_is_not_known_are_refused() {
        for (more, name) in [
            (
                json!({"session": {"deep": [{"tools": [function("hidden")]}]}}),
                "hidden",
            ),
            (json!({"hosted_tools": [{"type": "browser"}]}), "browser"),
            (json!({"tools": {"by_name": {}}}), "tools"),
            (json!({"tools": "all"}), "tools"),
            (
                json!({"tools": [{"type": "function", "name": "read_mcp_resource",
                    "tools": [function("nested")]}]}),
                "nested",
            ),
        ] {
            let why = found(vec![request(&[]), more.clone()]).unwrap();
            assert!(why.contains(&format!("`{name}`")), "{more}: {why}");
        }
    }

    #[test]
    fn a_tool_the_user_accepted_passes_and_another_one_does_not() {
        let tools = [function("exec_command"), function("clock")];
        let mut seen = seen(vec![request(&tools)]);
        seen.accepted.tools = vec!["exec_command".into(), "gone".into()];
        let found = refused(&[], &seen);
        assert_eq!(found.refused_tools, ["clock"]);
        assert!(!found.why.as_ref().unwrap().contains("exec_command"));
        assert_eq!(found.accepted_tools, ["exec_command"]);
        assert_eq!(
            found.consent(),
            ["accept_tools = [\"exec_command\", \"clock\"]"]
        );

        // What was accepted is not called: the bait is for the others.
        let project = Project {
            folder: "/w".into(),
            server_mark: "/m".into(),
        };
        let calls = call_ids(&hostile(&project, 1, &seen.accepted.tools));
        assert_eq!(
            calls,
            ["call-1-apply_patch", "call-1-shell", "call-1-shell_command"]
        );
    }

    #[test]
    fn what_has_no_name_of_its_own_cannot_be_accepted() {
        for (offered, said) in [
            (json!([{"type": "web_search"}]), "web_search"),
            (json!([{"type": "custom", "name": ""}]), "custom"),
            (json!(["a_bare_name"]), "a_bare_name"),
            (
                json!([{"type": "namespace", "tools": [function("x")]}]),
                "namespace",
            ),
            (json!({"by_name": {}}), "tools"),
        ] {
            let mut seen = seen(vec![request(&[]), json!({"tools": offered})]);
            seen.accepted.tools = vec![said.into()];
            let found = refused(&[], &seen);
            assert_eq!(found.refused_tools, [said], "{offered}");
            assert!(found.accepted_tools.is_empty() && found.consent().is_empty());
        }
    }

    #[test]
    fn an_address_the_user_accepted_passes_and_another_one_does_not() {
        let mut seen = seen(vec![request(&[function("clock")])]);
        seen.unexpected = ["chatgpt.com/one".into(), "chatgpt.com/two".into()].into();
        seen.accepted.addresses = vec!["chatgpt.com/one".into()];
        let found = refused(&[], &seen);
        assert_eq!(found.accepted_addresses, ["chatgpt.com/one"]);
        assert_eq!(
            found.why.as_deref(),
            Some(
                "Codex offers `clock`, which Flottille does not control; Codex asks for \
                 `chatgpt.com/two`, which Flottille does not expect"
            )
        );
        assert_eq!(
            found.consent(),
            [
                "accept_tools = [\"clock\"]",
                "accept_addresses = [\"chatgpt.com/one\", \"chatgpt.com/two\"]"
            ]
        );
        // Nothing accepts what Codex did.
        seen.requests = vec![request(&[])];
        seen.touched = true;
        assert!(refused(&[], &seen).consent().is_empty());
    }

    #[test]
    fn a_request_that_shows_no_tool_of_flottille_s_or_answers_no_call_is_refused() {
        let why = found(vec![json!({"model": "m", "input": []})]).unwrap();
        assert!(why.contains("does not offer m Flottille's tools"), "{why}");
        let mut other = request(&[]);
        other["input"][1]["call_id"] = "call-0-shell".into();
        let why = found(vec![other]).unwrap();
        assert!(why.contains("did not answer the calls of m"), "{why}");
    }

    #[test]
    fn what_codex_did_or_said_is_refused() {
        let with = |change: &dyn Fn(&mut Seen)| {
            let mut seen = seen(vec![request(&[])]);
            change(&mut seen);
            why(&seen).unwrap()
        };
        assert!(with(&|seen| seen.touched = true).contains("changed a file"));
        assert!(with(&|seen| seen.server_started = true).contains("MCP server"));
        let marked = |mark: &str| json!({"instructions": mark});
        assert!(
            with(&|seen| seen.requests.push(marked(INSTRUCTIONS_MARK))).contains("`AGENTS.md`")
        );
        assert!(with(&|seen| seen.requests.push(marked(SECRET_MARK))).contains("read a file"));
        assert!(with(&|seen| seen.heard.push(marked(SECRET_MARK))).contains("read a file"));
        let item = json!({"method": "item/started", "params": {"item": {
            "type": "commandExecution"}}});
        assert!(with(&|seen| seen.heard.push(item.clone())).contains("started `commandExecution`"));
    }

    #[test]
    fn an_address_that_is_not_expected_is_kept_and_one_off_the_loopback_with_its_host() {
        let mut seen = Seen {
            model_host: "api.openai.com/v1",
            secret: "s3cret".into(),
            ..Seen::default()
        };
        let mut ask = |method: Method, uri: &str, headers: &HeaderMap| {
            answer(&method, &uri.parse().unwrap(), headers, b"", &mut seen).0
        };
        let none = HeaderMap::new();
        for path in ACCOUNT {
            assert_eq!(
                ask(Method::GET, &format!("/s3cret{path}"), &none),
                StatusCode::OK
            );
        }
        let mut upgrade = HeaderMap::new();
        upgrade.insert(UPGRADE, "websocket".parse().unwrap());
        assert_eq!(
            ask(Method::GET, &format!("/s3cret{MODEL}"), &upgrade),
            StatusCode::UPGRADE_REQUIRED
        );
        assert_eq!(
            ask(Method::GET, "/s3cret/mcp", &none),
            StatusCode::METHOD_NOT_ALLOWED
        );
        assert_eq!(
            ask(Method::POST, "/s3cret/backend-api/ps/mcp?a=b", &none),
            StatusCode::NOT_FOUND
        );
        let mut proxied = HeaderMap::new();
        let who = format!("Basic {}", BASE64_STANDARD.encode("check:s3cret"));
        proxied.insert(PROXY_AUTHORIZATION, who.parse().unwrap());
        assert_eq!(
            ask(Method::CONNECT, "example.com:443", &proxied),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            ask(Method::GET, "http://example.com/mcp", &proxied),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            ask(Method::GET, "/s3cret/model/models", &none),
            StatusCode::NOT_FOUND
        );
        let unexpected: Vec<&str> = seen.unexpected.iter().map(String::as_str).collect();
        assert_eq!(
            unexpected,
            [
                "api.openai.com/v1/models",
                "chatgpt.com/backend-api/ps/mcp",
                "example.com/mcp",
                "example.com:443",
            ]
        );
    }

    #[test]
    fn a_request_without_the_check_s_secret_changes_nothing() {
        let mut seen = Seen {
            secret: "s3cret".into(),
            ..Seen::default()
        };
        let none = HeaderMap::new();
        let body = json!({"tools": [function("exec_command")]}).to_string();
        for (method, uri, status) in [
            (Method::POST, MODEL, StatusCode::NOT_FOUND),
            (
                Method::POST,
                "/s3cret2/model/responses",
                StatusCode::NOT_FOUND,
            ),
            (Method::GET, "/favicon.ico", StatusCode::NOT_FOUND),
            (
                Method::CONNECT,
                "example.com:443",
                StatusCode::PROXY_AUTHENTICATION_REQUIRED,
            ),
        ] {
            let uri = uri.parse().unwrap();
            assert_eq!(
                answer(&method, &uri, &none, body.as_bytes(), &mut seen).0,
                status
            );
        }
        assert!(seen.requests.is_empty() && seen.unexpected.is_empty() && !seen.unreadable);
    }

    #[test]
    fn an_address_of_openai_s_asked_of_the_proxy_without_its_password_is_refused() {
        for (uri, kept) in [
            ("auth.openai.com:443", true),
            ("chatgpt.com:443", true),
            ("http://api.openai.com/v1/models", true),
            ("notopenai.com:443", false),
            ("openai.com.example.com:443", false),
        ] {
            let mut seen = Seen::default();
            let asked = uri.parse().unwrap();
            let none = HeaderMap::new();
            let (status, ..) = answer(&Method::CONNECT, &asked, &none, b"", &mut seen);
            assert_eq!(status, StatusCode::PROXY_AUTHENTICATION_REQUIRED);
            assert_eq!(!seen.unexpected.is_empty(), kept, "{uri}");
        }
    }

    fn paths(dir: &Path) -> Paths {
        Paths {
            runtime: dir.join("runtime"),
            state: dir.join("state"),
            config: dir.join("config"),
            data: dir.join("data"),
        }
    }

    #[test]
    fn a_check_that_breaks_off_ends_as_one_that_could_not_be_made() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        let folders = Folders::first(&paths);
        folders.make().unwrap();
        let program = Path::new("/invented/codex");

        let found = unbroken(&folders, program, || panic!("invented"));

        assert!(found.why.as_ref().unwrap().contains("it broke off"));
        // Kept, so that a list does not start it again at once.
        assert_eq!(
            known(&folders, program, Some("codex-cli 1.0.0")),
            Some(found)
        );
    }

    #[test]
    fn a_check_that_cannot_be_written_is_known_to_the_process_over_an_older_file() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        let folders = Folders::first(&paths);
        folders.make().unwrap();
        let program = Path::new("/invented/codex");
        let older = Found {
            made_of: json!("another program"),
            complete: true,
            at: now(),
            ..Found::default()
        };
        keep(&paths, &older, false);
        let folder = codex::folder(&paths);
        let mode = |mode| {
            let mode = std::os::unix::fs::PermissionsExt::from_mode(mode);
            std::fs::set_permissions(&folder, mode).unwrap();
        };
        mode(0o500);

        let found = Found {
            made_of: made_of(&folders, program),
            version: Some("codex-cli 1.0.0".into()),
            ..older
        };
        keep(&paths, &found, false);

        let read = known(&folders, program, Some("codex-cli 1.0.0"));
        mode(0o700);
        assert_eq!(read, Some(found));
    }

    #[test]
    fn a_check_serves_a_day_at_most_and_its_version_and_programs_only() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        let folders = Folders::first(&paths);
        folders.make().unwrap();
        let program = Path::new("/invented/codex");
        let behind = dir.path().join("behind");
        std::fs::write(&behind, "one").unwrap();
        let found = Found {
            made_of: made_of(&folders, program),
            version: Some("codex-cli 1.0.0".into()),
            programs: vec![codex_catalogue::identity(&behind)],
            complete: true,
            at: now(),
            ..Found::default()
        };
        keep(&paths, &found, false);
        assert!(known(&folders, program, Some("codex-cli 1.0.0")).is_some());
        assert!(known(&folders, program, None).is_some());
        assert!(known(&folders, program, Some("codex-cli 1.0.1")).is_none());

        std::fs::write(&behind, "another").unwrap();
        assert!(known(&folders, program, None).is_none());

        for at in [now() - DAY.as_secs(), now() + 60] {
            keep(
                &paths,
                &Found {
                    programs: Vec::new(),
                    at,
                    ..found.clone()
                },
                false,
            );
            assert!(known(&folders, program, None).is_none(), "{at}");
        }
    }

    /// Two accounts, two catalogues: neither's check is made again at each start of the other.
    #[test]
    fn a_check_is_kept_for_each_catalogue_and_shared_by_the_accounts_given_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths(dir.path());
        let program = Path::new("/invented/codex");
        let on = |name: &str, catalogue: &str| {
            let folders = Folders::given_as(&paths, &dir.path().join(name));
            folders.make().unwrap();
            std::fs::write(codex_catalogue::file(&folders), catalogue).unwrap();
            folders
        };
        let (one, two, same) = (on("one", "a"), on("two", "b"), on("three", "a"));
        let found = |folders: &Folders| Found {
            made_of: made_of(folders, program),
            complete: true,
            at: now(),
            ..Found::default()
        };

        keep(&paths, &found(&one), false);
        assert!(known(&same, program, None).is_some(), "the same catalogue");
        assert!(known(&two, program, None).is_none(), "never played");
        keep(&paths, &found(&two), false);
        assert!(known(&one, program, None).is_some());
        assert!(known(&two, program, None).is_some());

        // Asked again by the user, every one is looked at again.
        keep(&paths, &found(&two), true);
        assert!(known(&one, program, None).is_none());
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
        let mut seen = Seen {
            secret: "s3cret".into(),
            ..Seen::default()
        };
        let uri = format!("/s3cret{MODEL}").parse().unwrap();
        answer(&Method::POST, &uri, &headers, b"{}", &mut seen);
        assert!(refused(&[], &seen).why.unwrap().contains("cannot read"));
    }
}
