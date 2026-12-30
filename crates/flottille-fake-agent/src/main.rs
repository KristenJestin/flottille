//! A scripted ACP agent for Flottille's tests: it speaks ACP v1 on stdio, as an adapter does, and
//! does what a script says, so that no test ever runs a real agent.
//!
//! # Its folder
//!
//! Everything goes through one folder, named by `FLOTTILLE_FAKE_AGENT_DIR`, or, when it is not
//! set, the folder of the path it was started by (a link to it in a folder of its own, for each
//! provider a test stands it for):
//!
//! - `script.json`, written by the test (optional: without it, every prompt is answered `ok`);
//! - `received.jsonl`, written by the agent: one JSON object per line, appended, for every message
//!   it received (`{"pid", "received": <the JSON-RPC message as it came>}`), and for what it did
//!   that a test checks (`{"pid", "started": true, "env": {…}}`, `{"pid", "permission": <the
//!   client's answer>}`, `{"pid", "mcp": {"status", "body"}}`); `env` holds the variables it was
//!   started with whose names start with `OPENCODE_` or `XDG_`, and `CLAUDE_CONFIG_DIR` (the
//!   account it runs on), a password's value as `set` (or empty, when it is);
//! - `sessions/<id>.jsonl`, the history of each session, so that a new process can load it;
//! - `played.json`, how many times each turn with `times` was played, across processes;
//! - `kept.json`, the values `keep` kept, across processes.
//!
//! # The script
//!
//! ```json
//! {
//!   "load": true,
//!   "resume": true,
//!   "linger": false,
//!   "child": false,
//!   "detached": false,
//!   "daemonized": false,
//!   "stall": false,
//!   "models": ["fake-small", "fake-large"],
//!   "efforts": ["low", "high"],
//!   "turns": [
//!     {"when": "hello", "do": [{"think": "a greeting"}, {"say": "Hello!"}], "stop": "end_turn"}
//!   ]
//! }
//! ```
//!
//! - `load`, `resume`: whether `initialize` offers `session/load` and `session/resume` (both by
//!   default). A loaded session replays its history first; a resumed one does not.
//! - `delete`: whether `initialize` offers `session/delete`, which removes the session's history
//!   (false by default).
//! - `images`: whether `initialize` says the agent takes images in a prompt (false by default).
//! - `pdf`: whether it says, as Flottille's Claude bridge does, that it takes a PDF.
//! - `init_wait`: milliseconds `initialize` waits before it answers, for an agent whose capabilities
//!   the daemon does not know yet (none by default).
//! - `linger`: keep running once standard input closes, as an orphan would (false by default).
//! - `child`: start a `sleep` in the process group at startup, recording its pid (`{"child": <pid>}`).
//! - `detached`: start a `sleep` in a session of its own at startup, as a helper that detaches
//!   (an ssh control master, an agent of gpg), recording its pid (`{"detached": <pid>}`).
//! - `daemonized`: start a `sleep` that detaches the usual way at startup (a fork whose parent
//!   exits, and whose child starts a session of its own: git's `credential-cache--daemon`, glibc's
//!   `daemon()`), so that it is handed to the daemon as their subreaper, recording its pid
//!   (`{"daemonized": <pid>}`).
//! - `stall`: never answer `session/new`, `session/load` or `session/resume`: an agent stuck while
//!   it opens.
//! - `die_on_open`: exit with that code on `session/new`, `session/load` or `session/resume`: an
//!   agent whose process dies before it takes a prompt.
//! - `open_error`: answer `session/new`, `session/load` and `session/resume` with an error of that
//!   message: an agent that cannot open a session at all.
//! - `exit_after_open_error`: exit with that code once `open_error` is answered: an agent that
//!   refuses a login and then goes.
//! - `load_error`: answer `session/load` and `session/resume` with ACP's "resource not found" error
//!   (-32002) of that message, a new session opening as usual: an agent whose session file is lost
//!   or corrupt.
//! - `load_error_code`, `load_error_data`: that error's code and `data`, for an agent that says it
//!   its own way (OpenCode).
//! - `lists`: the ids of the sessions `session/list` answers, which is offered when it is there.
//! - `models`, `efforts`: the values of the `model` and `thought_level` options, the first one
//!   current; no effort option without `efforts`.
//! - `model_rows`: the name and the description a model's row carries, by value (`{"default":
//!   {"name": "Default (recommended)", "description": "Opus 5.5 (1M context)"}}`), as Claude's
//!   adapter words its `default`; a model with no entry here is named by its value.
//! - `refuse`: values the options list but `session/set_config_option` refuses, as an agent whose
//!   catalogue lists a model its account cannot take.
//! - `broken`: values `session/set_config_option` answers with an internal error, as an agent
//!   that could not reach its service.
//! - `takes`: values `session/set_config_option` sets another one for (`{"fake-large":
//!   "fake-small"}`), as an agent that falls back to another model.
//! - `model_efforts`: the efforts of each model that has its own (`{"fake-large": ["low"]}`), the
//!   others having `efforts`; a model set keeps the effort when it has it, else its first.
//! - `said_efforts`: each model's row says that model's efforts in its `_meta`
//!   (`{"flottille": {"efforts": [...]}}`), as Flottille's Claude bridge does (false by default).
//! - `set_wait`: milliseconds `session/set_config_option` waits before it answers (none by
//!   default).
//! - `turns`: a prompt plays the first turn whose `when` is in its text, the digest of the memory
//!   (`<flottille_memory>`, the words of earlier sessions) left out; a prompt matching none is
//!   answered `ok`. `stop` is the stop reason (`end_turn` by default). A turn with `"times": n`
//!   is played n times at most, by every process of the folder together: after that it is skipped,
//!   and the prompt plays the next turn that matches. `answer_usage` is the `usage` its answer
//!   carries, as OpenCode's does (none by default). A turn with `"error": "message"` plays its
//!   steps, then answers the prompt with an error of that message, as an adapter whose provider
//!   failed the turn (Claude's bridge, signed out) does; with `error_data` beside it, the error is
//!   ACP's internal one (-32603) and carries that `data`, as OpenCode's.
//! - `prompt_cache`: the answer of every prompt carries the prompt cache's counts, as a model's
//!   API keeps one: a system prompt (Claude's `_meta`, or the file OpenCode's configuration names)
//!   of at least that many characters is written to the cache at its first prompt
//!   (`cachedWriteTokens`, its length) and read from it at every later one, by any process of the
//!   folder (`cachedReadTokens`); a shorter one is neither (none by default).
//!
//! The steps of a turn, in order:
//!
//! | Step | What the agent does |
//! |---|---|
//! | `{"say": "text"}` | an `agent_message_chunk` |
//! | `{"say": "text", "message": "m1"}` | the same, its `messageId` `m1`: the chunks that share one belong to one message |
//! | `{"say_clock": true}` | an `agent_message_chunk` of the wall clock in milliseconds since the epoch and a space, as it is sent: a measure of how long a piece takes to the store |
//! | `{"say_variable": "NAME"}` | the value of that variable of its environment, in three `agent_message_chunk`s |
//! | `{"update": {…}}` | that session update, as it is |
//! | `{"recall": true}` | an `agent_message_chunk` saying what the user said earlier in this session (`earlier you said: a | b`): the proof that a session kept its history |
//! | `{"server_event": {"type": "session.status", "properties": {…}}}` | that event on the agent's own HTTP server, of this session ("Its server", below), its `properties.status.next_in` milliseconds turned into the instant `next` |
//! | `{"think": "text"}` | an `agent_thought_chunk` |
//! | `{"usage": {"used": 190000, "size": 200000}}` | a `usage_update` |
//! | `{"compaction": true}` | a completed tool call carrying `_meta.jetbrains.air.contextCompaction`, as the Claude adapter reports a compaction |
//! | `{"permission": {"tool": "Bash", "title": "ls"}}` | a `session/request_permission` for that tool, answer recorded |
//! | `{"permission": {"title": "x", "untyped": true}}` | the same with no `_meta.claudeCode.toolName`: a request that has only a title |
//! | `{"mcp": {"tool": "fs_list", "arguments": {}}}` | calls the tool on the session's first HTTP MCP server (initialize, then `tools/call`), as a tool call; the answer recorded; a refusal ends the call `failed`, its text as the content |
//! | `{"mcp": {"tool": "agent_launch", "arguments": {…}, "keep": "w1"}}` | the same, and keeps the first agent id (12 hexadecimal digits) of the answer's text under that name |
//! | `{"mcp": {"tool": "fs_list", "arguments": {}, "quiet": true}}` | the same without its tool call's session updates: an MCP call that lands before the updates around it |
//! | `{"mcp": {"tool": "fs_list", "arguments": {}, "keyed": true}}` | the same, the call carrying its tool call's id as its call key (`_meta`, `claudecode/toolUseId`), as Claude Code's do |
//! | `{"mcp": {"tool": "run", "arguments": {…}, "cancellable": true}}` | the same, and a cancel of the turn while the call waits gives it up as Claude Code does: its HTTP request is closed, recorded `{"mcp": {"cancelled": true}}`, and the turn ends `cancelled` |
//!
//! In the texts of an `mcp` step's arguments, `{kept:w1}` is replaced by the value kept under
//! `w1`, `{prompt:request}` by the first request number (`#3`) of the turn's prompt (a number
//! when it is the whole text), and
//! `{prompt:agent}` by the first agent id of the turn's prompt. Together they let a scripted lead
//! launch a worker and write to it, or a parent answer the request its child's ask names.
//! `{prompt:pasted}` is the path the first pasted text's marker of the prompt says to read it at,
//! and `{prompt:file}` the first attached file's.
//! | `{"wait": 500}` | waits that many milliseconds; a cancel ends the turn `cancelled` |
//! | `{"hold": "release"}` | waits until a file of that name exists in the agent's folder (the test creates it), so that a turn lasts exactly as long as the test needs; a cancel ends the turn `cancelled` |
//! | `{"hang": true}` | goes silent until the turn is cancelled |
//! | `{"child": true}` | starts a `sleep` in its own process group, as the CLI the adapter runs would be, and records its pid (`{"child": <pid>}`) |
//! | `{"die": 3}` | exits at once with that code |
//!
//! # Its server
//!
//! Started with `--port=<n>`, it serves `GET /global/event` on that port of 127.0.0.1, as OpenCode
//! does beside its ACP agent: a stream of events, to who gives the password of
//! `OPENCODE_SERVER_PASSWORD` (401 without it).
//!
//! # OpenCode's start check
//!
//! Given models of its own by OpenCode's configuration, it plays Flottille's start check
//! (`check.rs`).

