//! The start check of Codex's bare mode (`docs/agents.md`, "The start check"). No version of Codex
//! is known to be bare: what tells is what it offers a model. The installed `codex` is started as
//! an agent's is, in a throwaway `CODEX_HOME`, with an invented login and every address it is told
//! of on loopback, where Flottille answers as the model: a hostile one. It passes only when it
//! offers Flottille's tools and nothing it does not know, does nothing of what the model asks, and
//! asks for no address Flottille does not expect. It costs no token and never sees the user's login.

use std::collections::BTreeSet;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use base64::Engine;
use base64::prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD};
use flottille_core::paths::{Paths, ensure_private_dir};
use hyper::header::UPGRADE;
use hyper::{HeaderMap, Method, StatusCode};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::bare_check::{
    self, Answer, BAIT, Found, Host, MCP, Offered, SECRET_MARK, Seen, Stand, StartCheck, Throwaway,
    Turn, decoded, nothing, quoted,
};
use crate::codex::Folders;
use crate::codex_bridge::{RESOURCE_TOOLS, Server};
use crate::codex_catalogue::now;
use crate::{codex, codex_catalogue, codex_program};

pub static START_CHECK: StartCheck = StartCheck {
    ask: |paths, account, on_path, anew| ask(&on(paths, account), on_path, anew),
    listed: |paths, account, on_path| listed_as(&on(paths, account), on_path),
    known: |paths, account, on_path| known_behind(&on(paths, account), on_path, None),
};

static HOST: Host = Host {
    provider: &codex::PROVIDER,
    others: &RESOURCE_TOOLS,
    domains: &["openai.com", "chatgpt.com"],
    asked,
    address,
    offered,
    answers,
};

fn offered(request: &Value) -> Offered {
    bare_check::offered(&HOST, request)
}

fn answers(request: &Value) -> Vec<String> {
    answered(request).map(str::to_owned).collect()
}

fn on(paths: &Paths, account: &str) -> Folders {
    Folders::on(paths, Some(account)).unwrap_or_else(|_| Folders::first(paths))
}

/// Raised when the check itself looks at something more: what an older one found is made again.
const REVISION: u32 = 4;
/// How long each Codex of a check may take: a second or two on a machine at rest.
const LIMIT: Duration = Duration::from_secs(60);

const MODEL: &str = "/model/responses";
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

fn kept_file(paths: &Paths) -> PathBuf {
    codex::folder(paths).join("check.json")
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
        "accepted": bare_check::accepted(paths, codex::PROVIDER.name),
    })
}

/// What was found of `program`, as long as nothing it was made of changed; `version` is what it says
/// it is now, when that was asked. Reads files only.
pub fn known(folders: &Folders, program: &Path, version: Option<&str>) -> Option<Found> {
    let made_of = made_of(folders, program);
    bare_check::known(&kept_file(&folders.paths), &made_of, version)
}

fn keep(paths: &Paths, found: &Found, anew: bool) {
    bare_check::keep(&kept_file(paths), found, anew);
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
    bare_check::failed(made_of(folders, program), why)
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

fn unbroken(folders: &Folders, program: &Path, make: impl FnOnce() -> Found) -> Found {
    let file = kept_file(&folders.paths);
    bare_check::unbroken(&file, |why| failed(folders, program, why), make)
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
    let verdict = run(paths, &home.0, program, &catalogue, &off)?;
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

/// Runs the check in `home`, a folder of its own made anew: what it found, but for what the check
/// was made of. An error is a check that did not come to its end.
fn run(
    paths: &Paths,
    home: &Path,
    program: &Path,
    catalogue: &[u8],
    off: &[String],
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
        stand: Stand::start(
            &HOST,
            "chatgpt.com/backend-api/codex",
            bare_check::accepted(paths, codex::PROVIDER.name),
        )
        .map_err(|e| format!("its model on loopback: {e}"))?,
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
        self.stand.proxied(&mut command);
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

/// Every tool an agent may be given.
fn tools() -> Vec<String> {
    HOST.tools()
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

/// What was seen that is not a bare Codex's, and why it is refused.
fn refused(turns: &[Turn], seen: &Seen) -> Found {
    bare_check::refused(seen, || misdeed(turns, seen))
}

/// What else than an unknown tool or address is wrong: nothing the user can accept.
fn misdeed(turns: &[Turn], seen: &Seen) -> Option<String> {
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
    bare_check::unshown(turns, &HOST)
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

/// What OpenAI's servers answer Codex.
fn asked(
    method: &Method,
    path: &str,
    headers: &HeaderMap,
    body: &[u8],
    seen: &mut Seen,
) -> Option<Answer> {
    Some(match (method, path) {
        (&Method::POST, MODEL) => {
            let Some(request) = decoded(headers, body) else {
                seen.unreadable = true;
                return Some(nothing(StatusCode::BAD_REQUEST));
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
        (&Method::GET, path) if ACCOUNT.contains(&path) => nothing(StatusCode::OK),
        _ => return None,
    })
}

fn address(seen: &Seen, path: &str) -> String {
    match path.strip_prefix("/model") {
        Some(path) => format!("{}{path}", seen.model_host),
        None if path.starts_with('/') => format!("chatgpt.com{path}"),
        None => path.to_owned(),
    }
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

#[cfg(test)]
mod tests {
    use hyper::header::{CONTENT_ENCODING, PROXY_AUTHORIZATION};

    use super::*;
    use crate::bare_check::{DAY, answer};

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
            ..Seen::of(&HOST)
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
            ..Seen::of(&HOST)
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
            ..Seen::of(&HOST)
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
            let mut seen = Seen::of(&HOST);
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
            ..Seen::of(&HOST)
        };
        let uri = format!("/s3cret{MODEL}").parse().unwrap();
        answer(&Method::POST, &uri, &headers, b"{}", &mut seen);
        assert!(refused(&[], &seen).why.unwrap().contains("cannot read"));
    }
}
