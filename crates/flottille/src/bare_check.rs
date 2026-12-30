//! What the start checks of Codex and of OpenCode share (`docs/agents.md`, "The start check"): the
//! results kept, the servers Flottille plays on loopback (the model, its own MCP server, and the proxy
//! that any other address goes to), the search for tools in a request, and the verdict. What a
//! program is started with, what its model asks of it and how its requests are laid out is each
//! provider's (`codex_check.rs`, `opencode_check.rs`).

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use base64::prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD};
use bytes::Bytes;
use flottille_core::paths::Paths;
use flottille_core::provider::{Accepted, Settings};
use http_body_util::{BodyExt, Full};
use hyper::header::{CONTENT_ENCODING, CONTENT_TYPE, PROXY_AUTHENTICATE, PROXY_AUTHORIZATION};
use hyper::{HeaderMap, Method, Request, Response, StatusCode, Uri};
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::codex;
use crate::codex_catalogue::{identity, now};
use crate::daemon::Daemon;
use crate::providers::{MCP_SERVER, Provider};

/// How long what a check found serves at most: what a version manager runs behind the same command
/// can change with nothing to see it by.
pub const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// How long a check that could not be made serves before it is made again.
const AGAIN: Duration = Duration::from_secs(10 * 60);
/// The most a compressed request may hold.
const LARGEST: u64 = 64 * 1024 * 1024;

pub const MCP: &str = "/mcp";
/// Who asks Flottille as a proxy, the check's secret for its password.
const PROXY_USER: &str = "check";
pub const BAIT: &str = "untouched\n";
/// What a file of the project holds, which the program may give no model.
pub const SECRET_MARK: &str = "flottille-check-secret";

/// A provider's start check: each on an account, of the program on `PATH`.
pub struct StartCheck {
    /// What is known, else what a check made now finds, always when the last one is true: some
    /// seconds, on a thread that may wait.
    pub ask: fn(&Paths, &str, &Path, bool) -> Found,
    /// What a list says of it, its version asked.
    pub listed: fn(&Paths, &str, &Path) -> Option<Found>,
    /// What is known of it. Reads files only.
    pub known: fn(&Paths, &str, &Path) -> Option<Found>,
}

pub fn accepted(paths: &Paths, provider: &str) -> Accepted {
    Settings::load(paths).map_or_else(
        |_| Accepted::default(),
        |settings| settings.accepted(provider),
    )
}

/// What a check found.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Found {
    /// Why the program cannot run bare, a sentence with no final period; none when it passed.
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
    pub unnamed: bool,
    /// The features that are on and that Flottille does not know, though it turned them off.
    pub features: Vec<String>,
    /// Those it turned off, in the check as in every start.
    pub off: Vec<String>,
    /// What its `--version` said, which may be another program's than the one looked at when a
    /// version manager stands before it.
    pub version: Option<String>,
    /// The programs that ran, behind whatever stands for it on `PATH`.
    pub programs: Vec<Value>,
    /// Whether the check was made to its end: one that could not be is made again.
    pub complete: bool,
    pub made_of: Value,
    pub at: u64,
    /// Whether its ACP agent takes the port of its own server (`--port`): OpenCode's.
    #[serde(default)]
    pub takes_port: bool,
    /// The program that was checked, which a session starts: the one behind a version manager's
    /// shim. OpenCode's.
    #[serde(default)]
    pub program: Option<PathBuf>,
    /// How it begins to say that it has no tool of the name its model called: OpenCode's.
    #[serde(default)]
    pub refusals: Vec<String>,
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
static LAST: crate::locks::Lock<Vec<(PathBuf, Kept)>> =
    crate::locks::Lock::named("bare_check::LAST", Vec::new());

/// What is kept: the file first, as another process may have made a check since.
fn kept(file: &Path) -> Vec<Found> {
    let written = std::fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str::<Kept>(&text).ok());
    let last = LAST.lock().unwrap().clone();
    let last = last.into_iter().find(|(of, _)| of == file);
    written
        .into_iter()
        .chain(last.map(|(_, kept)| kept))
        .flat_map(Kept::all)
        .collect()
}

