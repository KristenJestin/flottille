//! Flottille's Codex bridge (`flottille bridge codex`), driven over ACP as the daemon drives it,
//! in front of the fake `codex` (`crates/flottille-fake-codex`). No real `codex` ever runs here.

use crate::common;

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use common::User;
use serde_json::{Value, json};

/// One bridge process, its ACP messages read line by line.
struct Bridge {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: mpsc::Receiver<Value>,
    next: u64,
    /// What `initialize` said it takes.
    capabilities: Value,
}

impl Bridge {
    fn start(user: &User) -> Bridge {
        let mut child = user
            .command(&["bridge", "codex"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (sender, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if sender.send(serde_json::from_str(&line).unwrap()).is_err() {
                    break;
                }
            }
        });
        let stdin = child.stdin.take();
        let mut bridge = Bridge {
            child,
            stdin,
            lines,
            next: 0,
            capabilities: Value::Null,
        };
        let (initialized, _) = bridge.request(
            "initialize",
            json!({"protocolVersion": 1, "clientCapabilities": {},
                "clientInfo": {"name": "test", "version": "0"}}),
        );
        let initialized = initialized.unwrap();
        assert_eq!(initialized["protocolVersion"], 1);
        assert_eq!(
            initialized["agentCapabilities"]["sessionCapabilities"],
            json!({"resume": {}})
        );
        bridge.capabilities = initialized["agentCapabilities"].clone();
        bridge
    }

