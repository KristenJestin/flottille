//! A scripted `claude` for the tests of Flottille's Claude bridge: it speaks the stream-json mode
//! of Claude Code on stdio, as the version the bridge is pinned to does, and does what a script
//! says, so that no test ever runs the real one.
//!
//! # Its folder
//!
//! Everything goes through one folder, named by `FLOTTILLE_FAKE_CLAUDE_DIR`:
//!
//! - `script.json`, written by the test (optional: without it, every prompt is answered `ok`);
//! - `received.jsonl`, written by the fake: one JSON object per line, appended. When it starts:
//!   `{"pid", "started": {"argv", "env", "cwd", "mcp_config"}}`, its arguments, its whole
//!   environment, its folder and the content of the file `--mcp-config` named. Then every line it read on its standard input
//!   (`{"pid", "received": <the message>}`), and what it did that a test checks (`{"pid",
//!   "permission": <the answer>}`);
//! - `sessions/<id>`, one file per session `--session-id` made: `--resume` of a session that has
//!   none fails, as the real one does. It holds the session's running totals of `modelUsage`,
//!   which a resumed session continues from, as the real one does from its transcript.
//!
//! # The script
//!
//! ```json
//! {"turns": [{"when": "hello", "do": [{"think": "a greeting"}, {"say": "Hello!"}]}]}
//! ```
//!
//! `models`, when given, replaces the models the answer to `initialize` lists (`MODELS`).
//! `resume_error: true` makes every `--resume` fail as one of a session that has none does: a
//! session lost or corrupt. `resume_crash: true` makes it end on `--resume` with another error,
//! as a broken installation does.
//! `slow_controls`, when given, is how many milliseconds the fake waits before it reads each
//! control request but `initialize`, as a busy Claude Code does.
//!
//! A prompt plays the first turn whose `when` is in its text; a prompt matching none is answered
//! `ok`. A turn ends with a `result` message: `"stop_reason"` (`end_turn` by default), `"subtype"`
//! (`success` by default) and `"error"` (a text: the result is an error) shape it; with
//! `"error_kind"` (`authentication_failed`…), Claude Code's last message carries that kind of
//! error before the result, as when its sign-in is refused. `"no_window":
//! true` leaves the model's context window out of the result, as a result that does not say it.
//! `"used"` is what each model used in the turn (`{"claude-fake-1": {"inputTokens": 100,
//! "outputTokens": 20, "cacheReadInputTokens": 1000, "cacheCreationInputTokens": 50, "costUSD":
//! 0.0125}}` by default), `claude-fake-1` the main loop's when it is there, else the first by
//! name: as the real one, the result's
//! `modelUsage` and `total_cost_usd` are the session's running totals, its `usage` the turn's main
//! loop alone.
//!
//! | Step | What the fake does |
//! |---|---|
//! | `{"own": "text"}` | an `assistant` message `claude` writes itself: `<synthetic>`, with no API message's id |
//! | `{"say": "text"}` | a `message_start` stream event, a `text_delta` stream event, then an `assistant` message with the text |
//! | `{"stream": ["a", "b"]}` | a `text_delta` stream event for each part, then one `assistant` message with them all |
//! | `{"think": "text"}` | the same with a `thinking_delta` and a thinking block |
//! | `{"think_hidden": true}` | a `signature_delta`, then a thinking block with no text and its signature, as Claude sends a thought whose display is omitted |
//! | `{"tool": {"id", "name", "input", "result"}}` | an `assistant` message with the `tool_use`, then a `user` message with its `tool_result` |
//! | `{"mcp": {"tool": "fs_list", "arguments": {}}}` | calls the tool on the HTTP MCP server `--mcp-config` named (initialize, then `tools/call`), as `claude` does; the answer recorded |
//! | `{"mcp": {"tool": "fs_list", "arguments": {}, "id": "a"}}` | the same, announced first by an `assistant` message with the `tool_use` and handed to the server as `claudecode/toolUseId` (the id made of the process number and `a`); `"unseen": true` leaves the announcement out |
//! | `{"permission": {"tool": "Bash", "input": {}}}` | a `can_use_tool` control request, the answer recorded |
//! | `{"compaction": true}` | a `compacting` status, then a `compact_boundary` |
//! | `{"retry": true}` | an `api_retry` message: the provider is overloaded (`{"retry": "rate_limit"}`: that error instead) |
//! | `{"rate_limit": {"status": "allowed", "unifiedWindows": {…}}}` | a `rate_limit_event` with that `rate_limit_info`, as it is |
//! | `{"limit": "five_hour"}` | a `rate_limit_event` rejected for that limit, then the synthetic message Claude Code writes, with its `error`; the result is an error with its text; `"windows"` beside it is its `unifiedWindows` |
//! | `{"garbage": true}` | a line on its output that is not UTF-8 |
//! | `{"context": 45000}` | the input tokens the following messages count, so the context in use: 100 by default |
//! | `{"wait": 500}` | waits that many milliseconds; an interrupt ends the turn |
//! | `{"hang": true}` | goes silent until an interrupt |
//! | `{"die": 3}` | exits at once with that code |
//!
//! `claude auth status`, `claude auth login` and `claude auth logout` play the scripted sign-in
//! every fake shares (`crates/flottille-fake-gh/src/sign_in.rs`, #1185); `account` is the email
//! the status says.
//!
//! Each of the steps that say something is a message of the API, with an id of its own
//! (`msg_fake_1`, `msg_fake_2`…) that its `message_start` stream event and its `assistant`
//! message carry; `"message": "m1"` on a step gives it that id instead, so that steps with the
//! same id are the blocks of one message (its `message_start` comes once, as the API's does).

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