mod check;

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

/// `--after-eof <program> [args..]`: waits until its standard input is closed, then becomes the
/// program. A test holds the other end of the pipe, so that the program runs when the test's
/// binary ends however it ended, a kill included (#809): the test harness's way to end the daemon
/// a killed test left, which no `Drop` could.
fn after_eof(mut args: impl Iterator<Item = std::ffi::OsString>) -> ! {
    use std::os::unix::process::CommandExt;
    let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
    let program = args.next().expect("--after-eof <program> [args..]");
    let error = std::process::Command::new(program).args(args).exec();
    panic!("the program did not start: {error}");
}

fn main() {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|first| first == "--after-eof") {
        after_eof(args);
    }
    let dir = match std::env::var_os("FLOTTILLE_FAKE_AGENT_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(std::env::args_os().next().expect("a program name"))
            .parent()
            .expect("FLOTTILLE_FAKE_AGENT_DIR is not set, and the program has no folder")
            .to_owned(),
    };
    let script = match std::fs::read_to_string(dir.join("script.json")) {
        Ok(text) => serde_json::from_str(&text).expect("script.json is not JSON"),
        Err(_) => json!({}),
    };
    if check::answered(&dir, &script) {
        return;
    }
    if let Some(config) = check::configuration() {
        return check::serve(&dir, &script, &config);
    }
    let agent = Agent {
        record: Record(dir.join("received.jsonl")),
        dir: dir.clone(),
        sessions: dir.join("sessions"),
        script,
        out: Arc::new(Mutex::new(std::io::stdout())),
        next_request: 0,
        options: HashMap::new(),
        listeners: Arc::default(),
        error_data: Value::Null,
    };
    let port = std::env::args().find_map(|arg| arg.strip_prefix("--port=")?.parse().ok());
    if let Some(port) = port {
        serve_events(port, agent.listeners.clone());
    }
    let env: Map<String, Value> = std::env::vars()
        .filter(|(name, _)| {
            name.starts_with("OPENCODE_") || name.starts_with("XDG_") || name == "CLAUDE_CONFIG_DIR"
        })
        .map(|(name, value)| {
            let value = if name.ends_with("_PASSWORD") {
                // Never written down; an empty one shows.
                if value.is_empty() { "" } else { "set" }.to_owned()
            } else {
                value
            };
            (name, Value::String(value))
        })
        .collect();
    agent.record.write(json!({"started": true, "env": env}));
    if agent.script["child"] == true {
        agent.start_child();
    }
    if agent.script["detached"] == true {
        agent.start_detached();
    }
    if agent.script["daemonized"] == true {
        agent.start_daemonized();
    }
    let linger = agent.script["linger"] == true;

    // A reader thread so that a cancel or an answer to a permission request arrives while a turn
    // plays.
    let (requests, incoming) = mpsc::channel::<Value>();
    let (answers, answered) = mpsc::channel::<Value>();
    let record = agent.record.clone();
    let cancelled = Arc::new(Mutex::new(false));
    let cancel = cancelled.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            record.write(json!({"received": message}));
            if message.get("method").is_none() {
                let _ = answers.send(message);
            } else if message["method"] == "session/cancel" {
                *cancel.lock().unwrap() = true;
            } else if requests.send(message).is_err() {
                break;
            }
        }
        if linger {
            loop {
                std::thread::sleep(Duration::from_secs(3600));
            }
        }
        std::process::exit(0);
    });
    let mut agent = agent;
    for request in incoming {
        let id = request["id"].clone();
        if request["method"] == "session/set_config_option"
            && agent.script["broken"]
                .as_array()
                .is_some_and(|broken| broken.contains(&request["params"]["value"]))
        {
            agent.send(json!({"jsonrpc": "2.0", "id": id,
                "error": {"code": -32603, "message": "the service could not be reached"}}));
            continue;
        }
        // ACP's "resource not found", as an agent says of a session it no longer has.
        if matches!(
            request["method"].as_str(),
            Some("session/load" | "session/resume")
        ) && let Some(message) = agent.script["load_error"].as_str()
        {
            let code = agent.script["load_error_code"].as_i64().unwrap_or(-32002);
            let data = &agent.script["load_error_data"];
            agent.send(json!({"jsonrpc": "2.0", "id": id,
                "error": {"code": code, "message": message, "data": data}}));
            continue;
        }
        let answer = agent.handle(&request, &answered, &cancelled);
        match answer {
            Ok(result) => agent.send(json!({"jsonrpc": "2.0", "id": id, "result": result})),
            Err(message) => {
                let error = match agent.error_data.take() {
                    Value::Null => json!({"code": -32602, "message": message}),
                    data => json!({"code": -32603, "message": message, "data": data}),
                };
                agent.send(json!({"jsonrpc": "2.0", "id": id, "error": error}));
                if let Some(code) = agent.script["exit_after_open_error"].as_i64() {
                    std::process::exit(code as i32);
                }
            }
        }
    }
}