    fn send(&mut self, message: Value) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{message}").unwrap();
        stdin.flush().unwrap();
    }

    fn next(&self) -> Value {
        self.lines
            .recv_timeout(Duration::from_secs(10))
            .expect("no message from the bridge within 10 s")
    }

    /// Sends a request and reads up to its answer: its result or its error, and every message
    /// before it.
    fn request(&mut self, method: &str, params: Value) -> (Result<Value, Value>, Vec<Value>) {
        self.next += 1;
        let id = self.next;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let mut seen = Vec::new();
        loop {
            let message = self.next();
            assert!(
                message.get("method").is_none() || message.get("id").is_none(),
                "the bridge asked {message}"
            );
            if message.get("method").is_none() && message["id"] == id {
                return match message.get("error") {
                    Some(error) => (Err(error.clone()), seen),
                    None => (Ok(message["result"].clone()), seen),
                };
            }
            seen.push(message);
        }
    }

    fn open(&mut self, user: &User, tools: &[&str]) -> (String, Value) {
        let (opened, _) = self.request("session/new", new_session(user, tools));
        let opened = opened.unwrap();
        (opened["sessionId"].as_str().unwrap().to_owned(), opened)
    }

    fn prompt(&mut self, session: &str, text: &str) -> (Result<Value, Value>, Vec<Value>) {
        self.request(
            "session/prompt",
            json!({"sessionId": session, "prompt": [{"type": "text", "text": text}]}),
        )
    }

    /// Sends a prompt without waiting for its answer: its id.
    fn prompt_later(&mut self, session: &str, text: &str) -> u64 {
        self.next += 1;
        let id = self.next;
        self.send(
            json!({"jsonrpc": "2.0", "id": id, "method": "session/prompt",
            "params": {"sessionId": session, "prompt": [{"type": "text", "text": text}]}}),
        );
        id
    }

    fn answer_to(&self, id: u64) -> Value {
        loop {
            let message = self.next();
            if message["id"] == id {
                return message;
            }
        }
    }

    fn close(mut self) -> Option<i32> {
        drop(self.stdin.take());
        self.child.wait().unwrap().code()
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The options the daemon gives every Codex session (`codex::session_meta`).
fn meta(tools: &[&str]) -> Value {
    json!({"codex": {"instructions": "You are the agent of zebra.", "tools": tools}})
}

fn server() -> Value {
    json!({"type": "http", "name": "flottille", "url": "http://127.0.0.1:9/mcp",
        "headers": [{"name": "Authorization", "value": "Bearer invented-token-1"}]})
}

fn new_session(user: &User, tools: &[&str]) -> Value {
    std::fs::create_dir_all(user.path("work")).unwrap();
    json!({"cwd": user.path("work"), "mcpServers": [server()], "_meta": meta(tools)})
}

/// The updates of the conversation: the account's limits, which come when Codex answers them, are
/// none of it.
fn updates(seen: &[Value]) -> Vec<Value> {
    seen.iter()
        .filter(|m| m["method"] == "session/update")
        .map(|m| m["params"]["update"].clone())
        .filter(|update| update["_meta"]["flottille"]["limits"].is_null())
        .collect()
}

/// The messages the fake `codex` read, of one method.
fn sent(user: &User, method: &str) -> Vec<Value> {
    user.codex_received()
        .into_iter()
        .filter_map(|e| e.get("received").cloned())
        .filter(|m| m["method"] == method)
        .collect()
}

fn starts(user: &User) -> Vec<Value> {
    user.codex_received()
        .into_iter()
        .filter_map(|e| e.get("started").cloned())
        .collect()
}

fn failures(seen: &[Value]) -> Vec<(String, String, String)> {
    updates(seen)
        .iter()
        .filter_map(|u| {
            let failure = &u["_meta"]["jetbrains"]["air"]["sessionFailure"];
            failure.is_object().then(|| {
                let text = |key: &str| failure[key].as_str().unwrap_or_default().to_owned();
                (text("severity"), text("category"), text("message"))
            })
        })
        .collect()
}

#[test]
fn the_bridge_starts_codex_bare_and_its_thread_with_no_environment_and_flottille_s_server_only() {
    let user = User::with_fake_codex();
    let mut bridge = Bridge::start(&user);

    let (session, _) = bridge.open(
        &user,
        &["mcp__flottille__fs_read", "mcp__flottille__report"],
    );

    let started = &starts(&user)[0];
    // No switch on the command line: one Codex does not know would stop it there.
    assert_eq!(
        started["argv"],
        json!(["app-server", "--listen", "stdio://"])
    );
    let configuration =
        std::fs::read_to_string(user.path("data/flottille/agents/codex/codex/config.toml"))
            .unwrap();
    for switch in [
        "approval_policy=\"never\"",
        "sandbox_mode=\"read-only\"",
        "features.shell_tool=false",
        "agents.enabled=false",
    ] {
        assert!(configuration.lines().any(|l| l == switch), "{switch}");
    }
    assert_eq!(started["cwd"], user.path("work").to_str().unwrap());
    let data = user.path("data/flottille/agents/codex");
    let env = &started["env"];
    for (name, value) in [
        ("CODEX_HOME", data.join("codex").to_str().unwrap()),
        ("HOME", data.join("home").to_str().unwrap()),
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("CODEX_INTERNAL_APP_SERVER_REMOTE_CONTROL_DISABLED", "1"),
    ] {
        assert_eq!(env[name], value, "{name}");
    }
    // The token goes through Codex's input only, never its command line or its environment.
    assert!(!started.to_string().contains("invented-token-1"));
    assert_eq!(
        sent(&user, "initialize")[0]["params"]["capabilities"],
        json!({"experimentalApi": true})
    );
    assert_eq!(sent(&user, "initialized").len(), 1);
    assert_eq!(sent(&user, "account/read").len(), 1);
    let thread = &sent(&user, "thread/start")[0]["params"];
    assert_eq!(
        thread,
        &json!({
            "cwd": user.path("work"),
            "approvalPolicy": "never",
            "sandbox": "read-only",
            "baseInstructions": "You are the agent of zebra.",
            "environments": [],
            "config": {"mcp_servers": {"flottille": {
                "url": "http://127.0.0.1:9/mcp",
                "http_headers": {"Authorization": "Bearer invented-token-1"},
                "enabled_tools": ["fs_read", "report"],
                "required": true,
                "default_tools_approval_mode": "approve",
                "omit_tools_from": ["deferred", "code_mode"],
                "tool_timeout_sec": 600,
            }}},
        })
    );
    assert!(session.starts_with("thread-"), "{session}");
    assert_eq!(bridge.close(), Some(0));
}

#[test]
fn options_that_are_not_bare_are_refused() {
    let user = User::with_fake_codex();
    let mut bridge = Bridge::start(&user);
    let mut cases = Vec::new();
    for (key, value) in [
        ("sandbox", json!("danger-full-access")),
        ("tools", json!(["shell"])),
    ] {
        let mut params = new_session(&user, &["mcp__flottille__report"]);
        params["_meta"]["codex"][key] = value;
        cases.push(params);
    }
    let mut no_meta = new_session(&user, &[]);
    no_meta["_meta"] = json!({});
    cases.push(no_meta);
    let mut another_server = new_session(&user, &[]);
    another_server["mcpServers"] = json!([server(), {"type": "http", "name": "more", "url": "u"}]);
    cases.push(another_server);

    for params in cases {
        let (refused, _) = bridge.request("session/new", params.clone());

        assert!(refused.is_err(), "{params}");
    }
    assert!(starts(&user).is_empty());
}

#[test]
fn a_prompt_streams_text_thoughts_and_tool_calls_then_the_usage_and_its_stop_reason() {
    let user = User::with_fake_codex();
    user.codex_script(json!({"turns": [{"when": "hello", "do": [
        {"think": "a greeting"},
        {"tool": {"id": "call-1", "tool": "fs_read", "arguments": {"path": "README.md"},
            "result": [{"type": "text", "text": "# App"}]}},
        {"tool": {"id": "call-2", "tool": "fs_read", "arguments": {"path": "nope"},
            "error": "no such file"}},
        {"say": "Hello!"},
    ]}]}));
    let mut bridge = Bridge::start(&user);
    let (session, _) = bridge.open(&user, &["mcp__flottille__fs_read"]);

    let (answer, seen) = bridge.prompt(&session, "hello there");

    let answer = answer.unwrap();
    assert_eq!(answer["stopReason"], "end_turn");
    assert_eq!(
        answer["usage"],
        json!({"inputTokens": 200, "outputTokens": 100, "cachedReadTokens": 1000,
            "totalTokens": 1300})
    );
    let updates = updates(&seen);
    let kinds: Vec<&str> = updates
        .iter()
        .map(|u| u["sessionUpdate"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        [
            "agent_thought_chunk",
            "tool_call",
            "tool_call_update",
            "tool_call",
            "tool_call_update",
            "agent_message_chunk",
            "usage_update",
        ]
    );
    assert_eq!(updates[0]["content"]["text"], "a greeting");
    assert_eq!(
        updates[1],
        json!({"sessionUpdate": "tool_call", "toolCallId": "call-1",
            "title": "mcp__flottille__fs_read", "kind": "other", "status": "in_progress",
            "rawInput": {"path": "README.md"}})
    );
    assert_eq!(updates[2]["status"], "completed");
    assert_eq!(
        updates[2]["rawOutput"],
        json!([{"type": "text", "text": "# App"}])
    );
    assert_eq!(updates[4]["status"], "failed");
    assert_eq!(updates[5]["content"]["text"], "Hello!");
    assert_eq!(
        updates[6],
        json!({"sessionUpdate": "usage_update", "used": 1300, "size": 272000})
    );
    let turn = &sent(&user, "turn/start")[0]["params"];
    assert_eq!(
        turn,
        &json!({"threadId": session,
            "input": [{"type": "text", "text": "hello there", "text_elements": []}],
            "model": "gpt-fake", "effort": "medium", "environments": []})
    );
}

/// The input of the one turn the fake `codex` was given for this prompt, on a bridge that says it
/// takes images.
fn input_of(blocks: Value) -> Value {
    let user = User::with_fake_codex();
    let mut bridge = Bridge::start(&user);
    assert_eq!(
        bridge.capabilities["promptCapabilities"],
        json!({"image": true, "audio": false, "embeddedContext": false})
    );
    let (session, _) = bridge.open(&user, &[]);

    let (answer, _) = bridge.request(
        "session/prompt",
        json!({"sessionId": session, "prompt": blocks}),
    );

    assert_eq!(answer.unwrap()["stopReason"], "end_turn");
    let turns = sent(&user, "turn/start");
    assert_eq!(turns.len(), 1);
    turns[0]["params"]["input"].clone()
}

#[test]
fn an_image_reaches_codex() {
    let input = input_of(json!([
        {"type": "text", "text": "what is this?"},
        {"type": "image", "mimeType": "image/png", "data": "aW52ZW50ZWQ="},
    ]));

    assert_eq!(
        input,
        json!([
            {"type": "text", "text": "what is this?", "text_elements": []},
            {"type": "image", "url": "data:image/png;base64,aW52ZW50ZWQ="},
        ])
    );
}

#[test]
fn several_images_keep_their_order_in_the_message() {
    let input = input_of(json!([
        {"type": "image", "mimeType": "image/png", "data": "b25l"},
        {"type": "text", "text": "before"},
        {"type": "text", "text": "and between"},
        {"type": "image", "mimeType": "image/jpeg", "data": "dHdv"},
        {"type": "image", "mimeType": "image/webp", "data": "dGhyZWU="},
        {"type": "text", "text": "after"},
    ]));

    assert_eq!(
        input,
        json!([
            {"type": "image", "url": "data:image/png;base64,b25l"},
            {"type": "text", "text": "before\n\nand between", "text_elements": []},
            {"type": "image", "url": "data:image/jpeg;base64,dHdv"},
            {"type": "image", "url": "data:image/webp;base64,dGhyZWU="},
            {"type": "text", "text": "after", "text_elements": []},
        ])
    );
}

#[test]
fn a_cancel_interrupts_codex_and_the_turn_ends_cancelled() {
    let user = User::with_fake_codex();
    user.codex_script(
        json!({"turns": [{"when": "long", "do": [{"say": "Working on it"}, {"hang": true}]}]}),
    );
    let mut bridge = Bridge::start(&user);
    let (session, _) = bridge.open(&user, &[]);
    let id = bridge.prompt_later(&session, "a long task");
    while bridge.next()["params"]["update"]["content"]["text"] != "Working on it" {}

    bridge.send(
        json!({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": session}}),
    );

    assert_eq!(bridge.answer_to(id)["result"]["stopReason"], "cancelled");
    let interrupts = sent(&user, "turn/interrupt");
    assert_eq!(interrupts.len(), 1);
    assert_eq!(interrupts[0]["params"]["threadId"], session.as_str());
    assert_eq!(interrupts[0]["params"]["turnId"], "turn-1");
}

/// A call of Flottille's `fs_read` that starts, and that Codex never says the end of.
fn slow_call(id: &str) -> Value {
    json!({"item": {"type": "mcpToolCall", "id": id, "server": "flottille", "tool": "fs_read",
        "status": "inProgress", "arguments": {}}})
}

/// The updates of the tool calls, as their id and status.
fn call_ends(seen: &[Value]) -> Vec<(String, String)> {
    updates(seen)
        .iter()
        .filter(|u| u["sessionUpdate"] == "tool_call_update")
        .map(|u| {
            let text = |key: &str| u[key].as_str().unwrap_or_default().to_owned();
            (text("toolCallId"), text("status"))
        })
        .collect()
}

#[test]
fn a_codex_tool_call_cancelled_midway_is_ended() {
    let user = User::with_fake_codex();
    user.codex_script(json!({"turns": [{"when": "long", "do": [
        {"tool": {"id": "call-done", "tool": "fs_read", "arguments": {}, "result": []}},
        slow_call("call-slow"),
        {"hang": true},
    ]}]}));
    let mut bridge = Bridge::start(&user);
    let (session, _) = bridge.open(&user, &["mcp__flottille__fs_read"]);
    let id = bridge.prompt_later(&session, "a long task");
    let mut seen = Vec::new();
    while seen
        .last()
        .is_none_or(|m: &Value| m["params"]["update"]["toolCallId"] != "call-slow")
    {
        seen.push(bridge.next());
    }

    bridge.send(
        json!({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": session}}),
    );

    // Its end comes before the prompt's answer, and the call that had one gets no other.
    while seen.last().is_none_or(|m| m["id"] != id) {
        seen.push(bridge.next());
    }
    assert_eq!(
        seen.last().unwrap()["result"]["stopReason"],
        "cancelled",
        "{seen:?}"
    );
    assert_eq!(
        call_ends(&seen),
        [
            ("call-done".to_owned(), "completed".to_owned()),
            ("call-slow".to_owned(), "failed".to_owned()),
        ]
    );
}

#[test]
fn a_codex_tool_call_open_when_its_turn_fails_is_ended() {
    let user = User::with_fake_codex();
    user.codex_script(
        json!({"turns": [{"when": "long", "do": [slow_call("call-slow")],
        "error": {"message": "the server is down", "codexErrorInfo": "serverOverloaded"}}]}),
    );
    let mut bridge = Bridge::start(&user);
    let (session, _) = bridge.open(&user, &["mcp__flottille__fs_read"]);

    let (answer, seen) = bridge.prompt(&session, "a long task");

    answer.unwrap();
    assert_eq!(
        call_ends(&seen),
        [("call-slow".to_owned(), "failed".to_owned())]
    );
}

#[test]
fn a_tool_of_codex_s_own_interrupts_the_turn_and_fails_the_prompt() {
    let user = User::with_fake_codex();
    user.codex_script(json!({"turns": [
        {"when": "shell", "do": [
            {"item": {"type": "commandExecution", "id": "c-1", "command": "ls"}},
            {"hang": true}]},
        {"when": "other", "do": [
            {"item": {"type": "mcpToolCall", "id": "m-1", "server": "elsewhere", "tool": "run",
                "status": "inProgress", "arguments": {}}},
            {"hang": true}]},
    ]}));
    let mut bridge = Bridge::start(&user);
    let (session, _) = bridge.open(&user, &[]);

    let (shell, _) = bridge.prompt(&session, "shell");
    let (other, _) = bridge.prompt(&session, "other");

    let shell = shell.unwrap_err()["message"].as_str().unwrap().to_owned();
    assert!(
        shell.contains("Codex started its own commandExecution"),
        "{shell}"
    );
    assert!(shell.contains("bare mode"), "{shell}");
    let other = other.unwrap_err()["message"].as_str().unwrap().to_owned();
    assert!(
        other.contains("a tool of the MCP server elsewhere"),
        "{other}"
    );
    assert_eq!(sent(&user, "turn/interrupt").len(), 2);
}

#[test]
fn codex_s_own_requests_are_refused() {
    let user = User::with_fake_codex();
    user.codex_script(json!({"turns": [{"when": "ask", "do": [
        {"request": "item/commandExecution/requestApproval"},
        {"request": "item/tool/requestUserInput"},
        {"say": "done"},
    ]}]}));
    let mut bridge = Bridge::start(&user);
    let (session, _) = bridge.open(&user, &[]);

    let (answer, _) = bridge.prompt(&session, "ask");

    assert_eq!(answer.unwrap()["stopReason"], "end_turn");
    let answered: Vec<Value> = user
        .codex_received()
        .into_iter()
        .filter_map(|e| e.get("answered").cloned())
        .collect();
    assert_eq!(answered.len(), 2);
    for answer in answered {
        assert!(answer["result"].is_null(), "{answer}");
        assert!(
            answer["error"]["message"]
                .as_str()
                .unwrap()
                .contains("Flottille's tools only"),
            "{answer}"
        );
    }
}

fn offered(answer: &Value, id: &str) -> Option<Vec<String>> {
    let option = answer["configOptions"]
        .as_array()?
        .iter()
        .find(|o| o["id"] == id)?;
    Some(
        option["options"]
            .as_array()?
            .iter()
            .map(|v| v["value"].as_str().unwrap().to_owned())
            .collect(),
    )
}

fn current(answer: &Value, id: &str) -> Value {
    answer["configOptions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["id"] == id)
        .unwrap()["currentValue"]
        .clone()
}

#[test]
fn the_models_and_efforts_offered_are_codex_s_and_go_with_the_next_turn() {
    let user = User::with_fake_codex();
    let mut bridge = Bridge::start(&user);
    let (session, opened) = bridge.open(&user, &[]);
    assert_eq!(
        offered(&opened, "model").unwrap(),
        ["gpt-fake", "gpt-fake-mini"]
    );
    assert_eq!(current(&opened, "model"), "gpt-fake");
    assert_eq!(
        offered(&opened, "effort").unwrap(),
        ["low", "medium", "high"]
    );
    assert_eq!(current(&opened, "effort"), "medium");
    let category = opened["configOptions"][1]["category"].clone();
    assert_eq!(category, "thought_level");

    let (unknown, _) = bridge.request(
        "session/set_config_option",
        json!({"sessionId": session, "configId": "model", "value": "gpt-fake-hidden"}),
    );
    let unknown = unknown.unwrap_err()["message"].as_str().unwrap().to_owned();
    assert!(unknown.contains("gpt-fake, gpt-fake-mini"), "{unknown}");
    let (mini, _) = bridge.request(
        "session/set_config_option",
        json!({"sessionId": session, "configId": "model", "value": "gpt-fake-mini"}),
    );
    // The effort set goes back to the model's own when the new one does not offer it.
    let mini = mini.unwrap();
    assert_eq!(current(&mini, "effort"), "low");
    let (high, _) = bridge.request(
        "session/set_config_option",
        json!({"sessionId": session, "configId": "effort", "value": "high"}),
    );
    assert!(high.is_err());
    let (minimal, _) = bridge.request(
        "session/set_config_option",
        json!({"sessionId": session, "configId": "effort", "value": "minimal"}),
    );
    assert_eq!(current(&minimal.unwrap(), "effort"), "minimal");
    bridge.prompt(&session, "hello").0.unwrap();

    let turn = &sent(&user, "turn/start")[0]["params"];
    assert_eq!(turn["model"], "gpt-fake-mini");
    assert_eq!(turn["effort"], "minimal");
}

#[test]
fn a_workspace_plan_s_sign_in_or_none_is_refused_before_any_thread() {
    for (account, says) in [
        (
            json!({"type": "chatgpt", "email": "a@example.com", "planType": "enterprise"}),
            "ChatGPT enterprise plan",
        ),
        (Value::Null, "Codex is not signed in"),
    ] {
        let user = User::with_fake_codex();
        user.codex_script(json!({"account": account}));
        let mut bridge = Bridge::start(&user);

        let (refused, _) = bridge.request("session/new", new_session(&user, &[]));

        let refused = refused.unwrap_err()["message"].as_str().unwrap().to_owned();
        assert!(refused.contains(says), "{refused}");
        assert!(sent(&user, "thread/start").is_empty());
        // The bridge goes on: the next open starts another `codex`.
        user.codex_script(json!({}));
        bridge.open(&user, &[]);
        assert_eq!(starts(&user).len(), 2);
    }
}

/// What `codex app-server` 0.166.0 really answers `account/read` with when no login is there
/// (seen on a real run, #875): `account: null, requiresOpenaiAuth: true`. The daemon reads the
/// code, never the text, so the refusal carries `unauthorized` as a turn's 401 does; a plan
/// Flottille refuses is no login gone, and carries none.
#[test]
fn a_codex_with_no_login_at_open_is_tagged_unauthorized() {
    let user = User::with_fake_codex();
    user.codex_script(json!({"account": Value::Null}));
    let mut bridge = Bridge::start(&user);

    let (refused, _) = bridge.request("session/new", new_session(&user, &[]));

    let refused = refused.unwrap_err();
    assert!(
        refused["message"]
            .as_str()
            .unwrap()
            .contains("Codex is not signed in"),
        "{refused}"
    );
    assert_eq!(refused["data"]["code"], "unauthorized", "{refused}");
    assert!(sent(&user, "thread/start").is_empty());

    user.codex_script(json!({"account":
        {"type": "chatgpt", "email": "a@example.com", "planType": "enterprise"}}));
    let (plan, _) = bridge.request("session/new", new_session(&user, &[]));
    assert!(plan.unwrap_err()["data"].is_null());
}

#[test]
fn a_resumed_session_resumes_its_thread_with_a_fresh_server_and_an_unknown_one_fails() {
    let user = User::with_fake_codex();
    let mut first = Bridge::start(&user);
    let (session, _) = first.open(&user, &["mcp__flottille__report"]);
    assert_eq!(first.close(), Some(0));

    let mut second = Bridge::start(&user);
    let mut params = new_session(&user, &["mcp__flottille__report"]);
    params["sessionId"] = session.clone().into();
    params["mcpServers"][0]["headers"][0]["value"] = "Bearer invented-token-2".into();
    let (resumed, _) = second.request("session/resume", params.clone());

    let resumed = resumed.unwrap();
    assert!(resumed.get("sessionId").is_none());
    assert_eq!(current(&resumed, "model"), "gpt-fake");
    let resume = &sent(&user, "thread/resume")[0]["params"];
    assert_eq!(resume["threadId"], session.as_str());
    assert!(resume.get("environments").is_none());
    assert_eq!(
        resume["config"]["mcp_servers"]["flottille"]["http_headers"],
        json!({"Authorization": "Bearer invented-token-2"})
    );
    second.prompt(&session, "hello").0.unwrap();
    assert_eq!(
        sent(&user, "turn/start")[0]["params"]["environments"],
        json!([])
    );

    let mut third = Bridge::start(&user);
    params["sessionId"] = "thread-unknown".into();
    let (unknown, _) = third.request("session/resume", params);
    assert!(unknown.is_err());
}

#[test]
fn a_failed_turn_ends_with_a_failure_and_only_a_sign_in_error_fails_the_prompt() {
    let user = User::with_fake_codex();
    user.codex_script(json!({"turns": [
        {"when": "limit", "do": [], "error": {"message": "You've hit your usage limit.",
            "codexErrorInfo": "usageLimitExceeded"}},
        {"when": "broken", "do": [], "error": {"message": "stream disconnected",
            "codexErrorInfo": {"responseStreamDisconnected": {"httpStatusCode": 502}}}},
        {"when": "signed", "do": [], "error": {"message": "401 Unauthorized",
            "codexErrorInfo": "unauthorized"}},
        {"when": "busy", "do": [{"retry": "server overloaded"}, {"say": "ok"}]},
        {"when": "long", "do": [{"compaction": true}, {"say": "ok"}]},
    ]}));
    let mut bridge = Bridge::start(&user);
    let (session, _) = bridge.open(&user, &[]);

    let (limit, limit_seen) = bridge.prompt(&session, "limit");
    let (broken, broken_seen) = bridge.prompt(&session, "broken");
    let (busy, busy_seen) = bridge.prompt(&session, "busy");
    let (long, long_seen) = bridge.prompt(&session, "long");
    let (signed, _) = bridge.prompt(&session, "signed");

    assert_eq!(limit.unwrap()["stopReason"], "end_turn");
    assert_eq!(
        failures(&limit_seen),
        [(
            "error".into(),
            "limit".into(),
            "You've hit your usage limit.".into()
        )]
    );
    assert_eq!(broken.unwrap()["stopReason"], "end_turn");
    assert_eq!(failures(&broken_seen)[0].1, "service");
    assert_eq!(busy.unwrap()["stopReason"], "end_turn");
    assert_eq!(
        failures(&busy_seen),
        [(
            "warning".into(),
            String::new(),
            "the provider is retrying: server overloaded".into()
        )]
    );
    long.unwrap();
    let compaction = updates(&long_seen)
        .into_iter()
        .find(|u| u["_meta"]["contextCompaction"].is_object())
        .unwrap();
    assert_eq!(compaction["status"], "completed");
    let signed = signed.unwrap_err();
    assert_eq!(signed["message"], "401 Unauthorized");
    // Tagged, so that the daemon reads the code, never a number in the text.
    assert_eq!(signed["data"]["code"], "unauthorized");
}

/// What `codex app-server` 0.166.0 really ends a turn with when no login is there (seen on a real
/// run in an empty Codex folder, #875): not `unauthorized`, but the 401 its request got, said as
/// the connection's failure.
#[test]
fn a_codex_with_no_login_fails_the_prompt_with_the_401_it_really_says() {
    let user = User::with_fake_codex();
    let refused = "unexpected status 401 Unauthorized: Missing bearer or basic authentication in \
                   header, url: https://api.openai.com/v1/responses";
    user.codex_script(json!({"turns": [
        {"when": "signed out", "do": [], "error": {"message": refused,
            "codexErrorInfo": {"httpConnectionFailed": {"httpStatusCode": 401}}}},
        {"when": "unreachable", "do": [], "error": {"message": "connection refused",
            "codexErrorInfo": {"httpConnectionFailed": {"httpStatusCode": null}}}},
        {"when": "overloaded", "do": [], "error": {"message": "bad gateway",
            "codexErrorInfo": {"httpConnectionFailed": {"httpStatusCode": 502}}}},
    ]}));
    let mut bridge = Bridge::start(&user);
    let (session, _) = bridge.open(&user, &[]);

    let (signed_out, _) = bridge.prompt(&session, "signed out");
    let (unreachable, unreachable_seen) = bridge.prompt(&session, "unreachable");
    let (overloaded, _) = bridge.prompt(&session, "overloaded");

    let signed_out = signed_out.unwrap_err();
    assert_eq!(signed_out["message"], refused);
    assert_eq!(signed_out["data"]["code"], "unauthorized");
    // Any other status, or none, is the provider's service failing: the session goes on.
    assert_eq!(unreachable.unwrap()["stopReason"], "end_turn");
    assert_eq!(failures(&unreachable_seen)[0].1, "service");
    assert_eq!(overloaded.unwrap()["stopReason"], "end_turn");
}

/// A turn that Codex refuses for its login: another Codex refreshed it first.
fn refused(steps: Value, once: bool) -> Value {
    json!({"when": "hello", "once": once, "do": steps, "error": {
        "message": "Your access token could not be refreshed", "codexErrorInfo": "unauthorized"}})
}

#[test]
fn a_turn_refused_because_another_codex_refreshed_the_login_is_answered() {
    for late in [false, true] {
        let user = User::with_fake_codex();
        user.codex_script(json!({"answer_late": late, "turns": [
            refused(json!([]), true),
            {"when": "hello", "do": [{"say": "Hello!"}]}]}));
        let mut bridge = Bridge::start(&user);
        let (session, _) = bridge.open(&user, &[]);

        let (answer, seen) = bridge.prompt(&session, "hello");

        assert_eq!(answer.unwrap()["stopReason"], "end_turn");
        assert!(failures(&seen).is_empty(), "{seen:?}");
        let said: Vec<Value> = updates(&seen)
            .into_iter()
            .filter(|u| u["sessionUpdate"] == "agent_message_chunk")
            .map(|u| u["content"]["text"].clone())
            .collect();
        assert_eq!(said, ["Hello!"]);
        let asked = sent(&user, "turn/start");
        assert_eq!(asked.len(), 2);
        assert_eq!(asked[0]["params"], asked[1]["params"]);
        // The session goes on.
        bridge.prompt(&session, "and then").0.unwrap();
    }
}

#[test]
fn a_turn_refused_twice_says_the_login_is_gone() {
    let user = User::with_fake_codex();
    user.codex_script(json!({"turns": [refused(json!([]), false)]}));
    let mut bridge = Bridge::start(&user);
    let (session, _) = bridge.open(&user, &[]);

    let (answer, _) = bridge.prompt(&session, "hello");

    assert_eq!(answer.unwrap_err()["data"]["code"], "unauthorized");
    assert_eq!(sent(&user, "turn/start").len(), 2, "tried once more");
}

#[test]
fn a_refused_turn_that_already_did_something_is_not_tried_again() {
    let call = json!({"id": "call-1", "tool": "report", "arguments": {}, "result": []});
    for step in [
        json!({"say": "I start."}),
        json!({"think": "a plan"}),
        json!({"tool": call}),
    ] {
        let user = User::with_fake_codex();
        user.codex_script(json!({"turns": [refused(json!([step]), true)]}));
        let mut bridge = Bridge::start(&user);
        let (session, _) = bridge.open(&user, &[]);

        let (answer, _) = bridge.prompt(&session, "hello");

        assert_eq!(answer.unwrap_err()["data"]["code"], "unauthorized");
        assert_eq!(sent(&user, "turn/start").len(), 1, "{step}");
    }
}

#[test]
fn a_refused_turn_cancelled_before_it_is_tried_again_ends_cancelled() {
    let user = User::with_fake_codex();
    user.codex_script(json!({"turns": [refused(json!([]), true)]}));
    let mut bridge = Bridge::start(&user);
    let (session, _) = bridge.open(&user, &[]);
    let id = bridge.prompt_later(&session, "hello");
    // Refused at once; asked again two seconds later.
    std::thread::sleep(Duration::from_millis(700));

    bridge.send(json!({"jsonrpc": "2.0", "method": "session/cancel",
        "params": {"sessionId": session}}));

    assert_eq!(bridge.answer_to(id)["result"]["stopReason"], "cancelled");
    assert_eq!(sent(&user, "turn/start").len(), 1);
    // The session goes on.
    bridge.prompt(&session, "and then").0.unwrap();
}

#[test]
fn a_death_of_codex_ends_the_bridge_with_its_exit_code() {
    let user = User::with_fake_codex();
    user.codex_script(json!({"turns": [{"when": "die", "do": [{"say": "Bye"}, {"die": 3}]}]}));
    let mut bridge = Bridge::start(&user);
    let (session, _) = bridge.open(&user, &[]);
    bridge.prompt_later(&session, "die now");

    let status = bridge.child.wait().unwrap();

    assert_eq!(status.code(), Some(3));
}

#[test]
fn listing_the_mcp_resources_without_a_server_is_bare_and_shown_by_its_own_name() {
    let user = User::with_fake_codex();
    let listed = json!([{"type": "text", "text": "{\"resources\": []}"}]);
    user.codex_script(json!({"turns": [
        {"when": "resources", "do": [
            {"tool": {"id": "r-1", "server": "codex", "tool": "list_mcp_resources",
                "arguments": {}, "result": listed}},
            {"tool": {"id": "r-2", "server": "codex", "tool": "list_mcp_resource_templates",
                "arguments": {}, "result": listed}},
            {"tool": {"id": "r-3", "server": "flottille", "tool": "read_mcp_resource",
                "arguments": {"server": "flottille", "uri": "x"}, "error": "no resource"}},
            {"say": "none"}]},
        {"when": "other", "do": [
            {"tool": {"id": "r-4", "server": "codex", "tool": "run", "arguments": {},
                "result": listed}},
            {"hang": true}]},
    ]}));
    let mut bridge = Bridge::start(&user);
    let (session, _) = bridge.open(&user, &["mcp__flottille__report"]);

    let (answer, seen) = bridge.prompt(&session, "resources");

    assert_eq!(answer.unwrap()["stopReason"], "end_turn");
    let titles: Vec<Value> = updates(&seen)
        .into_iter()
        .filter(|u| u["sessionUpdate"] == "tool_call")
        .map(|u| u["title"].clone())
        .collect();
    assert_eq!(
        titles,
        [
            "list_mcp_resources",
            "list_mcp_resource_templates",
            "read_mcp_resource"
        ]
    );
    // Codex's own server name is taken for those two lists only.
    let (other, _) = bridge.prompt(&session, "other");
    let other = other.unwrap_err()["message"].as_str().unwrap().to_owned();
    assert!(other.contains("a tool of the MCP server codex"), "{other}");
}

#[test]
fn an_item_that_only_arrives_completed_is_watched_too() {
    let user = User::with_fake_codex();
    user.codex_script(json!({"turns": [{"when": "quiet", "do": [
        {"completed": {"type": "commandExecution", "id": "c-1", "command": "ls",
            "status": "completed"}},
        {"say": "done"}]}]}));
    let mut bridge = Bridge::start(&user);
    let (session, _) = bridge.open(&user, &[]);

    let (answer, _) = bridge.prompt(&session, "quiet");

    let message = answer.unwrap_err()["message"].as_str().unwrap().to_owned();
    assert!(
        message.contains("Codex started its own commandExecution"),
        "{message}"
    );
}

#[test]
fn an_item_outside_a_prompt_interrupts_codex_and_fails_the_agent() {
    let user = User::with_fake_codex();
    user.codex_script(
        json!({"turns": [{"when": "first", "do": [{"say": "ok"}], "then": [
        {"wait": 100},
        {"item": {"type": "commandExecution", "id": "c-1", "command": "ls"}},
        {"hang": true}]}]}),
    );
    let mut bridge = Bridge::start(&user);
    let (session, _) = bridge.open(&user, &[]);
    assert_eq!(
        bridge.prompt(&session, "first").0.unwrap()["stopReason"],
        "end_turn"
    );

    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while sent(&user, "turn/interrupt").is_empty() {
        assert!(std::time::Instant::now() < deadline, "no interrupt");
        std::thread::sleep(Duration::from_millis(20));
    }

    let interrupt = &sent(&user, "turn/interrupt")[0]["params"];
    assert_eq!(interrupt["threadId"], session.as_str());
    assert!(
        interrupt["turnId"].as_str().unwrap().starts_with("own-"),
        "{interrupt}"
    );
    // Its next prompt fails at once, and so does the session once resumed elsewhere.
    let (next, _) = bridge.prompt(&session, "second");
    let next = next.unwrap_err()["message"].as_str().unwrap().to_owned();
    assert!(
        next.contains("Codex started its own commandExecution"),
        "{next}"
    );
    assert_eq!(sent(&user, "turn/start").len(), 1);
    assert_eq!(bridge.close(), Some(0));
    let mut again = Bridge::start(&user);
    let mut params = new_session(&user, &[]);
    params["sessionId"] = session.clone().into();
    let (resumed, _) = again.request("session/resume", params);
    let resumed = resumed.unwrap_err()["message"].as_str().unwrap().to_owned();
    assert!(
        resumed.contains("Codex started its own commandExecution"),
        "{resumed}"
    );
}

#[test]
fn a_completion_before_the_turn_start_answer_ends_the_prompt() {
    let user = User::with_fake_codex();
    user.codex_script(json!({"answer_late": true,
        "turns": [{"when": "hello", "do": [{"say": "Hello!"}]}]}));
    let mut bridge = Bridge::start(&user);
    let (session, _) = bridge.open(&user, &[]);

    let (first, seen) = bridge.prompt(&session, "hello");
    let (second, _) = bridge.prompt(&session, "hello again");

    assert_eq!(first.unwrap()["stopReason"], "end_turn");
    assert!(
        updates(&seen)
            .iter()
            .any(|u| u["content"]["text"] == "Hello!")
    );
    assert_eq!(second.unwrap()["stopReason"], "end_turn");
}

#[test]
fn a_model_without_efforts_gets_its_turns_without_one() {
    let user = User::with_fake_codex();
    user.codex_script(json!({"models": [
        {"id": "gpt-plain", "model": "gpt-plain", "displayName": "GPT Plain", "description": "",
            "hidden": false, "isDefault": true, "supportedReasoningEfforts": []}]}));
    let mut bridge = Bridge::start(&user);
    let (session, opened) = bridge.open(&user, &[]);
    assert_eq!(current(&opened, "model"), "gpt-plain");

    bridge.prompt(&session, "hello").0.unwrap();

    let turn = &sent(&user, "turn/start")[0]["params"];
    assert_eq!(turn["model"], "gpt-plain");
    assert!(turn.get("effort").is_none(), "{turn}");
}

#[test]
fn an_effort_flottille_does_not_know_is_not_offered() {
    let user = User::with_fake_codex();
    user.codex_script(json!({"models": [
        {"id": "gpt-long", "model": "gpt-long", "displayName": "GPT Long", "description": "",
            "hidden": false, "isDefault": true, "defaultReasoningEffort": "persistent",
            "supportedReasoningEfforts": [
                {"reasoningEffort": "low", "description": ""},
                {"reasoningEffort": "high", "description": ""},
                {"reasoningEffort": "ultra", "description": ""},
                {"reasoningEffort": "persistent", "description": ""},
                {"reasoningEffort": "invented", "description": ""}]}]}));
    let mut bridge = Bridge::start(&user);
    let (session, opened) = bridge.open(&user, &[]);

    assert_eq!(
        offered(&opened, "effort").unwrap(),
        ["low", "high", "ultra"]
    );
    // The model's own default is not offered either: the middle of those that are.
    assert_eq!(current(&opened, "effort"), "high");
    for effort in ["persistent", "invented"] {
        let (set, _) = bridge.request(
            "session/set_config_option",
            json!({"sessionId": session, "configId": "effort", "value": effort}),
        );
        assert!(set.is_err(), "{effort}");
    }
    bridge.prompt(&session, "hello").0.unwrap();
    assert_eq!(sent(&user, "turn/start")[0]["params"]["effort"], "high");
}

#[test]
fn a_question_codex_asks_without_waiting_reaches_the_conversation_and_holds_nothing() {
    // `request_user_input_async`: Codex answers the model `{"accepted":true}` at once and only
    // reports the question as a reply of its own, never streamed.
    let question = json!({"type": "agentMessage", "id": "call-q", "phase": "final_answer",
        "text": "Which branch?\n- main\n- dev", "delivery": "async",
        "questions": [{"title": "Which branch?", "options": ["main", "dev"]}]});
    let user = User::with_fake_codex();
    user.codex_script(json!({"turns": [{"when": "ask", "do": [
        {"item": question}, {"completed": question}, {"say": "Asked."}]}]}));
    let mut bridge = Bridge::start(&user);
    let (session, _) = bridge.open(&user, &[]);

    let (answer, seen) = bridge.prompt(&session, "ask");

    assert_eq!(answer.unwrap()["stopReason"], "end_turn");
    let said: Vec<Value> = updates(&seen)
        .into_iter()
        .filter(|u| u["sessionUpdate"] == "agent_message_chunk")
        .map(|u| u["content"]["text"].clone())
        .collect();
    assert_eq!(
        said,
        [json!("Which branch?\n- main\n- dev"), json!("Asked.")]
    );
    assert!(sent(&user, "turn/interrupt").is_empty());
}

#[test]
fn a_prompt_says_the_context_in_use_while_the_turn_runs_at_most_once_a_second() {
    let user = User::with_fake_codex();
    user.codex_script(json!({"turns": [{"when": "hello", "do": [
        {"context": 45000}, {"say": "First."}, {"context": 47000}, {"say": "Second."},
    ]}]}));
    let mut bridge = Bridge::start(&user);
    let (session, _) = bridge.open(&user, &[]);

    let (answer, seen) = bridge.prompt(&session, "hello there");

    answer.unwrap();
    let updates = updates(&seen);
    let kinds: Vec<&str> = updates
        .iter()
        .map(|u| u["sessionUpdate"].as_str().unwrap())
        .collect();
    // The first report comes before the first answer; the second, a moment later, is held back
    // for the turn's end, which says the last.
    assert_eq!(
        kinds,
        [
            "usage_update",
            "agent_message_chunk",
            "agent_message_chunk",
            "usage_update"
        ]
    );
    assert_eq!(
        updates[0],
        json!({"sessionUpdate": "usage_update", "used": 45000, "size": 272000})
    );
    assert_eq!(updates[3]["used"], 1300);
}

/// The requests the model got: each its model and the tools it was offered.
fn requests(user: &User) -> Vec<(String, Vec<String>)> {
    user.codex_received()
        .into_iter()
        .filter_map(|e| e.get("request").cloned())
        .map(|r| {
            let tools = serde_json::from_value(r["tools"].clone()).unwrap();
            (r["model"].as_str().unwrap().to_owned(), tools)
        })
        .collect()
}

/// Flottille's tools given to the session, and the three Codex adds for any MCP server.
const BARE_TOOLS: [&str; 5] = [
    "mcp__flottille__fs_read",
    "mcp__flottille__report",
    "list_mcp_resources",
    "list_mcp_resource_templates",
    "read_mcp_resource",
];

/// How often `codex debug models` was asked for the server's catalogue.
fn catalogue_reads(user: &User) -> usize {
    user.codex_received()
        .iter()
        .filter(|e| e["debug"]["argv"] == json!(["debug", "models"]))
        .count()
}

/// The models of the catalogue Codex runs on.
fn catalogue(user: &User) -> Vec<String> {
    let file = user.path("data/flottille/agents/codex/models.json");
    let read: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let models = read["models"].as_array().unwrap();
    models
        .iter()
        .map(|m| m["slug"].as_str().unwrap().to_owned())
        .collect()
}

/// A catalogue of that one model, as OpenAI's server gives it, with tools of Codex's own.
fn served(model: &str) -> Value {
    json!({"models": [{"slug": model, "visibility": "list", "tool_mode": "code_mode_only",
        "apply_patch_tool_type": "freeform", "supports_search_tool": true,
        "experimental_supported_tools": ["clock", "send_message_to_user_async"]}]})
}

/// The catalogue was last read a day ago.
fn a_day_later(user: &User) {
    let file = user.path("data/flottille/agents/codex/models-read.json");
    let mut stamp: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    stamp["at"] = (stamp["at"].as_u64().unwrap() - 24 * 60 * 60).into();
    std::fs::write(file, stamp.to_string()).unwrap();
}

fn open_and_close(user: &User) {
    let mut bridge = Bridge::start(user);
    bridge.open(user, &["mcp__flottille__report"]);
    assert_eq!(bridge.close(), Some(0));
}

#[test]
fn a_codex_request_holds_only_flottilles_tools() {
    let user = User::with_fake_codex();
    let mut bridge = Bridge::start(&user);
    let (session, opened) = bridge.open(&user, &BARE_TOOLS[..2]);
    let models = offered(&opened, "model").unwrap();
    assert!(models.len() > 1, "{models:?}");

    for model in &models {
        let option = json!({"sessionId": session, "configId": "model", "value": model});
        bridge
            .request("session/set_config_option", option)
            .0
            .unwrap();
        bridge.prompt(&session, "hello").0.unwrap();
    }

    let requests = requests(&user);
    assert_eq!(requests.len(), models.len());
    for ((asked, tools), model) in requests.iter().zip(&models) {
        assert_eq!(asked, model);
        assert_eq!(tools, &BARE_TOOLS, "{model}");
    }
}

#[test]
fn a_resumed_codex_session_keeps_the_edited_catalogue() {
    let user = User::with_fake_codex();
    let mut first = Bridge::start(&user);
    let (session, _) = first.open(&user, &BARE_TOOLS[..2]);
    first.prompt(&session, "hello").0.unwrap();
    assert_eq!(first.close(), Some(0));

    let mut second = Bridge::start(&user);
    let mut params = new_session(&user, &BARE_TOOLS[..2]);
    params["sessionId"] = session.clone().into();
    second.request("session/resume", params).0.unwrap();
    second.prompt(&session, "hello").0.unwrap();

    let requests = requests(&user);
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].1, BARE_TOOLS);
    assert_eq!(requests[0], requests[1]);
}

#[test]
fn a_switch_codex_does_not_know_does_not_stop_it() {
    let user = User::with_fake_codex();
    user.write_providers("[claude]\nenabled = false\n[codex]\nenabled = true\n");
    let warned = || {
        let output = user.command(&["doctor", "--json"]).output().unwrap();
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        let warnings = report["warnings"].as_array().unwrap().clone();
        warnings
            .iter()
            .filter_map(Value::as_str)
            .find(|w| w.starts_with("Codex ignores"))
            .map(str::to_owned)
    };
    user.codex_script(json!({"unknown": ["features.goals"]}));

    let mut bridge = Bridge::start(&user);
    let (session, _) = bridge.open(&user, &BARE_TOOLS[..2]);
    bridge.prompt(&session, "hello").0.unwrap();
    assert_eq!(bridge.close(), Some(0));

    // Named, and nothing else is.
    let warning = warned().expect("doctor names the switch");
    assert!(warning.ends_with(": features.goals"), "{warning}");

    // A Codex that knows them all takes the warning away.
    user.codex_script(json!({}));
    open_and_close(&user);
    assert_eq!(warned(), None);
}

#[test]
fn a_catalogue_refresh_that_fails_keeps_the_last_one() {
    let user = User::with_fake_codex();
    user.codex_script(json!({"catalogue": served("gpt-served")}));
    open_and_close(&user);
    assert_eq!(catalogue(&user), ["gpt-served"]);

    // `codex debug models` fails.
    a_day_later(&user);
    user.codex_script(json!({"catalogue": "broken"}));
    open_and_close(&user);
    assert_eq!(catalogue_reads(&user), 2);
    assert_eq!(catalogue(&user), ["gpt-served"]);

    // The server is not reached: Codex says nothing of it and gives the catalogue it ships.
    a_day_later(&user);
    user.codex_script(json!({}));
    open_and_close(&user);
    assert_eq!(catalogue_reads(&user), 3);
    assert_eq!(catalogue(&user), ["gpt-served"]);
}

#[test]
fn a_catalogue_is_read_again_when_codex_changes_and_regularly() {
    let user = User::with_fake_codex();
    user.codex_script(json!({"catalogue": served("gpt-one")}));
    open_and_close(&user);
    user.codex_script(json!({"catalogue": served("gpt-two")}));
    open_and_close(&user);
    assert_eq!(catalogue_reads(&user), 1, "the copy is recent");
    assert_eq!(catalogue(&user), ["gpt-one"]);

    a_day_later(&user);
    open_and_close(&user);
    assert_eq!(catalogue(&user), ["gpt-two"]);

    user.codex_script(json!({"catalogue": served("gpt-three")}));
    user.codex_of_version("0.162.1");
    open_and_close(&user);
    assert_eq!(catalogue(&user), ["gpt-three"]);

    // It is asked for apart from the agents' folder, whose catalogue is the edited copy.
    let apart = user.path("data/flottille/agents/codex/catalogue");
    for entry in user.codex_received() {
        if let Some(debug) = entry.get("debug") {
            assert_eq!(debug["codex_home"], apart.to_str().unwrap());
        }
    }
}

#[test]
fn a_codex_whose_catalogue_was_never_read_opens_no_session() {
    let user = User::with_fake_codex();
    user.codex_script(json!({"catalogue": "broken"}));
    let mut bridge = Bridge::start(&user);

    let (refused, _) = bridge.request(
        "session/new",
        new_session(&user, &["mcp__flottille__report"]),
    );

    let why = refused.unwrap_err()["message"].as_str().unwrap().to_owned();
    assert!(why.contains("cannot read Codex's model catalogue"), "{why}");
    assert!(starts(&user).is_empty());
}

/// The answer to a session opened by a bridge of its own.
fn opened(user: &User) -> Result<Value, Value> {
    let mut bridge = Bridge::start(user);
    bridge
        .request(
            "session/new",
            new_session(user, &["mcp__flottille__report"]),
        )
        .0
}

#[test]
fn a_catalogue_read_signed_out_is_read_again_once_a_login_appears_or_changes() {
    let user = User::with_fake_codex();
    let login = user.path("data/flottille/agents/codex/codex/auth.json");
    open_and_close(&user);
    assert!(catalogue(&user).contains(&"gpt-fake".to_owned()));

    // Signed in: the server's catalogue is there to be read. The login is never opened, only
    // looked at: this one cannot be.
    user.codex_script(json!({"catalogue": served("gpt-first-account")}));
    std::fs::write(&login, "invented").unwrap();
    std::fs::set_permissions(&login, std::os::unix::fs::PermissionsExt::from_mode(0o000)).unwrap();
    open_and_close(&user);
    assert_eq!(catalogue(&user), ["gpt-first-account"]);
    open_and_close(&user);
    assert_eq!(catalogue_reads(&user), 2, "the login is the same");

    // Another account.
    user.codex_script(json!({"catalogue": served("gpt-second-account")}));
    std::fs::remove_file(&login).unwrap();
    std::fs::write(&login, "invented too").unwrap();
    open_and_close(&user);
    assert_eq!(catalogue(&user), ["gpt-second-account"]);
}

#[test]
fn a_session_is_refused_when_codex_ignores_its_catalogue_or_does_not_name_what_it_ignores() {
    for (unknown, said) in [
        (json!(["model_catalog_json"]), "model_catalog_json"),
        (
            json!([
                "features.goals",
                "features.apps",
                "features.hooks",
                "features.memories",
                "model_catalog_json"
            ]),
            "and 2 more it does not name",
        ),
    ] {
        let user = User::with_fake_codex();
        user.codex_script(json!({"unknown": unknown}));

        let why = opened(&user).unwrap_err()["message"]
            .as_str()
            .unwrap()
            .to_owned();

        assert!(why.contains(said), "{why}");
        assert!(why.contains("its sessions are refused"), "{why}");
        assert!(sent(&user, "thread/start").is_empty());
    }
}

#[test]
fn two_sessions_opened_at_once_read_the_catalogue_once() {
    let user = User::with_fake_codex();
    user.codex_script(json!({"catalogue": served("gpt-served"), "catalogue_ms": 500}));

    std::thread::scope(|scope| {
        let both = [(); 2].map(|()| scope.spawn(|| opened(&user)));
        for session in both {
            session.join().unwrap().unwrap();
        }
    });

    assert_eq!(starts(&user).len(), 2);
    assert_eq!(catalogue_reads(&user), 1);
}

#[test]
fn a_bridge_stopped_while_it_reads_the_catalogue_ends_at_once() {
    let user = User::with_fake_codex();
    user.codex_script(json!({"catalogue_ms": 8000}));
    let mut bridge = Bridge::start(&user);
    bridge.send(json!({"jsonrpc": "2.0", "id": 99, "method": "session/new",
        "params": new_session(&user, &["mcp__flottille__report"])}));
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while catalogue_reads(&user) == 0 {
        assert!(std::time::Instant::now() < deadline, "no catalogue read");
        std::thread::sleep(Duration::from_millis(20));
    }

    let stopped = std::time::Instant::now();
    // SAFETY: a signal to the test's own child, not waited for yet.
    unsafe { libc::kill(bridge.child.id() as i32, libc::SIGTERM) };

    assert_eq!(bridge.child.wait().unwrap().code(), Some(0));
    assert!(stopped.elapsed() < Duration::from_secs(3));
    assert!(starts(&user).is_empty());
}

/// The process of the last `codex debug models` that asked the server.
fn asking(user: &User) -> u64 {
    user.codex_received()
        .iter()
        .rfind(|e| e["debug"]["argv"] == json!(["debug", "models"]))
        .and_then(|e| e["pid"].as_u64())
        .expect("no catalogue read")
}

/// Whether that process still runs: one that ended may wait for whoever takes it.
fn runs(pid: u64) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        let state = stat.rsplit_once(')').unwrap().1.trim_start();
        !state.starts_with(['Z', 'X'])
    })
}

fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(std::time::Instant::now() < deadline, "{what} never came");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_login_server_that_answers_late_never_signs_codex_out() {
    let user = User::with_fake_codex().with_env("FLOTTILLE_TEST_CODEX_READING_MS", "1500");
    open_and_close(&user);
    // The user's login, invented, and Flottille's link to it.
    let login = user.path("shared-login.json");
    std::fs::write(&login, "the login the server voids").unwrap();
    let link = user.path("data/flottille/agents/codex/codex/auth.json");
    std::os::unix::fs::symlink(&login, link).unwrap();
    user.codex_script(json!({"catalogue_ms": 6000, "refresh": "the new login"}));

    // The reading is given up: the session opens, and ends, before the server answers.
    open_and_close(&user);
    let asked = asking(&user);
    let read = || std::fs::read_to_string(&login).unwrap();
    assert_eq!(read(), "the login the server voids");
    assert!(runs(asked), "it was ended while it refreshed the login");
    // One at a time: another session asks nothing of the server meanwhile.
    a_day_later(&user);
    open_and_close(&user);
    assert_eq!(catalogue_reads(&user), 2);

    eventually("the new login", || read() == "the new login");
    eventually("the end of that codex", || !runs(asked));
    // Signed in with it, the next session reads the server's catalogue.
    user.codex_script(json!({"catalogue": served("gpt-served")}));
    open_and_close(&user);
    assert_eq!(catalogue(&user), ["gpt-served"]);
}

/// A bridge ended while its `codex debug models` waits for a server that never answers, under a
/// daemon: the process it leaves.
fn left_asking(user: &User) -> u64 {
    user.codex_script(json!({"catalogue_ms": 120_000}));
    user.call("agent.list", Value::Null).unwrap();
    let mut bridge = Bridge::start(user);
    bridge.send(json!({"jsonrpc": "2.0", "id": 99, "method": "session/new",
        "params": new_session(user, &["mcp__flottille__report"])}));
    eventually("a catalogue read", || catalogue_reads(user) == 1);
    let asked = asking(user);
    drop(bridge);
    assert!(runs(asked));
    asked
}

#[test]
fn a_codex_left_refreshing_the_login_is_ended_past_its_time() {
    let user = User::with_fake_codex().with_env("FLOTTILLE_TEST_CODEX_LEFT_MS", "3000");
    let asked = left_asking(&user);

    eventually("its end", || !runs(asked));
}

#[test]
fn a_codex_left_refreshing_the_login_is_gone_when_the_daemon_stops() {
    let user = User::with_fake_codex();
    let asked = left_asking(&user);

    assert!(user.run(&["daemon", "stop"]).status.success());

    eventually("its end", || !runs(asked));
}

#[test]
fn a_session_of_one_question_reads_no_limits() {
    for (one_question, reads) in [(true, 0), (false, 1)] {
        let user = User::with_fake_codex();
        let mut bridge = Bridge::start(&user);
        let mut params = new_session(&user, &[]);
        params["_meta"]["flottille"] = json!({"one_question": one_question});
        let (opened, _) = bridge.request("session/new", params);
        let session = opened.unwrap()["sessionId"].as_str().unwrap().to_owned();
        bridge.prompt(&session, "allow it?").0.unwrap();

        assert_eq!(sent(&user, "account/rateLimits/read").len(), reads);
    }
}
