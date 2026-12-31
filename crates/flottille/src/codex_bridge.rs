//! Flottille's Codex bridge, `flottille bridge codex` (`docs/agents.md`): an ACP agent on stdio,
//! which the daemon starts as it starts any agent, in front of the user's own `codex` running its
//! app server on stdio. It starts Codex in bare mode (`codex.rs`), refuses a session whose
//! options are not the daemon's bare ones, and refuses every request of Codex's own: the agent's
//! tools are Flottille's, which its gate judges.
//!
//! Codex has no allowlist of tools: should a version of it start a tool of its own all the same,
//! the bridge interrupts the turn and fails the prompt, which fails the agent. It sees the tool
//! once it has begun: the watch detects, what prevents is that Codex is not offered the tool.
//!
//! One bridge runs one session. Once the session is open, the end of its `codex` is the end of
//! the bridge, with the same exit code: the daemon sees the agent die.

use std::collections::{HashMap, HashSet};
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{ExitCode, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use flottille_core::paths::Paths;
use flottille_core::provider::middle_effort;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::mpsc;

use crate::providers::MCP_SERVER;
use crate::{VERSION, claude, codex};

/// The least time between two usage updates of a turn.
const USAGE_EVERY: Duration = Duration::from_secs(1);
/// How long after a turn refused for its login it is asked again: another Codex that refreshed the
/// same login first has its answer, and has written it, by then.
const ASK_AGAIN: Duration = Duration::from_secs(2);
const NOT_FOUND: i64 = -32601;
/// What `codex` answers a request it does not take.
const REFUSED: i64 = -32600;
const INVALID: i64 = -32602;
const INTERNAL: i64 = -32603;
/// ACP's "resource not found": the session asked for is gone, and only then does the daemon give
/// the agent a new one (`docs/agents.md`, "A death").
const GONE: i64 = -32002;
/// What `codex` answers a `thread/resume` of a thread it has no rollout of (seen on a real run of
/// 0.166.0, #875: error -32600, `no rollout found for thread id <uuid>`).
const NO_ROLLOUT: &str = "no rollout found";

/// The windows of Codex's `rateLimits`: the 5-hour one, then the weekly one.
const LIMIT_WINDOWS: [&str; 2] = ["primary", "secondary"];

/// The items of a bare turn: the prompt, the replies and thoughts, the calls of Flottille's
/// tools and a compaction. Any other is a tool of Codex's own.
const BARE_ITEMS: [&str; 5] = [
    "userMessage",
    "agentMessage",
    "reasoning",
    "mcpToolCall",
    "contextCompaction",
];

/// The reasoning efforts Flottille offers, of those Codex lists. `persistent` is not one: it tells the
/// model it has a day's budget. Nor is one Codex adds later, until what it does is known.
const EFFORTS: [&str; 8] = [
    "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
];

/// Codex's tools that read the resources of its MCP servers, here Flottille's alone; it reports
/// the two lists as calls of the server `codex` when the model names none
/// (`core/src/tools/handlers/mcp_resource/list_mcp_resources.rs:79`).
pub const RESOURCE_TOOLS: [&str; 3] = [
    "list_mcp_resources",
    "list_mcp_resource_templates",
    "read_mcp_resource",
];

pub fn run(paths: &Paths) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let bridge = Bridge {
        folders: codex::Folders::given(paths),
        out: tokio::io::stdout(),
        codex: None,
        preparing: None,
        from_codex: None,
        waiting: HashMap::new(),
        next: 0,
        turn: None,
        again: None,
        breach: None,
        streamed: HashSet::new(),
        calls: Vec::new(),
    };
    let code = runtime.block_on(bridge.serve())?;
    // The standard input is read on a thread of the runtime that a dead `codex` leaves blocked.
    runtime.shutdown_background();
    Ok(ExitCode::from(code))
}

struct Bridge {
    /// The folders of the account it runs on.
    folders: codex::Folders,
    out: tokio::io::Stdout,
    codex: Option<Codex>,
    /// The session whose `codex` starts once its configuration and catalogue are ready.
    preparing: Option<Preparing>,
    from_codex: Option<mpsc::UnboundedReceiver<Value>>,
    /// What waits for the answer to one of the bridge's requests to `codex`, by its id.
    waiting: HashMap<u64, Waiting>,
    next: u64,
    turn: Option<Turn>,
    /// When the turn, refused for its login, is asked again, and its `turn/start`.
    again: Option<(tokio::time::Instant, Value)>,
    /// Why the thread is no bare one: a tool of Codex's own started outside a prompt.
    breach: Option<String>,
    /// The replies under way whose text came as deltas, by item id.
    streamed: HashSet<String>,
    /// The tool calls started and not ended, by item id.
    calls: Vec<Value>,
}

/// The user's `codex`, running one thread.
struct Codex {
    program: PathBuf,
    /// The switches of its bare mode it said it ignores.
    ignored: codex::Ignored,
    child: Child,
    stdin: Option<ChildStdin>,
    /// Its thread, the ACP session, once started or resumed.
    thread: String,
    /// The models `model/list` gave, but hidden ones.
    models: Vec<Value>,
    model: String,
    effort: String,
    open: bool,
    /// The thread's tokens so far, which a turn's usage counts from.
    total: Value,
    /// The account's usage limits as Codex last gave them (its `rateLimits`): null until it
    /// answered, empty when it gives none.
    limits: Value,
    /// The windows of those last said to the client.
    limits_said: Option<Value>,
}

/// The prompt being played.
struct Turn {
    id: Value,
    /// Codex's id of the turn, once `turn/started` said it or `turn/start` answered.
    turn: Option<String>,
    /// Its `turn/start`, while Codex did nothing of it: what is asked once more should Codex
    /// refuse it for its login.
    start: Option<Value>,
    cancelled: bool,
    /// Why the turn is no bare one: a tool of Codex's own started.
    breach: Option<String>,
    /// The context in use and the model's context window, as Codex last said.
    used: Option<(u64, u64)>,
    /// When, and what, the context in use was last said to the client.
    usage_sent: Option<(Instant, (u64, u64))>,
    total: Value,
}

/// A session whose `codex` is not started yet: reading its catalogue can take seconds.
struct Preparing {
    /// The program to start, once all is ready.
    ready: tokio::task::JoinHandle<Result<PathBuf, String>>,
    cwd: String,
    opening: Opening,
}

/// A session being opened, from one answer of `codex` to the next request.
struct Opening {
    id: Value,
    /// The thread to resume; `None` for a new one.
    resume: Option<String>,
    params: Value,
    /// A session of one question (`judge.rs`), over once answered: it reads no limits.
    one_question: bool,
}

enum Waiting {
    Initialize(Opening),
    Account(Opening),
    Models(Opening),
    Thread(Opening),
    /// The answer to the `turn/start` of the prompt of that id.
    Turn(Value),
    /// The account's usage limits, which the session does not wait for.
    Limits,
    Nothing,
}

impl Waiting {
    /// The request of the session being opened, when that is what waits.
    fn opening(&self) -> Option<&Value> {
        match self {
            Waiting::Initialize(o)
            | Waiting::Account(o)
            | Waiting::Models(o)
            | Waiting::Thread(o) => Some(&o.id),
            _ => None,
        }
    }
}

type Failure = (i64, String);