#[derive(Clone)]
struct Record(PathBuf);

impl Record {
    fn write(&self, entry: Value) {
        let mut entry = entry;
        entry["pid"] = std::process::id().into();
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.0)
            .expect("cannot write received.jsonl");
        // One write: the agents of a tree share the file, and their lines must not mix.
        file.write_all(format!("{entry}\n").as_bytes()).unwrap();
    }
}

struct Agent {
    record: Record,
    dir: PathBuf,
    sessions: PathBuf,
    script: Value,
    out: Arc<Mutex<std::io::Stdout>>,
    next_request: u64,
    /// The current value of each option, per session.
    options: HashMap<String, Map<String, Value>>,
    /// Who listens to the events of its server.
    listeners: Listeners,
    /// The `data` of the error the prompt is answered with.
    error_data: Value,
}

type Listeners = Arc<Mutex<Vec<TcpStream>>>;

/// OpenCode's event stream on `port`, each listener that gives the password kept in `listeners`.
fn serve_events(port: u16, listeners: Listeners) {
    let password = std::env::var("OPENCODE_SERVER_PASSWORD").unwrap_or_default();
    let authorization = format!(
        "authorization: basic {}",
        base64(format!("opencode:{password}").as_bytes())
    );
    let server = TcpListener::bind(("127.0.0.1", port)).expect("the port of --port is free");
    std::thread::spawn(move || {
        for stream in server.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut head = Vec::new();
            for line in BufReader::new(&stream).lines() {
                match line {
                    Ok(line) if !line.is_empty() => head.push(line),
                    _ => break,
                }
            }
            let asks = head
                .first()
                .is_some_and(|line| line.starts_with("GET /global/event "));
            // The name of the header and of its scheme are of any case, never its value.
            let known = head.iter().any(|line| {
                line.len() == authorization.len()
                    && line[..21].eq_ignore_ascii_case(&authorization[..21])
                    && line[21..] == authorization[21..]
            });
            if !asks || !known {
                let status = if known {
                    "404 Not Found"
                } else {
                    "401 Unauthorized"
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                continue;
            }
            // Kept before it is answered: who was answered misses no event.
            let mut listeners = listeners.lock().unwrap();
            let connected = json!({"payload": {"type": "server.connected", "properties": {}}});
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n\
                 event: message\ndata: {connected}\n\n"
            );
            listeners.push(stream);
        }
    });
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for three in bytes.chunks(3) {
        let mut word = [0; 3];
        word[..three.len()].copy_from_slice(three);
        let word = u32::from_be_bytes([0, word[0], word[1], word[2]]);
        for digit in 0..4 {
            let index = (word >> (18 - 6 * digit)) & 63;
            out.push(match digit <= three.len() {
                true => char::from(DIGITS[index as usize]),
                false => '=',
            });
        }
    }
    out
}

impl Agent {
    fn send(&self, message: Value) {
        let mut out = self.out.lock().unwrap();
        writeln!(out, "{message}").unwrap();
        out.flush().unwrap();
    }

    fn notify(&self, session: &str, update: Value) {
        self.send(json!({"jsonrpc": "2.0", "method": "session/update",
            "params": {"sessionId": session, "update": update}}));
    }