#[path = "../../flottille-fake-gh/src/sign_in.rs"]
mod sign_in;

/// The version the bridge was checked against: `claude --version` prints it.
const VERSION: &str = "2.1.295";
const MODEL: &str = "claude-fake-1";

/// The models the answer to `initialize` lists, as Claude Code describes them.
fn models() -> Value {
    json!([
        {"value": "default", "resolvedModel": "claude-fable-5",
            "displayName": "Default (recommended)",
            "description": "The model Claude Code picks", "supportsEffort": true,
            "supportedEffortLevels": ["low", "medium", "high", "xhigh"]},
        {"value": "fable", "resolvedModel": "claude-fable-5", "displayName": "Fable",
            "description": "The largest",
            "supportsEffort": true,
            "supportedEffortLevels": ["low", "medium", "high", "xhigh", "max"]},
        {"value": "haiku", "resolvedModel": "claude-haiku-5", "displayName": "Haiku",
            "description": "The fastest"}
    ])
}

/// The sign-in file of the account it runs for, when `CLAUDE_CONFIG_DIR` names its folder.
fn account_sign_in() -> Option<std::path::PathBuf> {
    let folder = std::env::var_os("CLAUDE_CONFIG_DIR")?;
    Some(std::path::Path::new(&folder).join(".credentials.json"))
}