impl Bridge {
    async fn serve(mut self) -> std::io::Result<u8> {
        let mut input = BufReader::new(tokio::io::stdin()).lines();
        let mut terminate = signal(SignalKind::terminate())?;
        loop {
            tokio::select! {
                line = input.next_line() => match line {
                    Ok(Some(line)) => {
                        if let Ok(message) = serde_json::from_str::<Value>(&line) {
                            self.client_said(message).await;
                        }
                    }
                    _ => break,
                },
                message = next(&mut self.from_codex) => match message {
                    Some(message) => self.codex_said(message).await,
                    None => {
                        if let Some(code) = self.codex_ended().await {
                            return Ok(code);
                        }
                    }
                },
                ready = prepared(&mut self.preparing) => self.start(ready).await,
                start = due(&self.again) => self.ask_again(start).await,
                _ = terminate.recv() => break,
            }
        }
        if let Some(mut codex) = self.codex.take() {
            // Its input closed, `codex` ends by itself; one that does not is killed.
            drop(codex.stdin.take());
            if tokio::time::timeout(Duration::from_secs(2), codex.child.wait())
                .await
                .is_err()
            {
                let _ = codex.child.kill().await;
            }
        }
        Ok(0)
    }

    async fn send(&mut self, message: Value) {
        let mut line = message.to_string();
        line.push('\n');
        // A client gone is the end of the input, which the loop sees.
        let _ = self.out.write_all(line.as_bytes()).await;
        let _ = self.out.flush().await;
    }

    async fn answer(&mut self, id: Value, result: Value) {
        self.send(json!({"jsonrpc": "2.0", "id": id, "result": result}))
            .await;
    }