    fn handle(
        &mut self,
        request: &Value,
        answered: &Receiver<Value>,
        cancelled: &Mutex<bool>,
    ) -> Result<Value, String> {
        let params = &request["params"];
        let session = params["sessionId"].as_str().unwrap_or_default().to_owned();
        let method = request["method"].as_str().unwrap_or_default();
        let opens = matches!(method, "session/new" | "session/load" | "session/resume");
        if opens && let Some(code) = self.script["die_on_open"].as_i64() {
            std::process::exit(code as i32);
        }
        if opens && let Some(message) = self.script["open_error"].as_str() {
            return Err(message.to_owned());
        }
        if self.script["stall"] == true
            && method.starts_with("session/")
            && method != "session/prompt"
        {
            loop {
                std::thread::sleep(Duration::from_secs(3600));
            }
        }
        match method {
            "initialize" => {
                if let Some(ms) = self.script["init_wait"].as_u64() {
                    std::thread::sleep(Duration::from_millis(ms));
                }
                let mut capabilities = json!({
                    "loadSession": self.script["load"] != false,
                    "promptCapabilities": {"image": self.script["images"] == true, "embeddedContext": true},
                    "mcpCapabilities": {"http": true},
                    "sessionCapabilities": {},
                });
                if self.script["pdf"] == true {
                    capabilities["_meta"] = json!({"flottille": {"pdf": true}});
                }
                if self.script["resume"] != false {
                    capabilities["sessionCapabilities"]["resume"] = json!({});
                }
                if self.script["lists"].is_array() {
                    capabilities["sessionCapabilities"]["list"] = json!({});
                }
                if self.script["delete"] == true {
                    capabilities["sessionCapabilities"]["delete"] = json!({});
                }
                Ok(json!({
                    "protocolVersion": 1,
                    "agentCapabilities": capabilities,
                    "agentInfo": {"name": "flottille-fake-agent", "version": env!("CARGO_PKG_VERSION")},
                    "authMethods": [],
                }))
            }
            "session/list" => {
                let listed = self.script["lists"].as_array().into_iter().flatten();
                let listed = listed.map(|id| json!({"sessionId": id, "cwd": params["cwd"]}));
                Ok(json!({"sessions": listed.collect::<Vec<_>>()}))
            }
            "session/new" => {
                let id = format!("fake-{}-{}", std::process::id(), self.next_request);
                self.next_request += 1;
                std::fs::create_dir_all(&self.sessions).unwrap();
                std::fs::write(self.history_file(&id), "").unwrap();
                self.keep_session(&id, params);
                Ok(json!({"sessionId": id, "configOptions": self.config_options(&id)}))
            }
            "session/load" => {
                let history = std::fs::read_to_string(self.history_file(&session))
                    .map_err(|_| format!("no session {session}"))?;
                self.keep_session(&session, params);
                for line in history.lines() {
                    let entry: Value = serde_json::from_str(line).unwrap();
                    let kind = if entry["user"].is_string() {
                        "user_message_chunk"
                    } else {
                        "agent_message_chunk"
                    };
                    let text = entry["user"].as_str().or(entry["agent"].as_str());
                    self.notify(
                        &session,
                        json!({"sessionUpdate": kind, "content": {"type": "text", "text": text}}),
                    );
                }
                Ok(json!({"configOptions": self.config_options(&session)}))
            }
            "session/delete" if self.script["delete"] == true => {
                let _ = std::fs::remove_file(self.history_file(&session));
                Ok(json!({}))
            }
            "session/resume" => {
                if !self.history_file(&session).exists() {
                    return Err(format!("no session {session}"));
                }
                self.keep_session(&session, params);
                Ok(json!({"configOptions": self.config_options(&session)}))
            }
            "session/set_config_option" => {
                let option = params["configId"].as_str().unwrap_or_default();
                let value = params["value"].as_str().unwrap_or_default();
                if let Some(ms) = self.script["set_wait"].as_u64() {
                    std::thread::sleep(Duration::from_millis(ms));
                }
                let offered = match option {
                    "model" => self.values(&self.script["models"], option),
                    "effort" => self.efforts(&session),
                    _ => return Err(format!("no option {option}")),
                };
                if !offered.iter().any(|v| v == value)
                    || self.script["refuse"]
                        .as_array()
                        .is_some_and(|refused| refused.iter().any(|v| v == value))
                {
                    return Err(format!("{value} is not a value of {option}"));
                }
                let value = self.script["takes"][value].as_str().unwrap_or(value);
                self.options
                    .entry(session.clone())
                    .or_default()
                    .insert(option.to_owned(), value.into());
                // An effort the new model does not have goes back to its first.
                let efforts = self.efforts(&session);
                let options = self.options.entry(session.clone()).or_default();
                if option == "model"
                    && let Some(first) = efforts.first()
                    && !options
                        .get("effort")
                        .and_then(Value::as_str)
                        .is_some_and(|effort| efforts.iter().any(|e| e == effort))
                {
                    options.insert("effort".into(), first.as_str().into());
                }
                Ok(json!({"configOptions": self.config_options(&session)}))
            }
            "session/prompt" => {
                *cancelled.lock().unwrap() = false;
                let text: String = params["prompt"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|block| block["text"].as_str())
                    .collect();
                self.remember(&session, json!({"user": text}));
                let matched = without_digest(&text);
                let turn = self.script["turns"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                    .find(|(index, turn)| {
                        turn["when"]
                            .as_str()
                            .is_some_and(|when| matched.contains(when))
                            && self.may_play(*index, turn)
                    })
                    .map(|(_, turn)| turn.clone())
                    .unwrap_or_else(|| json!({"do": [{"say": "ok"}]}));
                let stop = self.play(&session, &text, &turn, answered, cancelled);
                if let Some(message) = turn["error"].as_str() {
                    self.error_data = turn["error_data"].clone();
                    return Err(message.to_owned());
                }
                let mut answer = json!({"stopReason": stop});
                if let Some(usage) = turn.get("answer_usage") {
                    answer["usage"] = usage.clone();
                }
                if let Some(minimum) = self.script["prompt_cache"].as_u64() {
                    let cached = self.cached(&session, minimum as usize);
                    let usage = &mut answer["usage"];
                    if !usage.is_object() {
                        let input = text.len() + cached.0 + cached.1;
                        *usage = json!({"inputTokens": text.len(), "outputTokens": 1,
                            "totalTokens": input + 1});
                    }
                    for (key, count) in [
                        ("cachedWriteTokens", cached.0),
                        ("cachedReadTokens", cached.1),
                    ] {
                        usage[key] = count.into();
                    }
                }
                Ok(answer)
            }
            method => Err(format!("the fake agent does not know {method}")),
        }
    }

    /// What the session's system prompt costs in the prompt cache `prompt_cache` keeps, across
    /// processes, as a model's API does: `(written, read)`, its length each, a prompt shorter
    /// than `minimum` characters neither.
    fn cached(&self, session: &str, minimum: usize) -> (usize, usize) {
        let prompt = self.system_prompt(session);
        if prompt.len() < minimum {
            return (0, 0);
        }
        let file = self.sessions.with_file_name("cache.json");
        let mut kept: Vec<String> = std::fs::read_to_string(&file)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        if kept.contains(&prompt) {
            return (0, prompt.len());
        }
        kept.push(prompt.clone());
        std::fs::write(&file, json!(kept).to_string()).unwrap();
        (prompt.len(), 0)
    }

    /// The session's system prompt: Claude's `_meta` of `session/new`, else the file OpenCode's
    /// configuration names as its agent's prompt.
    fn system_prompt(&self, session: &str) -> String {
        let given = self
            .options
            .get(session)
            .and_then(|options| options.get("systemPrompt"))
            .unwrap_or(&Value::Null);
        if let Some(text) = given.as_str() {
            return text.to_owned();
        }
        if let Some(parts) = given.as_array() {
            return parts.iter().filter_map(Value::as_str).collect();
        }
        let config: Value = std::env::var("OPENCODE_CONFIG_CONTENT")
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        config["agent"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(_, agent)| {
                agent["prompt"]
                    .as_str()?
                    .strip_prefix("{file:")?
                    .strip_suffix('}')
            })
            .find_map(|path| std::fs::read_to_string(path).ok())
            .unwrap_or_default()
    }

    /// Whether the turn may be played once more, counting this time when it may.
    fn may_play(&self, index: usize, turn: &Value) -> bool {
        let Some(times) = turn["times"].as_u64() else {
            return true;
        };
        let file = self.sessions.with_file_name("played.json");
        let mut played: Map<String, Value> = std::fs::read_to_string(&file)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let count = played
            .get(&index.to_string())
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if count >= times {
            return false;
        }
        played.insert(index.to_string(), (count + 1).into());
        std::fs::write(&file, Value::Object(played).to_string()).unwrap();
        true
    }

    fn kept(&self) -> Map<String, Value> {
        std::fs::read_to_string(self.sessions.with_file_name("kept.json"))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn keep(&self, name: &str, value: &str) {
        let mut kept = self.kept();
        kept.insert(name.to_owned(), value.into());
        std::fs::write(
            self.sessions.with_file_name("kept.json"),
            Value::Object(kept).to_string(),
        )
        .unwrap();
    }

    /// The value with its placeholders filled: kept values, and what the prompt names.
    fn filled(&self, value: &Value, prompt: &str) -> Value {
        match value {
            // A number where a number is meant.
            Value::String(text) if text == "{prompt:request}" => request_number(prompt)
                .and_then(|n| n.parse::<u64>().ok())
                .map_or_else(|| value.clone(), Value::from),
            Value::String(text) => {
                let mut text = text.clone();
                for (name, kept) in self.kept() {
                    text = text.replace(&format!("{{kept:{name}}}"), kept.as_str().unwrap_or(""));
                }
                if let Some(number) = request_number(prompt) {
                    text = text.replace("{prompt:request}", &number);
                }
                if let Some(id) = agent_id(prompt) {
                    text = text.replace("{prompt:agent}", &id);
                }
                if let Some(path) = marked_path(prompt, "[Pasted text ") {
                    text = text.replace("{prompt:pasted}", path);
                }
                if let Some(path) = marked_path(prompt, "[File ") {
                    text = text.replace("{prompt:file}", path);
                }
                Value::String(text)
            }
            Value::Array(items) => {
                Value::Array(items.iter().map(|v| self.filled(v, prompt)).collect())
            }
            Value::Object(map) => Value::Object(
                map.iter()
                    .map(|(k, v)| (k.clone(), self.filled(v, prompt)))
                    .collect(),
            ),
            other => other.clone(),
        }
    }

    /// Plays a turn's steps; the stop reason.
    fn play(
        &mut self,
        session: &str,
        prompt: &str,
        turn: &Value,
        answered: &Receiver<Value>,
        cancelled: &Mutex<bool>,
    ) -> String {
        let is_cancelled = || *cancelled.lock().unwrap();
        for step in turn["do"].as_array().into_iter().flatten() {
            if is_cancelled() {
                return "cancelled".into();
            }
            if let Some(text) = step["say"].as_str() {
                self.say(session, text, step["message"].as_str());
            } else if step["say_clock"] == true {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_millis();
                self.say(session, &format!("{now} "), None);
            } else if let Some(name) = step["say_variable"].as_str() {
                let value: Vec<char> = std::env::var(name).unwrap_or_default().chars().collect();
                let third = value.len().div_ceil(3).max(1);
                for piece in value.chunks(third) {
                    self.say(session, &piece.iter().collect::<String>(), None);
                }
            } else if let Some(update) = step.get("update") {
                self.notify(session, update.clone());
            } else if let Some(event) = step.get("server_event") {
                self.say_on_its_server(session, event.clone());
            } else if step["recall"] == true {
                let said = self.said_by_the_user(session);
                self.say(
                    session,
                    &format!("earlier you said: {}", said.join(" | ")),
                    None,
                );
            } else if let Some(text) = step["think"].as_str() {
                self.notify(
                    session,
                    json!({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": text}}),
                );
            } else if let Some(usage) = step.get("usage") {
                self.notify(
                    session,
                    json!({"sessionUpdate": "usage_update", "used": usage["used"], "size": usage["size"]}),
                );
            } else if step.get("compaction").is_some() {
                self.notify(
                    session,
                    json!({"sessionUpdate": "tool_call", "toolCallId": "compaction-1",
                        "title": "Compacting the conversation", "kind": "other", "status": "completed",
                        "_meta": {"jetbrains": {"air": {"contextCompaction": {"version": 1}}}}}),
                );
            } else if let Some(asked) = step.get("permission") {
                let answer = self.ask_permission(session, asked, answered);
                self.record.write(json!({"permission": answer}));
            } else if let Some(call) = step.get("mcp") {
                let call = self.filled(call, prompt);
                if !self.call_mcp(session, &call, cancelled) {
                    return "cancelled".into();
                }
            } else if let Some(ms) = step["wait"].as_u64() {
                let deadline = Instant::now() + Duration::from_millis(ms);
                while Instant::now() < deadline {
                    if is_cancelled() {
                        return "cancelled".into();
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            } else if let Some(name) = step["hold"].as_str() {
                let released = self.dir.join(name);
                while !released.exists() {
                    if is_cancelled() {
                        return "cancelled".into();
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            } else if step["hang"] == true {
                while !is_cancelled() {
                    std::thread::sleep(Duration::from_millis(10));
                }
                return "cancelled".into();
            } else if step["child"] == true {
                self.start_child();
            } else if let Some(code) = step["die"].as_i64() {
                std::process::exit(code as i32);
            }
        }
        if is_cancelled() {
            return "cancelled".into();
        }
        turn["stop"].as_str().unwrap_or("end_turn").to_owned()
    }

    /// Sends `event`, of `session`, to who listens to its server.
    fn say_on_its_server(&self, session: &str, mut event: Value) {
        event["properties"]["sessionID"] = session.into();
        let status = &mut event["properties"]["status"];
        if let Some(wait) = status["next_in"].as_u64() {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis() as u64;
            status["next"] = (now + wait).into();
        }
        let said = json!({"directory": "/", "payload": event});
        for listener in self.listeners.lock().unwrap().iter_mut() {
            let _ = write!(listener, "event: message\ndata: {said}\n\n");
        }
    }

    /// A `sleep` in this process's group, never waited for: it is meant to outlive this process.
    #[expect(
        clippy::zombie_processes,
        reason = "the child is meant to outlive its parent"
    )]
    fn start_child(&self) {
        let child = std::process::Command::new("sleep")
            .arg("600")
            .spawn()
            .expect("sleep starts");
        self.record.write(json!({"child": child.id()}));
    }

    /// A `sleep` in a session of its own, never waited for.
    #[expect(
        clippy::zombie_processes,
        reason = "the helper is meant to outlive its parent"
    )]
    fn start_detached(&self) {
        use std::os::unix::process::CommandExt;
        let mut command = std::process::Command::new("sleep");
        command.arg("600");
        // SAFETY: setsid is async-signal-safe, which is all a pre_exec closure may call.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let helper = command.spawn().expect("sleep starts");
        self.record.write(json!({"detached": helper.id()}));
    }

    /// A `sleep` whose parent, a fork of this process, exits as soon as it started it: the
    /// `sleep` is orphaned, and handed to the nearest subreaper.
    fn start_daemonized(&self) {
        let sleep = std::ffi::CString::new("sleep").unwrap();
        let seconds = std::ffi::CString::new("600").unwrap();
        let argv = [sleep.as_ptr(), seconds.as_ptr(), std::ptr::null()];
        let mut pipe = [0; 2];
        // SAFETY: fork, setsid, execvp, write and _exit are async-signal-safe, which is all a
        // fork of a process with threads may call; the buffers outlive the calls.
        let helper = unsafe {
            assert_eq!(libc::pipe(pipe.as_mut_ptr()), 0);
            let parent = libc::fork();
            if parent == 0 {
                let first = libc::getpid();
                let helper = libc::fork();
                if helper == 0 {
                    // After its parent exited, as git's `daemonize()` does.
                    while libc::getppid() == first {
                        libc::sched_yield();
                    }
                    libc::setsid();
                    libc::close(pipe[0]);
                    libc::close(pipe[1]);
                    libc::execvp(sleep.as_ptr(), argv.as_ptr());
                    libc::_exit(127);
                }
                libc::write(
                    pipe[1],
                    std::ptr::from_ref(&helper).cast(),
                    size_of::<libc::pid_t>(),
                );
                libc::_exit(0);
            }
            libc::close(pipe[1]);
            libc::waitpid(parent, std::ptr::null_mut(), 0);
            let mut helper: libc::pid_t = 0;
            libc::read(
                pipe[0],
                std::ptr::from_mut(&mut helper).cast(),
                size_of::<libc::pid_t>(),
            );
            libc::close(pipe[0]);
            helper
        };
        self.record.write(json!({"daemonized": helper}));
    }

    fn ask_permission(
        &mut self,
        session: &str,
        asked: &Value,
        answered: &Receiver<Value>,
    ) -> Value {
        let id = format!("permission-{}", self.next_request);
        self.next_request += 1;
        let tool = asked["tool"].as_str().unwrap_or("Bash");
        let mut call = json!({"toolCallId": format!("call-{id}"),
            "title": asked["title"].as_str().unwrap_or(tool)});
        if asked["untyped"] != true {
            call["_meta"] = json!({"claudeCode": {"toolName": tool}});
        }
        self.send(
            json!({"jsonrpc": "2.0", "id": id, "method": "session/request_permission",
            "params": {
                "sessionId": session,
                "toolCall": call,
                "options": [
                    {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
                    {"optionId": "allow-always", "name": "Always allow", "kind": "allow_always"},
                    {"optionId": "reject", "name": "Reject", "kind": "reject_once"},
                ],
            }}),
        );
        loop {
            match answered.recv_timeout(Duration::from_secs(30)) {
                Ok(answer) if answer["id"] == id.as_str() => {
                    return answer.get("result").cloned().unwrap_or(answer);
                }
                Ok(_) => continue,
                Err(RecvTimeoutError::Timeout) => return json!({"timeout": true}),
                Err(RecvTimeoutError::Disconnected) => return json!({"closed": true}),
            }
        }
    }

    /// Calls the tool; `false` when the turn was cancelled meanwhile and the call given up.
    fn call_mcp(&mut self, session: &str, call: &Value, cancelled: &Mutex<bool>) -> bool {
        let tool = call["tool"].as_str().unwrap_or_default();
        let call_id = format!("mcp-{}", self.next_request);
        self.next_request += 1;
        let quiet = call["quiet"] == true;
        // OpenCode names an MCP tool after its server.
        let title = match std::env::var_os("OPENCODE_CONFIG_CONTENT") {
            Some(_) => format!("flottille_{tool}"),
            None => tool.to_owned(),
        };
        if !quiet {
            self.notify(
                session,
                json!({"sessionUpdate": "tool_call", "toolCallId": call_id, "title": title,
                    "kind": "other", "status": "in_progress", "rawInput": call["arguments"]}),
            );
        }
        let servers = self.options[session]["mcpServers"].clone();
        let server = servers
            .as_array()
            .into_iter()
            .flatten()
            .find(|s| s["type"] == "http");
        let outcome = match server {
            None => Err("the session has no HTTP MCP server".to_owned()),
            Some(server) => {
                let key = (call["keyed"] == true).then_some(call_id.as_str());
                let cancellable = (call["cancellable"] == true).then_some(cancelled);
                mcp_call(server, tool, &call["arguments"], key, cancellable)
            }
        };
        if matches!(outcome, Ok(None)) {
            self.record
                .write(json!({"mcp": {"cancelled": true}, "session": session}));
            if !quiet {
                self.notify(
                    session,
                    json!({"sessionUpdate": "tool_call_update", "toolCallId": call_id,
                        "status": "failed"}),
                );
            }
            return false;
        }
        let outcome = outcome.map(|answered| answered.expect("not given up"));
        let (status, body) = match &outcome {
            Ok((status, body)) => (*status, body.clone()),
            Err(error) => (0, json!({"error": error})),
        };
        self.record
            .write(json!({"mcp": {"status": status, "body": body}, "session": session}));
        if let Some(name) = call["keep"].as_str() {
            let text = body["result"]["content"][0]["text"].as_str().unwrap_or("");
            if let Some(id) = agent_id(text) {
                self.keep(name, &id);
            }
        }
        if !quiet {
            // A tool's refusal is an error result: the call is failed, with its text as content.
            let refused = body["result"]["isError"] == true;
            let mut update = json!({"sessionUpdate": "tool_call_update", "toolCallId": call_id,
                "status": if status == 200 && !refused { "completed" } else { "failed" },
                "rawOutput": body});
            if refused {
                update["content"] = json!([{"type": "content", "content": {"type": "text",
                    "text": body["result"]["content"][0]["text"]}}]);
            }
            self.notify(session, update);
        }
        true
    }

    fn say(&self, session: &str, text: &str, message: Option<&str>) {
        self.remember(session, json!({"agent": text}));
        let mut update = json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}});
        if let Some(message) = message {
            update["messageId"] = message.into();
        }
        self.notify(session, update);
    }

    /// What the user said in the session before the prompt that runs, the oldest first.
    fn said_by_the_user(&self, session: &str) -> Vec<String> {
        let history = std::fs::read_to_string(self.history_file(session)).unwrap_or_default();
        let mut said: Vec<String> = history
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter_map(|entry| entry["user"].as_str().map(str::to_owned))
            .collect();
        said.pop();
        said
    }

    fn history_file(&self, session: &str) -> PathBuf {
        self.sessions.join(format!("{session}.jsonl"))
    }

    fn remember(&self, session: &str, entry: Value) {
        if let Ok(mut file) = OpenOptions::new()
            .append(true)
            .open(self.history_file(session))
        {
            writeln!(file, "{entry}").unwrap();
        }
    }

    /// Keeps what the session was opened with: its MCP servers, and the first value of each
    /// option.
    fn keep_session(&mut self, session: &str, params: &Value) {
        let options = self.options.entry(session.to_owned()).or_default();
        options.insert("mcpServers".into(), params["mcpServers"].clone());
        options.insert(
            "systemPrompt".into(),
            params["_meta"]["claudeCode"]["options"]["systemPrompt"]["prompt"].clone(),
        );
        for (option, values) in [("model", "models"), ("effort", "efforts")] {
            if !options.contains_key(option)
                && let Some(first) = self.script[values].get(0)
            {
                options.insert(option.into(), first.clone());
            }
        }
    }

    fn values(&self, offered: &Value, option: &str) -> Vec<String> {
        let defaults = if option == "model" {
            vec!["fake-default".to_owned()]
        } else {
            vec![]
        };
        match offered.as_array() {
            Some(values) => values
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect(),
            None => defaults,
        }
    }

    fn config_options(&self, session: &str) -> Value {
        let current = self.options.get(session);
        let select = |id: &str, name: &str, category: &str, values: Vec<String>| {
            let value = current
                .and_then(|c| c.get(id))
                .and_then(Value::as_str)
                .map(str::to_owned)
                .or_else(|| values.first().cloned())
                .unwrap_or_default();
            let rows = &self.script["model_rows"];
            let row = |v: &String| {
                let mut row = json!({"value": v, "name": v});
                if id == "model" {
                    for key in ["name", "description"] {
                        if let Some(said) = rows[v.as_str()].get(key) {
                            row[key] = said.clone();
                        }
                    }
                    if self.script["said_efforts"] == true {
                        row["_meta"] = json!({"flottille": {"efforts": self.efforts_of(v)}});
                    }
                }
                row
            };
            json!({"id": id, "name": name, "category": category, "type": "select",
                "currentValue": value,
                "options": values.iter().map(row).collect::<Vec<_>>()})
        };
        let mut options = vec![select(
            "model",
            "Model",
            "model",
            self.values(&self.script["models"], "model"),
        )];
        if self.script["efforts"].is_array() {
            options.push(select(
                "effort",
                "Effort",
                "thought_level",
                self.efforts(session),
            ));
        }
        Value::Array(options)
    }

    /// The efforts of the model the session has.
    fn efforts(&self, session: &str) -> Vec<String> {
        let model = self
            .options
            .get(session)
            .and_then(|options| options.get("model"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| {
                self.values(&self.script["models"], "model")
                    .first()
                    .cloned()
            })
            .unwrap_or_default();
        self.efforts_of(&model)
    }

    /// The efforts of a model: its own, else `efforts`.
    fn efforts_of(&self, model: &str) -> Vec<String> {
        match &self.script["model_efforts"][model] {
            Value::Array(_) => self.values(&self.script["model_efforts"][model], "effort"),
            _ => self.values(&self.script["efforts"], "effort"),
        }
    }
}

/// The first request number of the text: the digits after its first `#`.
fn request_number(text: &str) -> Option<String> {
    text.split('#').skip(1).find_map(|rest| {
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        (!digits.is_empty()).then_some(digits)
    })
}

/// The path the first `[Pasted text n: … · read it at PATH]` of the text names, or the marker
/// that begins as `open` does.
fn marked_path<'a>(text: &'a str, open: &str) -> Option<&'a str> {
    let marker = &text[text.find(open)?..];
    let path = &marker[marker.find("read it at ")? + "read it at ".len()..];
    path.find(']').map(|end| &path[..end])
}

/// The first agent id of the text: a word of 12 lowercase hexadecimal digits.
fn agent_id(text: &str) -> Option<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .find(|word| {
            word.len() == 12
                && word
                    .chars()
                    .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
        })
        .map(str::to_owned)
}