/// `claude auth status`, `login` and `logout` (Claude Code's CLI reference: the status a JSON
/// object, its exit 0 when logged in, 1 when not), as the sign-in every fake shares
/// (`crates/flottille-fake-gh/src/sign_in.rs`) plays them. Its sign-in says the address, then
/// asks for the code the browser shows ("Paste code here if prompted"), without a line's end;
/// none for a session.
fn auth(dir: &std::path::Path, args: &[String]) -> Option<i32> {
    let script = std::fs::read_to_string(dir.join("script.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or_else(|| json!({}));
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    Some(match words.as_slice() {
        ["auth", "status", ..] => {
            let signed = sign_in::signed_in(dir, &script);
            let email = script["account"].as_str().unwrap_or("someone@example.com");
            let said = match signed {
                true => json!({"loggedIn": true, "authMethod": "claude.ai", "email": email}),
                false => json!({"loggedIn": false, "authMethod": "none"}),
            };
            println!("{said}");
            if signed { 0 } else { 1 }
        }
        ["auth", "login", ..] => {
            let mut script = script;
            if script["sign_in"]["asks_code"].is_null() {
                script["sign_in"]["asks_code"] = json!(true);
            }
            if let Some(file) = account_sign_in() {
                script["sign_in"]["keeps"] = json!(file);
            }
            sign_in::login(dir, &script, args, |address, _| {
                println!("Opening browser to sign in…");
                // As Claude Code 2.1.330 prints it: the address on the line under.
                println!("If the browser didn't open, visit:\n{address}");
                print!("Paste code here if prompted > ");
            })
        }
        ["auth", "logout", ..] => match account_sign_in() {
            Some(file) => i32::from(std::fs::remove_file(file).is_err()),
            None => sign_in::logout(dir, args),
        },
        _ => return None,
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--version") {
        println!("{VERSION} (Claude Code)");
        return;
    }
    let dir = PathBuf::from(
        std::env::var_os("FLOTTILLE_FAKE_CLAUDE_DIR")
            .expect("FLOTTILLE_FAKE_CLAUDE_DIR is not set"),
    );
    if let Some(code) = auth(&dir, &args) {
        std::process::exit(code);
    }
    let record = Record(dir.join("received.jsonl"));
    let mcp_config = flag(&args, "--mcp-config")
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str::<Value>(&text).ok());
    let env: Map<String, Value> = std::env::vars().map(|(k, v)| (k, v.into())).collect();
    let cwd = std::env::current_dir().unwrap();
    record.write(
        json!({"started": {"argv": args, "env": env, "cwd": cwd, "mcp_config": mcp_config}}),
    );

    let sessions = dir.join("sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    let script: Value = match std::fs::read_to_string(dir.join("script.json")) {
        Ok(text) => serde_json::from_str(&text).expect("script.json is not JSON"),
        Err(_) => json!({}),
    };
    let session = if let Some(id) = flag(&args, "--resume") {
        if !sessions.join(&id).exists() || script["resume_error"] == true {
            eprintln!("No conversation found with session ID: {id}");
            std::process::exit(1);
        }
        if script["resume_crash"] == true {
            eprintln!("Error: an update left this installation broken");
            std::process::exit(1);
        }
        id
    } else {
        let id = flag(&args, "--session-id").unwrap_or_else(|| "fake-session".into());
        std::fs::write(sessions.join(&id), "").unwrap();
        id
    };

    // A reader thread, so that an interrupt or an answer arrives while a turn plays.
    let (prompts, incoming) = mpsc::channel::<Value>();
    let (answers, answered) = mpsc::channel::<Value>();
    let interrupted = Arc::new(Mutex::new(false));
    let out = Arc::new(Mutex::new(std::io::stdout()));
    let reader = Reader {
        models: script.get("models").cloned().unwrap_or_else(models),
        slow_controls: Duration::from_millis(script["slow_controls"].as_u64().unwrap_or(0)),
        record: record.clone(),
        out: out.clone(),
        interrupted: interrupted.clone(),
    };
    std::thread::spawn(move || reader.run(prompts, answers));

    let fake_session = session.clone();
    let mut fake = Fake {
        record,
        out,
        session,
        script,
        interrupted,
        next_request: 0,
        mcp: mcp_config.map(|config| config["mcpServers"]["flottille"].clone()),
        next_message: 0,
        started: None,
        input_tokens: 100,
        totals: std::fs::read_to_string(sessions.join(&fake_session))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default(),
        sessions,
    };
    for prompt in incoming {
        fake.play(&prompt, &answered);
    }
}

/// The value of a flag given as `--flag=value` or `--flag value`.
fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().enumerate().find_map(|(i, arg)| {
        if let Some(value) = arg.strip_prefix(&format!("{name}=")) {
            Some(value.to_owned())
        } else if arg == name {
            args.get(i + 1).cloned()
        } else {
            None
        }
    })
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
        file.write_all(format!("{entry}\n").as_bytes()).unwrap();
    }
}

fn send(out: &Mutex<std::io::Stdout>, message: Value) {
    let mut out = out.lock().unwrap();
    writeln!(out, "{message}").unwrap();
    out.flush().unwrap();
}

struct Reader {
    models: Value,
    slow_controls: Duration,
    record: Record,
    out: Arc<Mutex<std::io::Stdout>>,
    interrupted: Arc<Mutex<bool>>,
}