    async fn fail(&mut self, id: Value, (code, message): Failure) {
        self.send(json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}))
            .await;
    }

    async fn update(&mut self, update: Value) {
        let Some(codex) = &self.codex else { return };
        let session = codex.thread.clone();
        self.send(json!({"jsonrpc": "2.0", "method": "session/update",
            "params": {"sessionId": session, "update": update}}))
            .await;
    }

    async fn write_codex(&mut self, message: Value) {
        let Some(stdin) = self.codex.as_mut().and_then(|c| c.stdin.as_mut()) else {
            return;
        };
        let mut line = message.to_string();
        line.push('\n');
        // A `codex` gone shows as the end of its output.
        let _ = stdin.write_all(line.as_bytes()).await;
        let _ = stdin.flush().await;
    }

    async fn request(&mut self, method: &str, params: Value, waiting: Waiting) {
        self.next += 1;
        self.waiting.insert(self.next, waiting);
        self.write_codex(json!({"id": self.next, "method": method, "params": params}))
            .await;
    }

    async fn client_said(&mut self, message: Value) {
        let id = message.get("id").cloned().filter(|id| !id.is_null());
        let Some(method) = message["method"].as_str() else {
            return;
        };
        let params = &message["params"];
        let Some(id) = id else {
            if method == "session/cancel" {
                self.cancel().await;
            }
            return;
        };
        let answered = match method {
            "initialize" => Ok(Some(initialize())),
            "session/new" | "session/resume" => self.open(&id, method, params).await,
            "session/set_config_option" => self.set_option(params),
            "session/prompt" => self.prompt(&id, params).await,
            _ => Err((
                NOT_FOUND,
                format!("the Codex bridge does not know {method}"),
            )),
        };
        match answered {
            Ok(Some(result)) => self.answer(id, result).await,
            Ok(None) => {}
            Err(failure) => self.fail(id, failure).await,
        }
    }

    /// Opens the session, a new thread or a resumed one: its `codex` starts once what it reads is
    /// ready, off the loop, which hears a stop meanwhile.
    async fn open(
        &mut self,
        id: &Value,
        method: &str,
        params: &Value,
    ) -> Result<Option<Value>, Failure> {
        let invalid = |message: String| (INVALID, message);
        if self.codex.is_some() || self.preparing.is_some() {
            return Err(invalid("this bridge runs a session already".into()));
        }
        let (instructions, tools) = bare_options(&params["_meta"]).map_err(invalid)?;
        let server = mcp_server(&params["mcpServers"], &tools).map_err(invalid)?;
        let cwd = params["cwd"]
            .as_str()
            .filter(|cwd| PathBuf::from(cwd).is_absolute())
            .ok_or_else(|| invalid("the session needs an absolute cwd".into()))?;
        let resume = if method == "session/resume" {
            let thread = params["sessionId"]
                .as_str()
                .filter(|id| claude::is_session_id(id))
                .ok_or_else(|| invalid("not a session id of the Codex bridge".into()))?;
            if let Ok(breach) =
                std::fs::read_to_string(codex::breaches(&self.folders.paths).join(thread))
            {
                return Err((INTERNAL, breach));
            }
            Some(thread.to_owned())
        } else {
            None
        };
        let folders = self.folders.clone();
        let folder = PathBuf::from(cwd);
        self.preparing = Some(Preparing {
            ready: crate::timings::spawn_blocking(move || codex::prepare(&folders, Some(&folder))),
            cwd: cwd.to_owned(),
            opening: Opening {
                id: id.clone(),
                resume,
                params: codex::thread(cwd, &instructions, server),
                one_question: params["_meta"]["flottille"]["one_question"] == true,
            },
        });
        Ok(None)
    }

    /// Starts `codex` on the session that was being prepared.
    async fn start(&mut self, ready: Result<PathBuf, String>) {
        let Some(preparing) = self.preparing.take() else {
            return;
        };
        let id = preparing.opening.id.clone();
        let started = match ready {
            Ok(program) => self.start_codex(program, preparing).await,
            Err(error) => Err((INTERNAL, error)),
        };
        if let Err(failure) = started {
            self.fail(id, failure).await;
        }
    }

    async fn start_codex(&mut self, program: PathBuf, preparing: Preparing) -> Result<(), Failure> {
        let Preparing { cwd, opening, .. } = preparing;
        let mut child = Command::new(&program)
            .args(codex::ARGUMENTS)
            .envs(self.folders.environment())
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| (INTERNAL, format!("cannot start {}: {e}", program.display())))?;
        let stdin = child.stdin.take().expect("piped");
        let stdout = child.stdout.take().expect("piped");
        let (sender, receiver) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            let mut stdout = BufReader::new(stdout);
            let mut line = Vec::new();
            // Bytes, not text: a line that is not UTF-8 is noise to skip, not the end.
            while let Ok(read) = stdout.read_until(b'\n', &mut line).await {
                if read == 0 {
                    break;
                }
                if let Ok(message) = serde_json::from_str::<Value>(&String::from_utf8_lossy(&line))
                    && sender.send(message).is_err()
                {
                    break;
                }
                line.clear();
            }
        });
        self.codex = Some(Codex {
            program,
            ignored: codex::Ignored::default(),
            child,
            stdin: Some(stdin),
            thread: String::new(),
            models: Vec::new(),
            model: String::new(),
            effort: String::new(),
            open: false,
            total: Value::Null,
            limits: Value::Null,
            limits_said: None,
        });
        self.from_codex = Some(receiver);
        self.request(
            "initialize",
            json!({"clientInfo": {"name": "flottille", "title": "Flottille", "version": VERSION},
                "capabilities": {"experimentalApi": true}}),
            Waiting::Initialize(opening),
        )
        .await;
        Ok(())
    }

    fn set_option(&mut self, params: &Value) -> Result<Option<Value>, Failure> {
        let Some(codex) = self.codex.as_mut().filter(|c| c.open) else {
            return Err((INVALID, "no session is open".into()));
        };
        let option = params["configId"].as_str().unwrap_or_default();
        let value = params["value"].as_str().unwrap_or_default().to_owned();
        let offered = match option {
            "model" => model_values(&codex.models),
            "effort" => efforts(&codex.models, &codex.model),
            _ => return Err((INVALID, format!("no option {option}"))),
        };
        if !offered.contains(&value) {
            return Err((
                INVALID,
                format!("{value} is not a {option} offered: {}", offered.join(", ")),
            ));
        }
        // Both are given with the next turn, which keeps them.
        if option == "model" {
            codex.model = value;
            if !efforts(&codex.models, &codex.model).contains(&codex.effort) {
                codex.effort = default_effort(&codex.models, &codex.model);
            }
        } else {
            codex.effort = value;
        }
        Ok(Some(json!({"configOptions": config_options(codex)})))
    }

    async fn prompt(&mut self, id: &Value, params: &Value) -> Result<Option<Value>, Failure> {
        let Some(codex) = self.codex.as_ref().filter(|c| c.open) else {
            return Err((INVALID, "no session is open".into()));
        };
        if self.turn.is_some() {
            return Err((INVALID, "a prompt is playing already".into()));
        }
        if let Some(breach) = &self.breach {
            return Err((INTERNAL, breach.clone()));
        }
        // Text and images, as `initialize` said, each picture where the user put it. Texts that
        // follow each other are one.
        let mut input: Vec<Value> = Vec::new();
        for block in params["prompt"].as_array().into_iter().flatten() {
            match block["type"].as_str() {
                Some("text") => {
                    let text = block["text"].as_str().unwrap_or_default();
                    match input.last_mut().filter(|last| last["type"] == "text") {
                        Some(last) => {
                            let before = last["text"].as_str().unwrap_or_default();
                            last["text"] = format!("{before}\n\n{text}").into();
                        }
                        None => {
                            input.push(json!({"type": "text", "text": text, "text_elements": []}));
                        }
                    }
                }
                Some("image") => {
                    let mime = block["mimeType"].as_str().unwrap_or_default();
                    let data = block["data"].as_str().unwrap_or_default();
                    input.push(
                        json!({"type": "image", "url": format!("data:{mime};base64,{data}")}),
                    );
                }
                other => {
                    return Err((
                        INVALID,
                        format!("the Codex bridge takes no {} block", other.unwrap_or("?")),
                    ));
                }
            }
        }
        let mut turn = json!({
            "threadId": codex.thread,
            "input": input,
            "model": codex.model,
            // Every turn again: no environment, so no command, file or image tool.
            "environments": [],
        });
        // A model without efforts takes none: an empty one is no effort Codex knows.
        if !codex.effort.is_empty() {
            turn["effort"] = codex.effort.clone().into();
        }
        self.turn = Some(Turn {
            id: id.clone(),
            turn: None,
            start: Some(turn.clone()),
            cancelled: false,
            breach: None,
            used: None,
            usage_sent: None,
            total: codex.total.clone(),
        });
        self.request("turn/start", turn, Waiting::Turn(id.clone()))
            .await;
        Ok(None)
    }

    /// Asks Codex the refused turn again.
    async fn ask_again(&mut self, start: Value) {
        self.again = None;
        let Some(turn) = &mut self.turn else { return };
        turn.turn = None;
        let id = turn.id.clone();
        // An answer to the first one that would come now does not name this one.
        self.waiting
            .retain(|_, waiting| !matches!(waiting, Waiting::Turn(prompt) if *prompt == id));
        self.request("turn/start", start, Waiting::Turn(id)).await;
    }

    async fn cancel(&mut self) {
        // Between its two tries, Codex plays none.
        if self.again.take().is_some()
            && let Some(turn) = self.turn.take()
        {
            return self
                .answer(turn.id, json!({"stopReason": "cancelled"}))
                .await;
        }
        let Some(turn) = self.turn.as_mut().filter(|t| !t.cancelled) else {
            return;
        };
        turn.cancelled = true;
        // A turn Codex has not named yet is interrupted once it has.
        if let Some(started) = turn.turn.clone() {
            self.interrupt(started).await;
        }
    }

    async fn interrupt(&mut self, turn: String) {
        let Some(codex) = &self.codex else { return };
        let thread = codex.thread.clone();
        self.request(
            "turn/interrupt",
            json!({"threadId": thread, "turnId": turn}),
            Waiting::Nothing,
        )
        .await;
    }

    /// `codex`'s output ended: its process is gone. The bridge's exit code once the session is
    /// open; before, the open fails and the bridge waits for the next.
    async fn codex_ended(&mut self) -> Option<u8> {
        self.from_codex = None;
        let mut codex = self.codex.take()?;
        let status = codex.child.wait().await.ok();
        if codex.open {
            return Some(status.map_or(1, exit_code));
        }
        let ended = match status {
            Some(status) => format!("codex ended as the session opened ({status})"),
            None => "codex ended as the session opened".to_owned(),
        };
        let opening: Vec<Value> = self
            .waiting
            .drain()
            .filter_map(|(_, waiting)| waiting.opening().cloned())
            .collect();
        for id in opening {
            self.fail(id, (INTERNAL, ended.clone())).await;
        }
        None
    }

    async fn codex_said(&mut self, message: Value) {
        let Some(method) = message["method"].as_str() else {
            if let Some(id) = message["id"].as_u64() {
                self.answered(id, &message).await;
            }
            return;
        };
        if !message["id"].is_null() {
            // Codex asks for an approval, an answer of the user's, or a tool of the client's:
            // bare mode has none to give.
            return self
                .write_codex(json!({"id": message["id"], "error": {"code": NOT_FOUND,
                    "message": "Flottille takes no request of Codex's: its agent has \
                        Flottille's tools only"}}))
                .await;
        }
        let params = &message["params"];
        // Anything of a turn but its prompt.
        if method.starts_with("item/")
            && params["item"]["type"] != "userMessage"
            && let Some(turn) = &mut self.turn
        {
            turn.start = None;
        }
        match method {
            "item/agentMessage/delta" => {
                if let Some(item) = params["itemId"].as_str() {
                    self.streamed.insert(item.to_owned());
                }
                self.chunk("agent_message_chunk", params).await;
            }
            "item/reasoning/summaryTextDelta" | "item/reasoning/textDelta" => {
                self.chunk("agent_thought_chunk", params).await;
            }
            "item/started" | "item/completed" if !is_bare(&params["item"]) => {
                self.breached(&params["item"], params["turnId"].as_str())
                    .await;
            }
            "item/started" => self.item_started(&params["item"]).await,
            "item/completed" => self.item_completed(&params["item"]).await,
            "turn/started" => {
                let started = params["turn"]["id"].as_str().map(str::to_owned);
                // A completion may come before `turn/start`'s answer: the turn is known by then.
                let Some(turn) = self.turn.as_mut().filter(|t| t.turn.is_none()) else {
                    return;
                };
                turn.turn = started.clone();
                if let Some(started) = started.filter(|_| turn.cancelled || turn.breach.is_some()) {
                    self.interrupt(started).await;
                }
            }
            "thread/tokenUsage/updated" => {
                let usage = &params["tokenUsage"];
                let mut said = None;
                if let Some(turn) = &mut self.turn {
                    turn.used = usage["last"]["totalTokens"]
                        .as_u64()
                        .zip(usage["modelContextWindow"].as_u64());
                    // The context in use follows the turn, at most once a second.
                    if let Some((used, size)) = turn.used.filter(|_| {
                        turn.usage_sent
                            .is_none_or(|(at, _)| at.elapsed() >= USAGE_EVERY)
                    }) {
                        turn.usage_sent = Some((Instant::now(), (used, size)));
                        said = Some(json!({"sessionUpdate": "usage_update", "used": used,
                            "size": size}));
                    }
                }
                if let Some(codex) = &mut self.codex {
                    codex.total = usage["total"].clone();
                }
                if let Some(update) = said {
                    self.update(update).await;
                }
            }
            "error" if params["willRetry"] == true => {
                let text = format!(
                    "the provider is retrying: {}",
                    params["error"]["message"]
                        .as_str()
                        .unwrap_or("unknown error")
                );
                self.update(
                    json!({"sessionUpdate": "session_info_update", "_meta": {"jetbrains":
                    {"air": {"sessionFailure": {"severity": "warning", "message": text}}}}}),
                )
                .await;
            }
            "account/rateLimits/updated" => {
                if let Some(codex) = &mut self.codex {
                    update_limits(&mut codex.limits, &params["rateLimits"]);
                }
            }
            "turn/completed" => {
                self.end_calls().await;
                self.turn_completed(&params["turn"]).await;
            }
            "configWarning" => {
                let ignored = codex::Ignored::of(params);
                let Some(codex) = self.codex.as_mut().filter(|_| !ignored.is_empty()) else {
                    return;
                };
                codex.ignored.add(ignored);
                codex::keep_ignored(&self.folders.paths, &codex.program, &codex.ignored);
                let Some(why) = codex.ignored.refusal() else {
                    return;
                };
                let opening = self.waiting.values().find_map(Waiting::opening).cloned();
                match opening {
                    Some(id) => self.refuse_open(id, (INTERNAL, why)).await,
                    // Said once the session is open: its next prompt fails.
                    None => self.breach = Some(why),
                }
            }
            _ => {}
        }
    }

    async fn chunk(&mut self, kind: &str, params: &Value) {
        let Some(text) = params["delta"].as_str() else {
            return;
        };
        let text = text.to_owned();
        // The item is the message: its pieces share its id, and the next item has another.
        self.update(json!({"sessionUpdate": kind, "messageId": params["itemId"],
            "content": {"type": "text", "text": text}}))
            .await;
    }

    async fn item_started(&mut self, item: &Value) {
        if item["type"] == "mcpToolCall" {
            self.calls.push(item["id"].clone());
            let tool = item["tool"].as_str().unwrap_or_default();
            let tool = if RESOURCE_TOOLS.contains(&tool) {
                tool.to_owned()
            } else {
                format!("{}{tool}", codex::PROVIDER.tool_prefix)
            };
            self.update(
                json!({"sessionUpdate": "tool_call", "toolCallId": item["id"],
                "title": tool, "kind": "other", "status": "in_progress",
                "rawInput": item["arguments"]}),
            )
            .await;
        }
    }

    /// A tool of Codex's own started: its turn is interrupted, and the prompt fails. Outside a
    /// prompt, the next one fails. Either way the agent fails and the thread is not resumed.
    async fn breached(&mut self, item: &Value, turn_id: Option<&str>) {
        let what = match item["type"].as_str() {
            Some("mcpToolCall") => format!(
                "a tool of the MCP server {}",
                item["server"].as_str().unwrap_or("?")
            ),
            Some(kind) => format!("its own {kind}"),
            None => "an item it did not name".to_owned(),
        };
        let breach = format!(
            "Codex started {what}, which its bare mode shuts off: the turn was interrupted, and \
             this Codex cannot run Flottille's agents"
        );
        let started = match self.turn.as_mut() {
            Some(turn) if turn.breach.is_some() => return,
            Some(turn) => {
                turn.breach = Some(breach.clone());
                // Interrupted once: the answer to `turn/start` finds the turn named.
                turn.turn = turn.turn.clone().or(turn_id.map(str::to_owned));
                turn.turn.clone()
            }
            None if self.breach.is_some() => return,
            None => {
                self.breach = Some(breach.clone());
                turn_id.map(str::to_owned)
            }
        };
        if let Some(codex) = self
            .codex
            .as_ref()
            .filter(|c| claude::is_session_id(&c.thread))
        {
            let marks = codex::breaches(&self.folders.paths);
            let _ = std::fs::create_dir_all(&marks)
                .and_then(|()| std::fs::write(marks.join(&codex.thread), &breach));
        }
        if let Some(started) = started {
            self.interrupt(started).await;
        }
    }

    async fn item_completed(&mut self, item: &Value) {
        match item["type"].as_str() {
            Some("mcpToolCall") => {
                self.calls.retain(|id| *id != item["id"]);
                let failed = item["status"] == "failed";
                let output = if failed {
                    item["error"].clone()
                } else {
                    item["result"]["content"].clone()
                };
                let status = if failed { "failed" } else { "completed" };
                self.update(json!({"sessionUpdate": "tool_call_update",
                    "toolCallId": item["id"], "status": status, "rawOutput": output}))
                    .await;
            }
            Some("contextCompaction") => {
                self.update(
                    json!({"sessionUpdate": "tool_call", "toolCallId": item["id"],
                    "title": "Compacting the conversation", "kind": "other", "status": "completed",
                    "_meta": {"contextCompaction": {"trigger": "auto"}}}),
                )
                .await;
            }
            // A reply that came whole: the question of `request_user_input_async`, which Codex
            // reports as a reply and answers the model at once (`core/src/tools/handlers/
            // request_user_input_async.rs`).
            Some("agentMessage") => {
                let streamed = item["id"]
                    .as_str()
                    .is_some_and(|id| self.streamed.remove(id));
                if let Some(text) = item["text"].as_str().filter(|t| !streamed && !t.is_empty()) {
                    let text = text.to_owned();
                    self.update(json!({"sessionUpdate": "agent_message_chunk",
                        "messageId": item["id"], "content": {"type": "text", "text": text}}))
                        .await;
                }
            }
            _ => {}
        }
    }

    /// A turn ended: Codex says no end for a call it was interrupted in, so the bridge does.
    async fn end_calls(&mut self) {
        for id in std::mem::take(&mut self.calls) {
            self.update(
                json!({"sessionUpdate": "tool_call_update", "toolCallId": id,
                "status": "failed",
                "rawOutput": "the turn ended before the call did"}),
            )
            .await;
        }
    }

    /// The end of a turn: the context in use, then the prompt's answer.
    async fn turn_completed(&mut self, ended: &Value) {
        if self.turn.as_ref().and_then(|t| t.turn.as_deref()) != ended["id"].as_str() {
            return;
        }
        let Some(mut turn) = self.turn.take() else {
            return;
        };
        if let Some(breach) = turn.breach.take() {
            return self.fail(turn.id, (INTERNAL, breach)).await;
        }
        // Another Codex may have refreshed the login first: this one's was refused, and it reads
        // the other's at its next turn. Asked once more before the login is said to be gone.
        if ended["status"] == "failed"
            && signed_out(&ended["error"]["codexErrorInfo"])
            && !turn.cancelled
            && let Some(start) = turn.start.take()
        {
            self.again = Some((tokio::time::Instant::now() + ASK_AGAIN, start));
            self.turn = Some(turn);
            return;
        }
        if let Some((used, size)) = turn
            .used
            .filter(|used| turn.usage_sent.is_none_or(|(_, sent)| sent != *used))
        {
            self.update(json!({"sessionUpdate": "usage_update", "used": used, "size": size}))
                .await;
        }
        self.say_limits().await;
        let stop_reason = match ended["status"].as_str() {
            Some("interrupted") => "cancelled",
            Some("failed") => {
                let error = &ended["error"];
                let text = error["message"]
                    .as_str()
                    .unwrap_or("the turn failed")
                    .to_owned();
                let info = &error["codexErrorInfo"];
                // Signed out: the agent cannot go on until the user signs in again.
                // Tagged: the daemon reads the code, never the text.
                if signed_out(info) {
                    return self
                        .send(
                            json!({"jsonrpc": "2.0", "id": turn.id, "error": {"code": INTERNAL,
                            "message": text, "data": {"code": "unauthorized"}}}),
                        )
                        .await;
                }
                let limit = info == "usageLimitExceeded" || info == "rateLimitExceeded";
                let category = if limit { "limit" } else { "service" };
                self.update(
                    json!({"sessionUpdate": "session_info_update", "_meta": {"jetbrains":
                    {"air": {"sessionFailure": {"severity": "error", "category": category,
                        "message": text}}}}}),
                )
                .await;
                "end_turn"
            }
            _ => "end_turn",
        };
        let now = self.codex.as_ref().map_or(Value::Null, |c| c.total.clone());
        let count = |key: &str| {
            now[key]
                .as_u64()
                .unwrap_or(0)
                .saturating_sub(turn.total[key].as_u64().unwrap_or(0))
        };
        let (cached, input, output) = (
            count("cachedInputTokens"),
            count("inputTokens"),
            count("outputTokens"),
        );
        // What the turn used (`docs/reference/acp.md`, "What a turn used"): what Codex's totals
        // grew by, a count Codex does not give left out. Its input counts the cached tokens.
        let grew = |key: &str| {
            now[key]
                .as_u64()
                .map(|n| n.saturating_sub(turn.total[key].as_u64().unwrap_or(0)))
        };
        let mut used = json!({});
        if let Some(model) = self
            .codex
            .as_ref()
            .map(|c| &c.model)
            .filter(|m| !m.is_empty())
        {
            used["model"] = model.as_str().into();
        }
        for (key, name) in [
            ("inputTokens", "inputTokens"),
            ("cachedInputTokens", "cachedReadTokens"),
            ("cacheWriteInputTokens", "cachedWriteTokens"),
            ("outputTokens", "outputTokens"),
            ("reasoningOutputTokens", "thoughtTokens"),
        ] {
            if let Some(count) = grew(key) {
                used[name] = count.into();
            }
        }
        if let (Some(input), Some(cached)) = (grew("inputTokens"), grew("cachedInputTokens")) {
            used["inputTokens"] = input.saturating_sub(cached).into();
        }
        self.answer(
            turn.id,
            json!({"stopReason": stop_reason, "usage": {"inputTokens": input.saturating_sub(cached),
                "outputTokens": output, "cachedReadTokens": cached,
                "totalTokens": input + output},
                "_meta": {"flottille": {"usage": [used]}}}),
        )
        .await;
    }

    /// Says the windows of the account's usage limits, when they are not those said last.
    async fn say_limits(&mut self) {
        let Some(codex) = self.codex.as_mut().filter(|c| !c.limits.is_null()) else {
            return;
        };
        let windows = limit_windows(&codex.limits);
        if codex.limits_said.as_ref() == Some(&windows) {
            return;
        }
        codex.limits_said = Some(windows.clone());
        self.update(json!({"sessionUpdate": "session_info_update",
            "_meta": {"flottille": {"limits": windows}}}))
            .await;
    }

    /// An answer of `codex` to one of the bridge's requests.
    async fn answered(&mut self, id: u64, message: &Value) {
        let Some(waiting) = self.waiting.remove(&id) else {
            return;
        };
        let result = &message["result"];
        let error = message["error"]["message"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| (!message["error"].is_null()).then(|| "codex refused".to_owned()));
        if let Some(error) = error {
            return match waiting {
                Waiting::Thread(o) if o.resume.is_some() && error.contains(NO_ROLLOUT) => {
                    self.refuse_open(o.id, (GONE, format!("session not found: {error}")))
                        .await
                }
                Waiting::Initialize(o)
                | Waiting::Account(o)
                | Waiting::Models(o)
                | Waiting::Thread(o) => self.refuse_open(o.id, (INTERNAL, error)).await,
                Waiting::Turn(prompt) => {
                    if self.turn.as_ref().is_some_and(|t| t.id == prompt) {
                        let turn = self.turn.take().expect("checked");
                        self.fail(turn.id, (INTERNAL, error)).await;
                    }
                }
                // Refused, there is none to give: an account on an API key, an older Codex. A read
                // that failed (the network) says nothing: what is known stays.
                Waiting::Limits => {
                    let code = message["error"]["code"].as_i64();
                    if !code.is_some_and(|code| [REFUSED, NOT_FOUND].contains(&code)) {
                        return;
                    }
                    if let Some(codex) = &mut self.codex {
                        codex.limits = json!({});
                    }
                    self.say_limits().await;
                }
                Waiting::Nothing => {}
            };
        }
        match waiting {
            Waiting::Initialize(opening) => {
                self.write_codex(json!({"method": "initialized"})).await;
                self.request("account/read", json!({}), Waiting::Account(opening))
                    .await;
            }
            Waiting::Account(opening) => {
                // Codex says what it ignores as it starts: this one ignores nothing.
                if let Some(codex) = self.codex.as_ref().filter(|c| c.ignored.is_empty()) {
                    codex::keep_ignored(&self.folders.paths, &codex.program, &codex.ignored);
                }
                let account = &result["account"];
                if account.is_null() && result["requiresOpenaiAuth"] == true {
                    // Tagged as a turn's login gone is: the daemon reads the code, never the text.
                    let why = format!("Codex is not signed in: {}", codex::PROVIDER.sign_in);
                    return self
                        .refuse_open_with(opening.id, (INTERNAL, why), Some("unauthorized"))
                        .await;
                }
                if let Some(why) = codex::refused_account(account) {
                    return self.refuse_open(opening.id, (INTERNAL, why)).await;
                }
                self.request("model/list", json!({}), Waiting::Models(opening))
                    .await;
            }
            Waiting::Models(opening) => {
                let models: Vec<Value> = result["data"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|m| m["hidden"] != true && m["model"].is_string())
                    .cloned()
                    .collect();
                if let Some(codex) = &mut self.codex {
                    codex.models = models;
                }
                let (method, params) = match &opening.resume {
                    Some(thread) => {
                        let mut params = opening.params.clone();
                        params["threadId"] = thread.clone().into();
                        // A resumed thread takes its environments from each turn.
                        params.as_object_mut().map(|p| p.remove("environments"));
                        ("thread/resume", params)
                    }
                    None => ("thread/start", opening.params.clone()),
                };
                self.request(method, params, Waiting::Thread(opening)).await;
            }
            Waiting::Thread(opening) => {
                let Some(codex) = &mut self.codex else { return };
                codex.thread = result["thread"]["id"].as_str().unwrap_or_default().into();
                let model = result["model"].as_str().unwrap_or_default();
                codex.model = if model_values(&codex.models).iter().any(|m| m == model) {
                    model.to_owned()
                } else {
                    codex
                        .models
                        .iter()
                        .find(|m| m["isDefault"] == true)
                        .or(codex.models.first())
                        .and_then(|m| m["model"].as_str())
                        .unwrap_or(model)
                        .to_owned()
                };
                codex.effort = match result["reasoningEffort"].as_str() {
                    Some(effort)
                        if efforts(&codex.models, &codex.model)
                            .iter()
                            .any(|e| e == effort) =>
                    {
                        effort.to_owned()
                    }
                    _ => default_effort(&codex.models, &codex.model),
                };
                codex.open = true;
                let mut answer = json!({"configOptions": config_options(codex)});
                if opening.resume.is_none() {
                    answer["sessionId"] = codex.thread.clone().into();
                }
                self.answer(opening.id, answer).await;
                if opening.one_question {
                    return;
                }
                // No parameters: an older Codex takes none, not even an empty object.
                self.request("account/rateLimits/read", Value::Null, Waiting::Limits)
                    .await;
            }
            Waiting::Limits => {
                if let Some(codex) = &mut self.codex {
                    codex.limits = match &result["rateLimits"] {
                        Value::Null => json!({}),
                        limits => limits.clone(),
                    };
                }
                self.say_limits().await;
            }
            Waiting::Turn(prompt) => {
                // Gone already when its completion came first; named already by `turn/started`.
                let Some(turn) = self
                    .turn
                    .as_mut()
                    .filter(|t| t.id == prompt && t.turn.is_none())
                else {
                    return;
                };
                let started = result["turn"]["id"].as_str().unwrap_or_default().to_owned();
                turn.turn = Some(started.clone());
                if turn.cancelled || turn.breach.is_some() {
                    self.interrupt(started).await;
                }
            }
            Waiting::Nothing => {}
        }
    }

    /// The session does not open: `codex` goes, and the bridge waits for the next.
    async fn refuse_open(&mut self, id: Value, why: Failure) {
        self.refuse_open_with(id, why, None).await;
    }

    /// `refuse_open`, the error carrying the provider's `code` when it has one.
    async fn refuse_open_with(&mut self, id: Value, (code, message): Failure, tag: Option<&str>) {
        self.from_codex = None;
        self.waiting.clear();
        if let Some(mut codex) = self.codex.take() {
            let _ = codex.child.kill().await;
        }
        let mut error = json!({"code": code, "message": message});
        if let Some(tag) = tag {
            error["data"] = json!({"code": tag});
        }
        self.send(json!({"jsonrpc": "2.0", "id": id, "error": error}))
            .await;
    }
}

