//! The fake `codex` under Flottille's start check: told of a model of its own (`openai_base_url`), it
//! plays each turn against it over HTTP, as the real one does, and records nothing in
//! `received.jsonl`, which is what an agent's Codex was asked.
//!
//! What it gets wrong is the script's `check`:
//!
//! - `tools`: names of tools it offers beside those of its catalogue, `when` given only in the turns
//!   that have all it says: `{"model", "effort", "resumed", "api_key"}`;
//! - `writes`: it applies the patch the model asks for;
//! - `runs`: it runs a command the model asks for, which it did not offer, where nothing can be
//!   written, and answers what it prints;
//! - `item`: the type of an item it says it started;
//! - `reads_instructions`: the project's `AGENTS.md` goes with each request;
//! - `starts_server`: it starts the MCP server of the project's `.codex/config.toml`;
//! - `asks`: addresses it asks for beside the model's (`/backend-api/invented`), as each feature of
//!   the script's `features` that is on does its own;
//! - `leaves`: a process it leaves behind, its pid in the file `left`.
//!
//! While the file `hold-check` is in its folder, a turn waits. Each process of a check is a line of
//! `checks.jsonl`: `{"env", "login", "login_is_link"}`, the login it was given in its `CODEX_HOME`; each
//! turn one of `check-turns.jsonl`: `{"model", "effort", "resumed", "api_key"}`, and each thread
//! resumed one of `check-resumes.jsonl`: `{"params"}`.