impl Reader {
    fn run(self, prompts: mpsc::Sender<Value>, answers: mpsc::Sender<Value>) {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if message["type"] == "control_request" && message["request"]["subtype"] != "initialize"
            {
                std::thread::sleep(self.slow_controls);
            }
            self.record.write(json!({"received": message}));
            match message["type"].as_str() {
                Some("user") => {
                    if prompts.send(message).is_err() {
                        break;
                    }
                }
                Some("control_response") => {
                    let _ = answers.send(message);
                }
                Some("control_request") => {
                    let mut answer = json!({});
                    match message["request"]["subtype"].as_str() {
                        Some("interrupt") => *self.interrupted.lock().unwrap() = true,
                        Some("initialize") => {
                            answer = json!({"commands": [], "agents": [], "output_style": "default",
                                "available_output_styles": ["default"], "models": self.models,
                                "account": {}});
                        }
                        _ => {}
                    }
                    send(
                        &self.out,
                        json!({"type": "control_response", "response": {
                            "subtype": "success", "request_id": message["request_id"], "response": answer}}),
                    );
                }
                _ => {}
            }
        }
        std::process::exit(0);
    }
}

struct Fake {
    record: Record,
    out: Arc<Mutex<std::io::Stdout>>,
    session: String,
    script: Value,
    interrupted: Arc<Mutex<bool>>,
    next_request: u64,
    /// The `flottille` server of the MCP configuration `--mcp-config` named.
    mcp: Option<Value>,
    next_message: u64,
    /// The message of the API whose `message_start` was sent last.
    started: Option<String>,
    /// The input tokens the next messages of the API count, as the context in use.
    input_tokens: u64,
    /// What each model used in the session so far.
    totals: Map<String, Value>,
    sessions: PathBuf,
}

impl Fake {
    fn send(&self, message: Value) {
        send(&self.out, message);
    }

    fn is_interrupted(&self) -> bool {
        *self.interrupted.lock().unwrap()
    }

    /// The id of the message a step is a block of: the one it names, or a new one.
    fn message(&mut self, step: &Value) -> String {
        step["message"].as_str().map_or_else(
            || {
                self.next_message += 1;
                format!("msg_fake_{}", self.next_message)
            },
            str::to_owned,
        )
    }

    /// The `message_start` of the API message `id`, unless it was sent already.
    fn start(&mut self, id: &str) {
        if self.started.as_deref() == Some(id) {
            return;
        }
        self.started = Some(id.to_owned());
        self.send(
            json!({"type": "stream_event", "parent_tool_use_id": null, "session_id": self.session,
            "event": {"type": "message_start",
                "message": {"id": id, "role": "assistant", "model": MODEL, "content": []}}}),
        );
    }

    fn assistant(&self, id: &str, block: Value) {
        self.send(
            json!({"type": "assistant", "parent_tool_use_id": null, "session_id": self.session,
            "message": {"id": id, "model": MODEL, "role": "assistant", "content": [block],
                "usage": {"input_tokens": self.input_tokens, "output_tokens": 20,
                    "cache_read_input_tokens": 1000, "cache_creation_input_tokens": 50}}}),
        );
    }

    fn delta(&self, delta: Value) {
        self.send(
            json!({"type": "stream_event", "parent_tool_use_id": null, "session_id": self.session,
            "event": {"type": "content_block_delta", "index": 0, "delta": delta}}),
        );
    }