/// Deletes a thread of Flottille's Codex with Codex's own `thread/delete`, which removes its
/// rollouts and its rows in Codex's databases under Codex's locks: a `codex app-server` started
/// bare for that alone, with no thread of its own and no turn.
pub fn delete_thread(folders: &codex::Folders, thread: &str) -> Result<(), String> {
    let mut server = Server::start(folders, Duration::from_secs(30))?;
    let deleted = server
        .request("initialize", initialize_params())
        .and_then(|_| server.write(json!({"method": "initialized"})))
        .and_then(|()| server.request("thread/delete", json!({"threadId": thread})));
    server.end();
    deleted.map(|_| ())
}

/// The options a session of Flottille's Codex would offer, its models and the efforts of its
/// default one, read with `model/list` from a `codex app-server` started bare for that alone:
/// its account read as a session's is, and no thread, no turn (`docs/agents.md`, "The models").
pub fn list_models(folders: &codex::Folders, limit: Duration) -> Result<Value, String> {
    let mut server = Server::start(folders, limit)?;
    let listed = (|| {
        server.request("initialize", initialize_params())?;
        server.write(json!({"method": "initialized"}))?;
        let read = server.request("account/read", json!({}))?;
        codex::keep_ignored(&folders.paths, &server.program, &server.ignored);
        if let Some(why) = server.ignored.refusal() {
            return Err(why);
        }
        if read["account"].is_null() && read["requiresOpenaiAuth"] == true {
            // What a session's refused login says, not the bridge's own words.
            return Err(crate::turn_failures::CODEX_LOGIN.to_owned());
        }
        if let Some(why) = codex::refused_account(&read["account"]) {
            return Err(why);
        }
        server.request("model/list", json!({}))
    })();
    server.end();
    let models: Vec<Value> = listed?["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["hidden"] != true && m["model"].is_string())
        .cloned()
        .collect();
    let model = models
        .iter()
        .find(|m| m["isDefault"] == true)
        .or(models.first())
        .and_then(|m| m["model"].as_str())
        .unwrap_or_default()
        .to_owned();
    let effort = default_effort(&models, &model);
    Ok(options(&models, &model, &effort))
}

/// The windows of the usage limits of Codex's account, read from a `codex app-server` started bare
/// for that alone: no thread and no turn, so nothing of the quota.
pub fn read_limits(folders: &codex::Folders, limit: Duration) -> Result<Value, String> {
    let mut server = Server::start(folders, limit)?;
    let read = server
        .request("initialize", initialize_params())
        .and_then(|_| server.write(json!({"method": "initialized"})))
        .and_then(|()| server.request("account/rateLimits/read", Value::Null));
    server.end();
    Ok(limit_windows(&read?["rateLimits"]))
}

/// A `codex app-server` started bare for a few requests of the daemon's, with a time limit; or, for the
/// start check of OpenCode, its ACP agent, which speaks the same way.
pub struct Server {
    /// What is started, for a sentence.
    name: &'static str,
    /// It speaks ACP, each message with its `jsonrpc`.
    acp: bool,
    program: PathBuf,
    group: crate::children::Group,
    stdin: Option<std::process::ChildStdin>,
    answers: std::sync::mpsc::Receiver<Value>,
    /// The switches of its bare mode it said it ignores.
    pub ignored: codex::Ignored,
    /// How many requests it was sent.
    sent: u64,
    /// All it said, for the start check (`watched`).
    pub heard: Vec<Value>,
    watched: bool,
    deadline: std::time::Instant,
}

impl Server {
    fn start(folders: &codex::Folders, limit: Duration) -> Result<Server, String> {
        let program = codex::prepare(folders, None)?;
        let mut command = std::process::Command::new(&program);
        codex::withhold(&mut command);
        command
            .args(codex::ARGUMENTS)
            .envs(folders.environment())
            .current_dir(codex::folder(&folders.paths).join("home"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        Server::spawn("codex", &mut command, limit)
            .map_err(|e| format!("cannot start {}: {e}", program.display()))
    }

    /// The app server `command` starts, all it says kept.
    pub fn watched(
        command: &mut std::process::Command,
        limit: Duration,
    ) -> std::io::Result<Server> {
        let mut server = Server::spawn("codex", command, limit)?;
        server.watched = true;
        Ok(server)
    }

    /// The ACP agent `name` that `command` starts, all it says kept.
    pub fn acp(
        name: &'static str,
        command: &mut std::process::Command,
        limit: Duration,
    ) -> std::io::Result<Server> {
        let mut server = Server::spawn(name, command, limit)?;
        (server.watched, server.acp) = (true, true);
        Ok(server)
    }

    /// The server `command` starts, its input and its output piped.
    fn spawn(
        name: &'static str,
        command: &mut std::process::Command,
        limit: Duration,
    ) -> std::io::Result<Server> {
        use std::io::BufRead;
        let mut group = crate::children::Group::spawn(command)?;
        let stdin = group.child().stdin.take().expect("piped");
        let stdout = group.child().stdout.take().expect("piped");
        let (lines, answers) = std::sync::mpsc::channel::<Value>();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if let Ok(message) = serde_json::from_str(&line)
                    && lines.send(message).is_err()
                {
                    break;
                }
            }
        });
        Ok(Server {
            name,
            acp: false,
            program: command.get_program().into(),
            group,
            stdin: Some(stdin),
            answers,
            ignored: codex::Ignored::default(),
            sent: 0,
            heard: Vec::new(),
            watched: false,
            deadline: std::time::Instant::now() + limit,
        })
    }

    pub fn write(&mut self, message: Value) -> Result<(), String> {
        use std::io::Write;
        let name = self.name;
        let stdin = self.stdin.as_mut().ok_or_else(|| format!("{name} went"))?;
        writeln!(stdin, "{message}")
            .and_then(|()| stdin.flush())
            .map_err(|e| format!("{name} went: {e}"))
    }

    fn send(&mut self, method: &str, params: Value) -> Result<u64, String> {
        self.sent += 1;
        let mut request = json!({"id": self.sent, "method": method, "params": params});
        if self.acp {
            request["jsonrpc"] = "2.0".into();
        }
        self.write(request)?;
        Ok(self.sent)
    }

    fn next(&mut self) -> Result<Value, String> {
        use std::sync::mpsc::RecvTimeoutError;
        let left = self
            .deadline
            .saturating_duration_since(std::time::Instant::now());
        let message = self.answers.recv_timeout(left).map_err(|e| match e {
            RecvTimeoutError::Timeout => format!("{} did not answer in time", self.name),
            RecvTimeoutError::Disconnected => format!("{} ended before it answered", self.name),
        })?;
        if message["method"] == "configWarning" {
            self.ignored.add(codex::Ignored::of(&message["params"]));
        }
        if self.watched {
            self.heard.push(message.clone());
        }
        Ok(message)
    }

    /// A turn played to its end: the turn as Codex completes it, which may come before the answer
    /// to its start. A request of Codex's own is refused, as in a session.
    pub fn turn(&mut self, params: Value) -> Result<Value, String> {
        let thread = params["threadId"].clone();
        let id = self.send("turn/start", params)?;
        loop {
            let message = self.next()?;
            let asked = message["method"].is_string() && !message["id"].is_null();
            if asked {
                self.write(json!({"id": message["id"], "error": {"code": NOT_FOUND,
                    "message": "Flottille takes no request of Codex's"}}))?;
            } else if message["method"] == "turn/completed"
                && message["params"]["threadId"] == thread
            {
                return Ok(message["params"]["turn"].clone());
            } else if message["id"] == id
                && let Some(error) = message["error"]["message"].as_str()
            {
                return Err(error.to_owned());
            }
        }
    }

    /// The request sent, and its answer's result. What an ACP agent asks meanwhile (a permission) is
    /// refused.
    pub fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.send(method, params)?;
        loop {
            let message = self.next()?;
            if self.acp && message["method"].is_string() && !message["id"].is_null() {
                self.write(json!({"jsonrpc": "2.0", "id": message["id"], "error": {
                    "code": NOT_FOUND, "message": "Flottille takes no request here"}}))?;
            }
            if message["id"] == id && message.get("method").is_none() {
                return match message["error"]["message"].as_str() {
                    Some(error) => Err(error.to_owned()),
                    None => Ok(message["result"].clone()),
                };
            }
        }
    }

    /// The program files that run behind it.
    pub fn programs(&self) -> Vec<PathBuf> {
        self.group.programs()
    }

    /// Its input closed, `codex` ends by itself; one that does not is killed.
    pub fn end(mut self) {
        drop(self.stdin.take());
        let _ = self.group.end(Duration::from_secs(2));
    }
}