/// An MCP tool call over streamable HTTP: `initialize`, `notifications/initialized`, then
/// `tools/call`; the status and the JSON answer of the last one. With `cancellable`, a cancel of
/// the turn while it waits gives the call up, as Claude Code does: its request is closed (the
/// server keeps no protocol session, so the request is the call), and `None`.
fn mcp_call(
    server: &Value,
    tool: &str,
    arguments: &Value,
    key: Option<&str>,
    cancellable: Option<&Mutex<bool>>,
) -> Result<Option<(u16, Value)>, String> {
    let url = server["url"].as_str().ok_or("the MCP server has no url")?;
    let mut headers: Vec<(String, String)> = server["headers"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|h| {
            (
                h["name"].as_str().unwrap_or_default().to_owned(),
                h["value"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    let (_, _, response_headers) = post(
        url,
        &headers,
        &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "flottille-fake-agent", "version": env!("CARGO_PKG_VERSION")}}}),
    )?;
    if let Some(session) = response_headers.get("mcp-session-id") {
        headers.push(("Mcp-Session-Id".into(), session.clone()));
    }
    post(
        url,
        &headers,
        &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
    )?;
    let mut params = json!({"name": tool, "arguments": arguments});
    if let Some(key) = key {
        params["_meta"] = json!({"claudecode/toolUseId": key});
    }
    let request = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": params});
    let Some(cancelled) = cancellable else {
        let (status, body, _) = post(url, &headers, &request)?;
        return Ok(Some((status, body)));
    };
    let (host, path) = host_and_path(url)?;
    let stream = TcpStream::connect(host).map_err(|e| format!("connect {host}: {e}"))?;
    let closing = stream.try_clone().map_err(|e| e.to_string())?;
    let (sender, answer) = mpsc::channel();
    let (host, path) = (host.to_owned(), path.to_owned());
    std::thread::spawn(move || {
        let _ = sender.send(post_on(stream, &host, &path, &headers, &request));
    });
    loop {
        match answer.recv_timeout(Duration::from_millis(10)) {
            Ok(posted) => return posted.map(|(status, body, _)| Some((status, body))),
            Err(RecvTimeoutError::Disconnected) => return Err("the call was lost".into()),
            Err(RecvTimeoutError::Timeout) if *cancelled.lock().unwrap() => {
                let _ = closing.shutdown(std::net::Shutdown::Both);
                return Ok(None);
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// The host and the path of an `http://` URL.
fn host_and_path(url: &str) -> Result<(&str, &str), String> {
    let rest = url
        .strip_prefix("http://")
        .ok_or("only http:// MCP servers are supported")?;
    Ok(match rest.find('/') {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, "/"),
    })
}

/// One HTTP/1.1 POST of a JSON body: the status, the JSON answer (from a JSON body or the last
/// `data:` line of an event stream) and the headers, by lowercase name.
fn post(
    url: &str,
    headers: &[(String, String)],
    body: &Value,
) -> Result<(u16, Value, HashMap<String, String>), String> {
    let (host, path) = host_and_path(url)?;
    let stream = TcpStream::connect(host).map_err(|e| format!("connect {host}: {e}"))?;
    post_on(stream, host, path, headers, body)
}

/// [`post`] on a connection already open to `host`.
fn post_on(
    mut stream: TcpStream,
    host: &str,
    path: &str,
    headers: &[(String, String)],
    body: &Value,
) -> Result<(u16, Value, HashMap<String, String>), String> {
    stream
        .set_read_timeout(Some(Duration::from_secs(600)))
        .map_err(|e| e.to_string())?;
    let body = body.to_string();
    let mut request = format!(
        "POST {path} HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\n\
         Accept: application/json, text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str("\r\n");
    request.push_str(&body);
    stream
        .write_all(request.as_bytes())
        .map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    reader
        .read_line(&mut status_line)
        .map_err(|e| e.to_string())?;
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| format!("not an HTTP answer: {status_line}"))?;
    let mut response_headers = HashMap::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).map_err(|e| e.to_string())?;
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            response_headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    let mut raw = Vec::new();
    reader.read_to_end(&mut raw).map_err(|e| e.to_string())?;
    if response_headers
        .get("transfer-encoding")
        .is_some_and(|v| v.eq_ignore_ascii_case("chunked"))
    {
        raw = dechunk(&raw);
    }
    let text = String::from_utf8_lossy(&raw);
    let json_text = if response_headers
        .get("content-type")
        .is_some_and(|v| v.starts_with("text/event-stream"))
    {
        text.lines()
            .filter_map(|line| line.strip_prefix("data:"))
            .next_back()
            .unwrap_or_default()
            .trim()
            .to_owned()
    } else {
        text.trim().to_owned()
    };
    let answer = if json_text.is_empty() {
        Value::Null
    } else {
        serde_json::from_str(&json_text).unwrap_or(Value::String(json_text))
    };
    Ok((status, answer, response_headers))
}

fn dechunk(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut rest = raw;
    while let Some(end) = rest.windows(2).position(|w| w == b"\r\n") {
        let size =
            usize::from_str_radix(String::from_utf8_lossy(&rest[..end]).trim(), 16).unwrap_or(0);
        rest = &rest[end + 2..];
        if size == 0 || rest.len() < size {
            break;
        }
        out.extend_from_slice(&rest[..size]);
        rest = rest.get(size + 2..).unwrap_or_default();
    }
    out
}

/// The prompt as a script's `when` matches it: without the digest of Flottille's memory, data that
/// repeats the words of earlier sessions, never the message a turn answers. One a cut turn held is
/// given again escaped.
fn without_digest(text: &str) -> String {
    let mut text = text.to_owned();
    for open in ["<", "&lt;"] {
        let closing = format!("{open}/flottille_memory>");
        if let (Some(start), Some(end)) = (
            text.find(&format!("{open}flottille_memory")),
            text.find(&closing),
        ) && start < end
        {
            text.replace_range(start..end + closing.len(), "");
        }
    }
    text
}