    fn play(&mut self, prompt: &Value, answered: &Receiver<Value>) {
        *self.interrupted.lock().unwrap() = false;
        let content = &prompt["message"]["content"];
        let text: String = match content {
            Value::String(text) => text.clone(),
            _ => content
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|block| block["text"].as_str())
                .collect(),
        };
        let matched = without_digest(&text);
        let turn = self.script["turns"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|turn| {
                turn["when"]
                    .as_str()
                    .is_some_and(|when| matched.contains(when))
            })
            .cloned()
            .unwrap_or_else(|| json!({"do": [{"say": "ok"}]}));
        self.send(
            json!({"type": "system", "subtype": "init", "session_id": self.session,
            "model": MODEL, "claude_code_version": VERSION, "tools": [], "mcp_servers": []}),
        );
        let mut said = String::new();
        let mut limited = None;
        for step in turn["do"].as_array().into_iter().flatten() {
            if self.is_interrupted() {
                break;
            }
            if let Some(text) = step["say"].as_str() {
                let id = self.message(step);
                said.push_str(text);
                self.start(&id);
                self.delta(json!({"type": "text_delta", "text": text}));
                self.assistant(&id, json!({"type": "text", "text": text}));
            } else if let Some(parts) = step["stream"].as_array() {
                let id = self.message(step);
                let parts: Vec<&str> = parts.iter().filter_map(Value::as_str).collect();
                self.start(&id);
                for part in &parts {
                    self.delta(json!({"type": "text_delta", "text": part}));
                }
                said.push_str(&parts.concat());
                self.assistant(&id, json!({"type": "text", "text": parts.concat()}));
            } else if let Some(text) = step["think"].as_str() {
                let id = self.message(step);
                self.start(&id);
                self.delta(json!({"type": "thinking_delta", "thinking": text}));
                self.assistant(
                    &id,
                    json!({"type": "thinking", "thinking": text, "signature": "x"}),
                );
            } else if step.get("think_hidden").is_some() {
                let id = self.message(step);
                self.start(&id);
                self.delta(json!({"type": "signature_delta", "signature": "x"}));
                self.assistant(
                    &id,
                    json!({"type": "thinking", "thinking": "", "signature": "x"}),
                );
            } else if let Some(tool) = step.get("tool") {
                let id = self.message(step);
                self.assistant(
                    &id,
                    json!({"type": "tool_use", "id": tool["id"], "name": tool["name"],
                    "input": tool["input"]}),
                );
                self.send(
                    json!({"type": "user", "parent_tool_use_id": null, "session_id": self.session,
                    "message": {"role": "user", "content": [{"type": "tool_result",
                        "tool_use_id": tool["id"], "content": tool["result"],
                        "is_error": tool["error"] == true}]}}),
                );
            } else if let Some(call) = step.get("mcp") {
                self.call_mcp(call);
            } else if let Some(asked) = step.get("permission") {
                let answer = self.ask_permission(asked, answered);
                self.record.write(json!({"permission": answer}));
            } else if step.get("compaction").is_some() {
                self.send(
                    json!({"type": "system", "subtype": "status", "status": "compacting",
                    "session_id": self.session}),
                );
                self.send(json!({"type": "system", "subtype": "compact_boundary", "session_id": self.session,
                    "compact_metadata": {"trigger": "auto", "pre_tokens": 190000, "post_tokens": 12000}}));
            } else if step.get("retry").is_some() {
                self.send(
                    json!({"type": "system", "subtype": "api_retry", "session_id": self.session,
                    "attempt": 1, "max_retries": 10, "retry_delay_ms": 500, "error_status": 529,
                    "error": step["retry"].as_str().unwrap_or("overloaded")}),
                );
            } else if let Some(info) = step.get("rate_limit") {
                self.send(
                    json!({"type": "rate_limit_event", "session_id": self.session,
                    "uuid": "u-limit", "rate_limit_info": info}),
                );
            } else if let Some(text) = step["own"].as_str() {
                self.send(json!({"type": "assistant", "parent_tool_use_id": null,
                    "session_id": self.session,
                    "message": {"model": "<synthetic>", "role": "assistant",
                        "content": [{"type": "text", "text": text}]}}));
            } else if let Some(kind) = step["limit"].as_str() {
                let mut info = json!({"status": "rejected", "rateLimitType": kind,
                    "resetsAt": 1792950000});
                if let Some(windows) = step.get("windows") {
                    info["unifiedWindows"] = windows.clone();
                }
                self.send(
                    json!({"type": "rate_limit_event", "session_id": self.session,
                    "uuid": "u-limit", "rate_limit_info": info}),
                );
                let text = "You've hit your limit · resets 3pm";
                self.send(json!({"type": "assistant", "parent_tool_use_id": null,
                    "session_id": self.session, "error": "rate_limit",
                    "message": {"model": "<synthetic>", "role": "assistant",
                        "content": [{"type": "text", "text": text}]}}));
                limited = Some(text);
            } else if let Some(tokens) = step["context"].as_u64() {
                self.input_tokens = tokens;
            } else if step["garbage"] == true {
                let mut out = self.out.lock().unwrap();
                out.write_all(b"\xff\xfe not text\n").unwrap();
                out.flush().unwrap();
            } else if let Some(ms) = step["wait"].as_u64() {
                let deadline = Instant::now() + Duration::from_millis(ms);
                while Instant::now() < deadline && !self.is_interrupted() {
                    std::thread::sleep(Duration::from_millis(10));
                }
            } else if step["hang"] == true {
                while !self.is_interrupted() {
                    std::thread::sleep(Duration::from_millis(10));
                }
            } else if let Some(code) = step["die"].as_i64() {
                std::process::exit(code as i32);
            }
        }
        let interrupted = self.is_interrupted();
        let error = turn["error"].as_str().or(limited);
        if let (Some(kind), Some(text)) = (turn["error_kind"].as_str(), error) {
            self.send(json!({"type": "assistant", "parent_tool_use_id": null,
                "session_id": self.session, "error": kind,
                "message": {"model": "<synthetic>", "role": "assistant",
                    "content": [{"type": "text", "text": text}]}}));
        }
        let subtype = match turn["subtype"].as_str() {
            Some(subtype) => subtype,
            None if interrupted => "error_during_execution",
            None => "success",
        };
        let used = turn.get("used").cloned().unwrap_or_else(|| {
            json!({MODEL: {"inputTokens": 100, "outputTokens": 20,
                "cacheReadInputTokens": 1000, "cacheCreationInputTokens": 50, "costUSD": 0.0125}})
        });
        let used = used.as_object().cloned().unwrap_or_default();
        for (model, counts) in &used {
            let total = self.totals.entry(model.clone()).or_insert_with(|| {
                json!({"inputTokens": 0, "outputTokens": 0, "cacheReadInputTokens": 0,
                    "cacheCreationInputTokens": 0, "webSearchRequests": 0, "costUSD": 0.0,
                    "contextWindow": 200000, "maxOutputTokens": 32000})
            });
            for key in [
                "inputTokens",
                "outputTokens",
                "cacheReadInputTokens",
                "cacheCreationInputTokens",
            ] {
                total[key] =
                    json!(total[key].as_u64().unwrap_or(0) + counts[key].as_u64().unwrap_or(0));
            }
            total["costUSD"] = json!(
                total["costUSD"].as_f64().unwrap_or(0.0)
                    + counts["costUSD"].as_f64().unwrap_or(0.0)
            );
        }
        let _ = std::fs::write(
            self.sessions.join(&self.session),
            Value::Object(self.totals.clone()).to_string(),
        );
        let cost: f64 = self
            .totals
            .values()
            .filter_map(|t| t["costUSD"].as_f64())
            .sum();
        let main = used
            .get(MODEL)
            .or(used.values().next())
            .cloned()
            .unwrap_or_default();
        let count = |key: &str| main[key].as_u64().unwrap_or(0);
        let mut result = json!({"type": "result", "subtype": subtype, "session_id": self.session,
            "is_error": error.is_some(), "num_turns": 1, "duration_ms": 10, "duration_api_ms": 8,
            "stop_reason": turn["stop_reason"].as_str().unwrap_or("end_turn"),
            "result": error.unwrap_or(&said), "total_cost_usd": cost,
            "usage": {"input_tokens": count("inputTokens"), "output_tokens": count("outputTokens"),
                "cache_read_input_tokens": count("cacheReadInputTokens"),
                "cache_creation_input_tokens": count("cacheCreationInputTokens")},
            "modelUsage": self.totals,
            "permission_denials": []});
        if turn["no_window"] == true {
            result["modelUsage"] = json!({});
        }
        if let Some(error) = error {
            result["errors"] = json!([error]);
        }
        self.send(result);
    }

    /// A call on the MCP server, as `claude` makes it. What it said before travels through the
    /// bridge, so the call waits a little for it to reach the daemon first: the call lands
    /// between the pieces of the message under way.
    fn call_mcp(&mut self, call: &Value) {
        let tool = call["tool"].as_str().unwrap_or_default();
        // With an `id`, the call is the tool use `claude` announces on its output before the
        // request, and carries as `claudecode/toolUseId`: the process number makes it one of this
        // session, as a real tool use's id is. `unseen` leaves the announcement out.
        let tool_use = call["id"]
            .as_str()
            .map(|id| format!("toolu_{}_{id}", std::process::id()));
        if let Some(id) = &tool_use
            && call["unseen"] != true
        {
            let message = self.message(call);
            self.assistant(
                &message,
                json!({"type": "tool_use", "id": id, "name": format!("mcp__flottille__{tool}"),
                    "input": call["arguments"]}),
            );
        }
        std::thread::sleep(Duration::from_millis(300));
        let outcome = match &self.mcp {
            None => Err("no MCP server was configured".to_owned()),
            Some(server) => mcp_call(server, tool, &call["arguments"], tool_use.as_deref()),
        };
        let (status, body) = match outcome {
            Ok((status, body)) => (status, body),
            Err(error) => (0, json!({"error": error})),
        };
        self.record
            .write(json!({"mcp": {"status": status, "body": body}}));
    }

    fn ask_permission(&mut self, asked: &Value, answered: &Receiver<Value>) -> Value {
        let id = format!("permission-{}", self.next_request);
        self.next_request += 1;
        let tool = asked["tool"].as_str().unwrap_or("Bash");
        self.send(
            json!({"type": "control_request", "request_id": id, "request": {
            "subtype": "can_use_tool", "tool_name": tool, "input": asked["input"].clone(),
            "tool_use_id": format!("toolu_{id}")}}),
        );
        loop {
            match answered.recv_timeout(Duration::from_secs(30)) {
                Ok(answer) if answer["response"]["request_id"] == id.as_str() => {
                    return answer["response"].clone();
                }
                Ok(_) => continue,
                Err(RecvTimeoutError::Timeout) => return json!({"timeout": true}),
                Err(RecvTimeoutError::Disconnected) => return json!({"closed": true}),
            }
        }
    }
}