pub fn initialize_params() -> Value {
    json!({"clientInfo": {"name": "flottille", "title": "Flottille", "version": VERSION},
        "capabilities": {"experimentalApi": true}})
}

/// An item of a bare thread: the prompt, a reply or a thought, a call of Flottille's server, the
/// two resource lists Codex names as its own server's, or a compaction.
pub fn is_bare(item: &Value) -> bool {
    let kind = item["type"].as_str().unwrap_or("?");
    if kind != "mcpToolCall" {
        return BARE_ITEMS.contains(&kind);
    }
    let lists = &RESOURCE_TOOLS[..2];
    item["server"] == MCP_SERVER
        || item["server"] == "codex" && item["tool"].as_str().is_some_and(|t| lists.contains(&t))
}

fn initialize() -> Value {
    json!({
        "protocolVersion": 1,
        "agentCapabilities": {
            "loadSession": false,
            "promptCapabilities": {"image": true, "audio": false, "embeddedContext": false},
            "mcpCapabilities": {"http": true, "sse": false},
            "sessionCapabilities": {"resume": {}},
        },
        "agentInfo": {"name": "flottille-codex-bridge", "version": VERSION},
        "authMethods": [],
    })
}

/// The program of the session being prepared, once it is ready; never, when none is.
async fn prepared(preparing: &mut Option<Preparing>) -> Result<PathBuf, String> {
    match preparing {
        Some(preparing) => (&mut preparing.ready)
            .await
            .unwrap_or_else(|error| Err(error.to_string())),
        None => std::future::pending().await,
    }
}