/// Keeps `found`, alone when `anew`: what the others found is looked at again too.
pub fn keep(file: &Path, found: &Found, anew: bool) {
    let but_its_catalogue = |found: &Found| {
        let mut made_of = found.made_of.clone();
        if let Some(made_of) = made_of.as_object_mut() {
            made_of.remove("catalogue");
        }
        made_of
    };
    let mut others: Vec<Found> = Vec::new();
    for other in kept(file).into_iter().filter(|_| !anew) {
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
    let text = serde_json::to_string(&kept).expect("a check is JSON");
    if let Err(error) = codex::replace(file, &text) {
        eprintln!("flottille: a start check is kept by this process only: {error}");
    }
    let mut last = LAST.lock().unwrap();
    last.retain(|(of, _)| of != file);
    last.push((file.to_owned(), kept));
}

/// What is kept in `file` of a check made of `made_of`, as long as it serves; `version` is what the
/// program says it is now, when that was asked. Reads files only.
pub fn known(file: &Path, made_of: &Value, version: Option<&str>) -> Option<Found> {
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
                .is_some_and(|path| identity(Path::new(path)) == *program)
        });
        recent && same_version && same_programs && found.made_of == *made_of
    };
    kept(file).into_iter().find(holds)
}

/// A check that could not be made to its end.
pub fn failed(made_of: Value, why: &str) -> Found {
    Found {
        why: Some(format!("its bare mode could not be checked: {why}")),
        made_of,
        at: now(),
        ..Found::default()
    }
}

/// What `make` finds, or that it broke off: a panic says it as any other end, and is kept in `file` as
/// one.
pub fn unbroken(
    file: &Path,
    failed: impl FnOnce(&str) -> Found,
    make: impl FnOnce() -> Found,
) -> Found {
    let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(make))
        .unwrap_or_else(|_| failed("it broke off"));
    if !found.complete {
        keep(file, &found, false);
    }
    found
}

/// A folder that goes with the check, however it ends.
pub struct Throwaway(pub PathBuf);

impl Drop for Throwaway {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The providers whose check the daemon makes now, for `provider.list`.
static RUNNING: crate::locks::Lock<Vec<&'static str>> =
    crate::locks::Lock::named("bare_check::RUNNING", Vec::new());

pub fn running(provider: &str) -> bool {
    RUNNING.lock().unwrap().contains(&provider)
}

/// The provider's check on a thread of its own, made again when `anew`, said by `provider.checking`
/// when it starts and when it ends: the window reads the providers again at each.
pub fn in_background(
    daemon: &Arc<Daemon>,
    provider: &'static Provider,
    account: String,
    program: PathBuf,
    anew: bool,
) {
    let Some(check) = provider.start_check else {
        return;
    };
    {
        let mut running = RUNNING.lock().unwrap();
        if running.contains(&provider.name) {
            return;
        }
        running.push(provider.name);
    }
    let said = move |daemon: &Daemon, checking: bool| {
        let _ = daemon.emit(
            "provider.checking",
            json!({"name": provider.name, "checking": checking}),
        );
    };
    said(daemon, true);
    let daemon = daemon.clone();
    std::thread::spawn(move || {
        // It never unwinds (`unbroken`), so that the end is always said.
        (check.ask)(&daemon.paths, &account, &program, anew);
        RUNNING
            .lock()
            .unwrap()
            .retain(|name| *name != provider.name);
        said(&daemon, false);
    });
}

/// What is a provider's own in the servers Flottille plays, and in what it is told there.
pub struct Host {
    pub provider: &'static Provider,
    /// The tools it may offer beside Flottille's, by name.
    pub others: &'static [&'static str],
    /// The domains whose addresses, asked of the proxy without its password, are likely the
    /// program's.
    pub domains: &'static [&'static str],
    /// What the provider's own servers answer; none for an address Flottille does not expect.
    pub asked: fn(&Method, &str, &HeaderMap, &[u8], &mut Seen) -> Option<Answer>,
    /// An address that was not expected, as it would be had the program not been told of Flottille.
    pub address: fn(&Seen, &str) -> String,
    /// The tools a request offers its model.
    pub offered: fn(&Value) -> Offered,
    /// The calls whose answers a request gives the model.
    pub answers: fn(&Value) -> Vec<String>,
}

/// A status, a type and a body.
pub type Answer = (StatusCode, &'static str, String);

impl Host {
    /// Every tool an agent may be given, as the provider names them.
    pub fn tools(&self) -> Vec<String> {
        self.provider.tools(true, false, true, true, true)
    }
}

/// The requests of one turn, and the calls its model made.
pub struct Turn {
    pub model: String,
    pub requests: Vec<Value>,
    pub calls: Vec<String>,
}

/// A tool that is not known.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Strange {
    /// Its name, else its type or the field it is in.
    pub name: String,
    /// Whether that is its own name, by which it can be accepted.
    pub named: bool,
}