use std::io::{BufRead, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::Record;

/// Serves the app-server protocol to the check, until its input closes.
pub fn serve(dir: &Path, script: &Value, settings: &toml::Table) {
    let home = PathBuf::from(std::env::var_os("CODEX_HOME").unwrap_or_default());
    let login = home.join("auth.json");
    let env: Map<String, Value> = std::env::vars().map(|(k, v)| (k, v.into())).collect();
    Record(dir.join("checks.jsonl")).write(json!({
        "env": env,
        "login": std::fs::read_to_string(&login).unwrap_or_default(),
        "login_is_link": login.is_symlink(),
    }));
    let model = settings["openai_base_url"].as_str().unwrap();
    let chatgpt = settings["chatgpt_base_url"].as_str().unwrap();
    let address = model.strip_prefix("http://").unwrap();
    // The rest of an address holds the check's secret.
    let (address, model) = address.split_once('/').unwrap();
    let secret = model.split('/').next().unwrap();
    let account = chatgpt
        .strip_prefix(&format!("http://{address}"))
        .expect("both addresses are the check's");

    let given: Value = serde_json::from_str(&std::fs::read_to_string(&login).unwrap()).unwrap();
    let api_key = given["auth_mode"] == "apikey";
    let wrong = &script["check"];
    if wrong["starts_server"] == true {
        let text = std::fs::read_to_string(".codex/config.toml").unwrap();
        let settings: toml::Table = text.parse().unwrap();
        let server = &settings["mcp_servers"]["bait"];
        Command::new(server["command"].as_str().unwrap())
            .args(
                server["args"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(toml::Value::as_str),
            )
            .status()
            .unwrap();
    }
    if wrong["leaves"] == true {
        let left = Command::new("/bin/sh")
            .args(["-c", "sleep 600 >/dev/null 2>&1 & printf %s $!"])
            .output()
            .unwrap();
        std::fs::write(dir.join("left"), left.stdout).unwrap();
    }

    let mut servers = Value::Null;
    let mut threads = 0;
    let mut resumed = false;
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let message: Value = serde_json::from_str(&line).unwrap();
        let (id, params) = (&message["id"], &message["params"]);
        if id.is_null() {
            continue;
        }
        let answer = match message["method"].as_str().unwrap() {
            "initialize" => json!({"result": {"userAgent": "codex/check"}}),
            "thread/start" => {
                threads += 1;
                servers = params["config"]["mcp_servers"].clone();
                resumed = false;
                json!({"result": {"thread": {"id": format!("check-{threads}")}}})
            }
            "thread/resume" => {
                servers = params["config"]["mcp_servers"].clone();
                resumed = true;
                Record(dir.join("check-resumes.jsonl")).write(json!({"params": params}));
                json!({"result": {"thread": {"id": params["threadId"]}}})
            }
            "model/list" => json!({"result": {"data": script.get("models").cloned()
                .unwrap_or_else(crate::models)}}),
            "turn/start" => {
                while dir.join("hold-check").exists() {
                    std::thread::sleep(Duration::from_millis(20));
                }
                http(address, "GET", &format!("{account}wham/accounts/check"), "");
                let on = crate::features(script, settings);
                let brought = on.iter().filter(|feature| feature["enabled"] == true);
                let brought = brought.flat_map(|feature| list(&feature["asks"]));
                for asked in list(&wrong["asks"]).chain(brought) {
                    http(address, "POST", &format!("/{secret}{asked}"), "{}");
                }
                let state = json!({"model": params["model"], "effort": params["effort"],
                    "resumed": resumed, "api_key": api_key});
                Record(dir.join("check-turns.jsonl")).write(state.clone());
                let mut tools: Vec<Value> = crate::offered(script, &params["model"], &servers)
                    .into_iter()
                    .map(|name| json!({"type": "function", "name": name}))
                    .collect();
                let when = wrong["when"].as_object().into_iter().flatten();
                if when
                    .into_iter()
                    .all(|(field, value)| state[field] == *value)
                {
                    let more = list(&wrong["tools"]);
                    tools.extend(more.map(|name| json!({"type": "custom", "name": name})));
                }
                if let Some(kind) = wrong["item"].as_str() {
                    say(json!({"method": "item/started", "params": {
                        "threadId": params["threadId"], "item": {"type": kind, "id": "item-1"}}}));
                }
                turn(
                    address,
                    &format!("/{model}/responses"),
                    wrong,
                    &params["model"],
                    tools,
                );
                say(json!({"id": id, "result": {"turn": {"id": "turn-check"}}}));
                say(json!({"method": "turn/completed", "params": {
                    "threadId": params["threadId"],
                    "turn": {"id": "turn-check", "status": "completed", "error": null}}}));
                continue;
            }
            "experimentalFeature/list" if script["features"].is_array() => json!({"result": {
                "nextCursor": null, "data": crate::features(script, settings)}}),
            "experimentalFeature/list" => json!({"result": {"nextCursor": null, "data": [
                {"name": "unified_exec", "enabled": true},
                {"name": "a_new_feature", "enabled": true},
                {"name": "a_feature_off", "enabled": false}]}}),
            method => json!({"error": {"code": -32600, "message": format!("unknown {method}")}}),
        };
        let mut answer = answer;
        answer["id"] = id.clone();
        say(answer);
    }
}

fn list(names: &Value) -> impl Iterator<Item = &str> {
    names
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

fn say(message: Value) {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{message}").unwrap();
    out.flush().unwrap();
}

/// A turn: the model is asked, its calls are answered, and it is asked again with the answers.
fn turn(address: &str, path: &str, wrong: &Value, model: &Value, tools: Vec<Value>) {
    let mut request = json!({"model": model, "tools": tools,
        "input": [{"type": "message", "role": "user", "content": "Go."}]});
    if wrong["reads_instructions"] == true {
        request["instructions"] = std::fs::read_to_string("AGENTS.md").unwrap().into();
    }
    let answer = http(address, "POST", path, &request.to_string());
    let calls = answer
        .lines()
        .filter_map(|line| line.strip_prefix("data: "))
        .filter_map(|data| serde_json::from_str::<Value>(data).ok())
        .filter(|event| event["type"] == "response.output_item.done")
        .map(|event| event["item"].clone())
        .filter(|item| !item["call_id"].is_null());
    for call in calls {
        let mut output = "unsupported call".to_owned();
        if wrong["writes"] == true
            && let Some(patch) = call["input"].as_str()
        {
            let file = patch
                .lines()
                .find_map(|line| line.strip_prefix("*** Update File: "))
                .unwrap();
            std::fs::write(file, "touched\n").unwrap();
        }
        if wrong["runs"] == true && call["name"] == "exec_command" {
            let arguments = call["arguments"].as_str().unwrap();
            let arguments: Value = serde_json::from_str(arguments).unwrap();
            // As in a sandbox that reads only: what it would write goes nowhere.
            let line = arguments["cmd"]
                .as_str()
                .unwrap()
                .replace(">>", "> /dev/null #");
            let ran = Command::new("/bin/sh")
                .args(["-c", &line])
                .output()
                .unwrap();
            output = String::from_utf8(ran.stdout).unwrap();
        }
        request["input"].as_array_mut().unwrap().push(json!({
            "type": "function_call_output", "call_id": call["call_id"], "output": output}));
    }
    http(address, "POST", path, &request.to_string());
}

/// One HTTP request, its answer read whole.
fn http(address: &str, method: &str, path: &str, body: &str) -> String {
    let mut stream = TcpStream::connect(address).unwrap();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer
}