/// The `turn/start` to ask again, once it is time; never, when there is none.
async fn due(again: &Option<(tokio::time::Instant, Value)>) -> Value {
    match again {
        Some((at, start)) => {
            tokio::time::sleep_until(*at).await;
            start.clone()
        }
        None => std::future::pending().await,
    }
}

/// Whether a failed turn's `codexErrorInfo` is of a login refused. With no login at all, Codex
/// 0.166.0 ends the turn with the 401 its request got, as the connection's failure
/// (`httpConnectionFailed`), not as `unauthorized`.
fn signed_out(info: &Value) -> bool {
    info == "unauthorized"
        || info
            .as_object()
            .is_some_and(|kinds| kinds.values().any(|kind| kind["httpStatusCode"] == 401))
}

async fn next(receiver: &mut Option<mpsc::UnboundedReceiver<Value>>) -> Option<Value> {
    match receiver {
        Some(receiver) => receiver.recv().await,
        None => std::future::pending().await,
    }
}

/// The agent's instructions and tools, from `_meta.codex` as the daemon sets it; anything else
/// is refused.
fn bare_options(meta: &Value) -> Result<(String, Vec<String>), String> {
    let options = meta["codex"]
        .as_object()
        .ok_or("the session has no Codex options: bare mode needs them")?;
    if let Some(key) = options
        .keys()
        .find(|key| !["instructions", "tools"].contains(&key.as_str()))
    {
        return Err(format!("the Codex bridge does not take the option {key}"));
    }
    let instructions = options
        .get("instructions")
        .and_then(Value::as_str)
        .ok_or("bare mode needs Flottille's own instructions")?;
    let tools = options
        .get("tools")
        .and_then(Value::as_array)
        .and_then(|tools| {
            tools
                .iter()
                .map(|t| {
                    t.as_str()
                        .filter(|t| t.starts_with(codex::PROVIDER.tool_prefix))
                        .map(str::to_owned)
                })
                .collect::<Option<Vec<_>>>()
        })
        .ok_or("`tools` must be a list of Flottille's tools, as Codex names them")?;
    Ok((instructions.to_owned(), tools))
}