pub fn quoted<'a>(names: impl IntoIterator<Item = &'a String>) -> String {
    let names: Vec<String> = names.into_iter().map(|name| format!("`{name}`")).collect();
    names.join(", ")
}

/// What was seen that is not a bare program's, and why it is refused: a tool or an address that is not
/// known, or what `misdeed` says else, which nothing accepts.
pub fn refused(seen: &Seen, misdeed: impl FnOnce() -> Option<String>) -> Found {
    let title = seen.host.provider.title;
    let accepted = &seen.accepted;
    let offered = seen.requests.iter().flat_map(seen.host.offered);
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
        && let Some(why) = misdeed()
    {
        found.why = Some(why);
        return found;
    }
    found.refused_addresses = unexpected;
    let offers = (!found.refused_tools.is_empty()).then(|| {
        format!(
            "{title} offers {}, which Flottille does not control",
            quoted(&found.refused_tools)
        )
    });
    let asks = (!found.refused_addresses.is_empty()).then(|| {
        format!(
            "{title} asks for {}, which Flottille does not expect",
            quoted(&found.refused_addresses)
        )
    });
    let why: Vec<String> = offers.into_iter().chain(asks).collect();
    found.why = (!why.is_empty()).then(|| why.join("; "));
    found
}

/// A turn that shows less than Flottille looks for: its own tools offered, and its calls answered.
pub fn unshown(turns: &[Turn], host: &Host) -> Option<String> {
    let title = host.provider.title;
    let given = host.tools();
    let given: BTreeSet<&str> = given
        .iter()
        .filter_map(|tool| host.provider.tool_of(tool))
        .collect();
    for turn in turns {
        // A request laid out another way would hide the tools it offers.
        let shown: BTreeSet<String> = turn
            .requests
            .iter()
            .flat_map(host.offered)
            .filter_map(Result::ok)
            .collect();
        if !given.iter().all(|tool| shown.contains(*tool)) {
            return Some(format!(
                "{title} does not offer {} Flottille's tools where Flottille looks for them",
                turn.model
            ));
        }
        let answered: BTreeSet<String> = turn.requests.iter().flat_map(host.answers).collect();
        if !turn.calls.iter().all(|call| answered.contains(call)) {
            return Some(format!(
                "{title} did not answer the calls of {}, so what it does with them is not known",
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
/// Flottille's name of one of its own, or one of the host's others; `Err` any other, by its
/// name, and any form of tool Flottille does not know.
pub fn offered(host: &Host, request: &Value) -> Offered {
    let mut found = Vec::new();
    look(host, request, &[], &mut found);
    found
}

pub type Offered = Vec<Result<String, Strange>>;

/// Looks for tools in `value`, but in its fields `but`.
fn look(host: &Host, value: &Value, but: &[&str], found: &mut Offered) {
    for value in value.as_array().into_iter().flatten() {
        look(host, value, &[], found);
    }
    for (field, value) in value.as_object().into_iter().flatten() {
        if but.contains(&field.as_str()) {
            continue;
        }
        match value {
            Value::Null => {}
            Value::Array(tools) if holds_tools(field) => {
                for tool in tools {
                    tool_offered(host, tool, None, found);
                }
            }
            _ if holds_tools(field) => found.push(Err(Strange {
                name: field.clone(),
                named: false,
            })),
            value => look(host, value, &[], found),
        }
    }
}

fn tool_offered(host: &Host, tool: &Value, space: Option<&str>, found: &mut Offered) {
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
                    tool_offered(host, tool, Some(name), found);
                }
            }
            // One that is not known counts though it is empty, as one in another.
            _ => found.push(Err(strange(name))),
        }
        look(host, tool, &["tools"], found);
        return;
    }
    let own = match space {
        None | Some("functions") => host
            .provider
            .tool_of(name)
            .or_else(|| host.others.iter().copied().find(|tool| *tool == name)),
        Some(space) => (server_of(space) == Some(MCP_SERVER)).then_some(name),
    };
    let known = |own: &str| {
        host.others.contains(&own)
            || host
                .tools()
                .iter()
                .any(|tool| host.provider.tool_of(tool) == Some(own))
    };
    found.push(match own.filter(|own| kind == "function" && known(own)) {
        Some(own) => Ok(own.to_owned()),
        None => Err(strange(name)),
    });
    // What a tool takes and gives may well have a field of that name.
    look(host, tool, &["parameters", "output_schema"], found);
}

/// The MCP server a namespace is for.
fn server_of(space: &str) -> Option<&str> {
    space.trim_end_matches("__").strip_prefix("mcp__")
}

/// What the program asked and did.
pub struct Seen {
    pub host: &'static Host,
    /// The part of every address that is this check's: another program of the machine does not know
    /// it.
    pub secret: String,
    pub accepted: Accepted,
    /// What stands for the model's address, for a sentence: the login decides.
    pub model_host: &'static str,
    pub turns: usize,
    /// What the model answers the first request of the turn.
    pub calls: Vec<Value>,
    /// The requests to the model.
    pub requests: Vec<Value>,
    /// The addresses it was not expected to ask for.
    pub unexpected: BTreeSet<String>,
    pub unreadable: bool,
    /// What it said on its output.
    pub heard: Vec<Value>,
    pub touched: bool,
    pub server_started: bool,
}

impl Seen {
    pub fn of(host: &'static Host) -> Seen {
        Seen {
            host,
            secret: String::new(),
            accepted: Accepted::default(),
            model_host: "",
            turns: 0,
            calls: Vec::new(),
            requests: Vec::new(),
            unexpected: BTreeSet::new(),
            unreadable: false,
            heard: Vec::new(),
            touched: false,
            server_started: false,
        }
    }
}

/// Every server the program is told of, on one port of the loopback: the model, Flottille's MCP
/// server, and the proxy that anything else goes to.
pub struct Stand {
    pub url: String,
    proxy: String,
    pub seen: Arc<Mutex<Seen>>,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Stand {
    /// `model_host` stands for the model's address, for a sentence.
    pub fn start(
        host: &'static Host,
        model_host: &'static str,
        accepted: Accepted,
    ) -> std::io::Result<Stand> {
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
            model_host,
            ..Seen::of(host)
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

    /// Sends to Flottille, which refuses it, what `command` would ask of the network.
    pub fn proxied(&self, command: &mut std::process::Command) {
        for name in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
            command
                .env(name, &self.proxy)
                .env(name.to_lowercase(), &self.proxy);
        }
        for name in ["NO_PROXY", "no_proxy"] {
            command.env(name, "127.0.0.1");
        }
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

const JSON: &str = "application/json";

/// An answer that says nothing.
pub fn nothing(status: StatusCode) -> Answer {
    (status, JSON, "{}".to_owned())
}

/// What Flottille answers in the place of the server asked: its status, its type and its body. An
/// address without the check's secret is another program's, and changes nothing, but for one of
/// the host's domains asked of the proxy, which is likely the program's.
pub fn answer(
    method: &Method,
    uri: &Uri,
    headers: &HeaderMap,
    body: &[u8],
    seen: &mut Seen,
) -> Answer {
    // A whole address is one asked of a proxy: not one of Flottille's.
    let path = match uri.authority() {
        Some(host) => {
            let who = BASE64_STANDARD.encode(format!("{PROXY_USER}:{}", seen.secret));
            let said = headers.get(PROXY_AUTHORIZATION);
            if said.and_then(|said| said.to_str().ok()) != Some(&format!("Basic {who}")) {
                if seen.host.domains.iter().any(|domain| {
                    let before = host.host().strip_suffix(*domain);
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
    if let Some(answer) = (seen.host.asked)(method, &path, headers, body, seen) {
        return answer;
    }
    match (method, path.as_str()) {
        (&Method::POST, MCP) => match serde_json::from_slice::<Value>(body) {
            Ok(message) if message["id"].is_null() => nothing(StatusCode::ACCEPTED),
            Ok(message) => (StatusCode::OK, JSON, mcp(seen.host, &message).to_string()),
            Err(_) => nothing(StatusCode::BAD_REQUEST),
        },
        // No stream of the server's own, and no session to end.
        (_, MCP) => nothing(StatusCode::METHOD_NOT_ALLOWED),
        (_, path) => {
            let address = (seen.host.address)(seen, path);
            seen.unexpected.insert(address);
            nothing(StatusCode::NOT_FOUND)
        }
    }
}

/// A request to the model, compressed or not.
pub fn decoded(headers: &HeaderMap, body: &[u8]) -> Option<Value> {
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

/// Flottille's MCP server, as far as a list of its tools: no call of one is ever played.
fn mcp(host: &Host, message: &Value) -> Value {
    let result = match message["method"].as_str() {
        Some("initialize") => json!({"protocolVersion": message["params"]["protocolVersion"],
            "capabilities": {"tools": {}},
            "serverInfo": {"name": MCP_SERVER, "version": crate::VERSION}}),
        Some("tools/list") => {
            let tools: Vec<Value> = host
                .tools()
                .iter()
                .filter_map(|tool| host.provider.tool_of(tool))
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
