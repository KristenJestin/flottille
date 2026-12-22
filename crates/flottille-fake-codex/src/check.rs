//! The fake `codex` under Flottille's start check: told of a model of its own (`openai_base_url`), it
//! plays each turn against it over HTTP, as the real one does, and records nothing in
//! `received.jsonl`, which is what an agent's Codex was asked.
//!
//! What it gets wrong is the script's `check`:
//!
//! - `tools`: names of tools it offers beside those of its catalogue;
//! - `writes`: it applies the patch the model asks for;
//! - `asks`: addresses it asks for beside the model's (`/backend-api/invented`).
//!
//! While the file `hold-check` is in its folder, a turn waits. Each check is a line of
//! `checks.jsonl`: `{"env", "login", "login_is_link"}`, the login it was given in its `CODEX_HOME`.

use std::io::{BufRead, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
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
    let (address, model) = address.split_once('/').unwrap();
    let account = chatgpt
        .strip_prefix(&format!("http://{address}"))
        .expect("both addresses are the check's");

    let mut servers = Value::Null;
    let mut threads = 0;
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
                json!({"result": {"thread": {"id": format!("check-{threads}")}}})
            }
            "turn/start" => {
                while dir.join("hold-check").exists() {
                    std::thread::sleep(Duration::from_millis(20));
                }
                http(address, "GET", &format!("{account}wham/accounts/check"), "");
                for asked in list(&script["check"]["asks"]) {
                    http(address, "POST", asked, "{}");
                }
                let tools = crate::offered(script, &params["model"], &servers);
                turn(
                    address,
                    &format!("/{model}/responses"),
                    script,
                    &params["model"],
                    tools,
                );
                say(json!({"id": id, "result": {"turn": {"id": "turn-check"}}}));
                say(json!({"method": "turn/completed", "params": {
                    "threadId": params["threadId"],
                    "turn": {"id": "turn-check", "status": "completed", "error": null}}}));
                continue;
            }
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
fn turn(address: &str, path: &str, script: &Value, model: &Value, tools: Vec<String>) {
    let mut offered: Vec<Value> = tools
        .into_iter()
        .map(|name| json!({"type": "function", "name": name}))
        .collect();
    offered.extend(
        list(&script["check"]["tools"]).map(|name| json!({"type": "custom", "name": name})),
    );
    let mut request = json!({"model": model, "tools": offered,
        "input": [{"type": "message", "role": "user", "content": "Go."}]});
    let answer = http(address, "POST", path, &request.to_string());
    let calls = answer
        .lines()
        .filter_map(|line| line.strip_prefix("data: "))
        .filter_map(|data| serde_json::from_str::<Value>(data).ok())
        .filter(|event| event["type"] == "response.output_item.done")
        .map(|event| event["item"].clone());
    for call in calls {
        if script["check"]["writes"] == true
            && let Some(patch) = call["input"].as_str()
        {
            let file = patch
                .lines()
                .find_map(|line| line.strip_prefix("*** Update File: "))
                .unwrap();
            std::fs::write(file, "touched\n").unwrap();
        }
        request["input"].as_array_mut().unwrap().push(
            json!({"type": "function_call_output", "call_id": call["call_id"],
                "output": "unsupported call"}),
        );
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