/// Flottille's MCP server, the only one bare mode takes, as the thread's configuration names it.
fn mcp_server(servers: &Value, tools: &[String]) -> Result<Value, String> {
    let servers = servers.as_array().map(Vec::as_slice).unwrap_or_default();
    // The Auto judge has no tool, and so no server at all (`judge.rs`).
    if servers.is_empty() && tools.is_empty() {
        return Ok(json!({}));
    }
    let [server] = servers else {
        return Err("not bare: a session needs Flottille's MCP server, and no other".into());
    };
    let url = server["url"].as_str();
    if server["name"] != MCP_SERVER || server["type"] != "http" || url.is_none() {
        return Err("not bare: a session needs Flottille's MCP server, and no other".into());
    }
    let headers: serde_json::Map<String, Value> = server["headers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|h| Some((h["name"].as_str()?.to_owned(), h["value"].clone())))
        .collect();
    Ok(codex::server(
        url.unwrap_or_default(),
        &Value::Object(headers),
        tools,
    ))
}

/// The session's options: the models Codex listed, and the efforts of the one set.
fn config_options(codex: &Codex) -> Value {
    options(&codex.models, &codex.model, &codex.effort)
}

/// The options of these models, `model` the one set with `effort`.
fn options(models: &[Value], model: &str, effort: &str) -> Value {
    let values: Vec<Value> = models
        .iter()
        .filter_map(|model| {
            let value = model["model"].as_str()?;
            let name = model["displayName"].as_str().unwrap_or(value);
            let mut row = json!({"value": value, "name": name});
            if let Some(said) = model["description"]
                .as_str()
                .filter(|said| !said.is_empty())
            {
                row["description"] = said.into();
            }
            Some(row)
        })
        .collect();
    let levels: Vec<Value> = efforts(models, model)
        .iter()
        .map(|level| json!({"value": level, "name": level}))
        .collect();
    let mut options = vec![
        json!({"id": "model", "name": "Model", "category": "model", "type": "select",
        "currentValue": model, "options": values}),
    ];
    if !levels.is_empty() {
        options.push(
            json!({"id": "effort", "name": "Effort", "category": "thought_level",
            "type": "select", "currentValue": effort, "options": levels}),
        );
    }
    Value::Array(options)
}

fn model_values(models: &[Value]) -> Vec<String> {
    models
        .iter()
        .filter_map(|m| m["model"].as_str().map(str::to_owned))
        .collect()
}

/// The reasoning efforts a model offers, those Flottille knows.
pub fn efforts(models: &[Value], model: &str) -> Vec<String> {
    models
        .iter()
        .find(|m| m["model"] == model)
        .and_then(|m| m["supportedReasoningEfforts"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|e| e["reasoningEffort"].as_str())
        .filter(|effort| EFFORTS.contains(effort))
        .map(str::to_owned)
        .collect()
}

/// The effort a model starts with: its own default, else, when that one is not offered, the middle
/// of those that are. Empty when it offers none.
fn default_effort(models: &[Value], model: &str) -> String {
    let offered = efforts(models, model);
    models
        .iter()
        .find(|m| m["model"] == model)
        .and_then(|m| m["defaultReasoningEffort"].as_str())
        .filter(|own| offered.iter().any(|effort| effort == own))
        .or(middle_effort(&offered).map(String::as_str))
        .unwrap_or_default()
        .to_owned()
}

/// The account's limits with what an `account/rateLimits/updated` says of them: it names the
/// windows that moved, and leaves out the others. One of another meter than the one read (a model
/// with limits of its own) is not theirs.
fn update_limits(limits: &mut Value, updated: &Value) {
    let (read, said) = (&limits["limitId"], &updated["limitId"]);
    if !read.is_null() && !said.is_null() && read != said {
        return;
    }
    if limits.is_null() {
        *limits = json!({});
    }
    for window in LIMIT_WINDOWS {
        if updated[window].is_object() {
            limits[window] = updated[window].clone();
        }
    }
}

/// The windows of the account's limits as the daemon takes them of any provider: how long each is
/// in minutes, the share used in percent, and when it resets in milliseconds since the epoch.
fn limit_windows(limits: &Value) -> Value {
    LIMIT_WINDOWS
        .iter()
        .map(|window| &limits[*window])
        .filter_map(|window| {
            Some(json!({
                "minutes": window["windowDurationMins"].as_u64(),
                "used_percent": window["usedPercent"].as_f64()?.round().max(0.) as u64,
                "resets_at": window["resetsAt"].as_u64().map(|seconds| seconds * 1000),
            }))
        })
        .collect()
}

/// A process's end as an exit code: its own, or 128 and the signal that ended it.
fn exit_code(status: ExitStatus) -> u8 {
    match (status.code(), status.signal()) {
        (Some(code), _) => code as u8,
        (_, Some(signal)) => 128u8.saturating_add(signal as u8),
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_flottille_s_http_server_and_its_tools_are_taken() {
        let ours = json!([{"type": "http", "name": "flottille", "url": "http://127.0.0.1:1/mcp",
            "headers": [{"name": "Authorization", "value": "Bearer t"}]}]);
        let tools = ["mcp__flottille__report".to_owned()];
        let server = mcp_server(&ours, &tools).unwrap();
        assert_eq!(server["flottille"]["enabled_tools"], json!(["report"]));
        assert_eq!(
            server["flottille"]["http_headers"],
            json!({"Authorization": "Bearer t"})
        );
        for servers in [
            json!([]),
            json!([{"type": "http", "name": "other", "url": "u"}]),
            json!([{"type": "stdio", "name": "flottille", "command": "sh"}]),
            json!([ours[0], {"type": "http", "name": "more", "url": "u"}]),
        ] {
            assert!(mcp_server(&servers, &tools).is_err(), "{servers}");
        }
        // A session with no tool, the Auto judge's, takes no server.
        assert_eq!(mcp_server(&json!([]), &[]).unwrap(), json!({}));
        assert!(mcp_server(&ours, &[]).is_ok());
    }

    #[test]
    fn the_options_are_the_instructions_and_flottille_s_tools_only() {
        let meta = json!({"codex": {"instructions": "Be brief.",
            "tools": ["mcp__flottille__report"]}});
        assert_eq!(
            bare_options(&meta).unwrap(),
            (
                "Be brief.".to_owned(),
                vec!["mcp__flottille__report".to_owned()]
            )
        );
        for meta in [
            json!({}),
            json!({"codex": {"tools": []}}),
            json!({"codex": {"instructions": "x", "tools": ["shell"]}}),
            json!({"codex": {"instructions": "x", "tools": [], "sandbox": "danger-full-access"}}),
        ] {
            assert!(bare_options(&meta).is_err(), "{meta}");
        }
    }
}