/// A tool called on an HTTP MCP server: the status and the answer of its `tools/call`.
fn mcp_call(
    server: &Value,
    tool: &str,
    arguments: &Value,
    tool_use: Option<&str>,
) -> Result<(u16, Value), String> {
    let url = server["url"].as_str().ok_or("the MCP server has no url")?;
    let mut headers: Vec<(String, String)> = server["headers"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, value)| (name.clone(), value.as_str().unwrap_or_default().to_owned()))
        .collect();
    let (_, _, response_headers) = post(
        url,
        &headers,
        &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "flottille-fake-claude", "version": VERSION}}}),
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
    if let Some(id) = tool_use {
        params["_meta"] = json!({"claudecode/toolUseId": id});
    }
    let (status, body, _) = post(
        url,
        &headers,
        &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": params}),
    )?;
    Ok((status, body))
}

/// One HTTP/1.1 POST of a JSON body: the status, the JSON answer (from a JSON body or the last
/// `data:` line of an event stream) and the headers, by lowercase name.
fn post(
    url: &str,
    headers: &[(String, String)],
    body: &Value,
) -> Result<(u16, Value, HashMap<String, String>), String> {
    let rest = url
        .strip_prefix("http://")
        .ok_or("only http:// MCP servers are supported")?;
    let (host, path) = match rest.find('/') {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, "/"),
    };
    let mut stream = TcpStream::connect(host).map_err(|e| format!("connect {host}: {e}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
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
/// repeats the words of earlier sessions, never the message a turn answers.
fn without_digest(text: &str) -> String {
    const END: &str = "</flottille_memory>";
    match (text.find("<flottille_memory"), text.find(END)) {
        (Some(start), Some(end)) if start < end => {
            format!("{}{}", &text[..start], &text[end + END.len()..])
        }
        _ => text.to_owned(),
    }
}
