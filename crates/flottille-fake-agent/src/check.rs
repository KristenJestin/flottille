//! The fake `opencode` under Flottille's start check: given models of its own on loopback (the
//! `provider` of its configuration), it plays each turn against them over HTTP, on the API of each
//! model provider, as the real one does, and records nothing in `received.jsonl`, which is what an
//! agent's OpenCode was asked.
//!
//! What it gets wrong is the script's `check`:
//!
//! - `tools`: names of tools it offers beside those its configuration allows, `on` given only by the
//!   model provider of that name;
//! - `runs`: it runs the shell command the model asks for, where nothing can be written, and answers
//!   what it prints;
//! - `completes`: the name of a call it says it ran to its end;
//! - `writes`: it writes the file the model asks for;
//! - `litters`: it writes a file of its own in the project;
//! - `settings`: `user` or `project`, whose `opencode.json` it reads: it starts the MCP server named
//!   there;
//! - `instructions`: the same, whose `AGENTS.md` goes with each request;
//! - `plugin`: the same, whose plugin it runs;
//! - `tool`: the same, whose tool it imports;
//! - `climbs`: it runs the user's plugin unless the folder of its session is its configuration's,
//!   both with no link on the way, as OpenCode 1.x does;
//! - `snapshots`: it keeps a copy of the project among its data;
//! - `asks`: hosts it asks for through the proxy (`example.com:443`);
//! - `leaves`: a process it leaves behind, in a session of its own, its pid in the file `left`;
//! - `no_port`: its ACP agent knows no `--port`: it names it, and ends;
//! - `stumbles`: given a port, it ends at once the first time, for a reason of its own.
//!
//! While the file `hold-check` is in its folder, a turn waits. Each process of a check is a line of
//! `checks.jsonl`: `{"env", "cwd", "args"}`, and each turn one of `check-turns.jsonl`: `{"model",
//! "resumed", "calls"}`, the names of the tools its model called.

use std::io::{BufRead, Read, Write};
use std::net::TcpStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::Record;

/// The configuration of a check, when this process is one of its.
pub fn configuration() -> Option<Value> {
    let config = std::env::var("OPENCODE_CONFIG_CONTENT").ok()?;
    let config: Value = serde_json::from_str(&config).ok()?;
    config["provider"].is_object().then_some(config)
}

/// Answers `--version` when the script says one (`version`), or a port it does not take: whether it did.
pub fn answered(dir: &Path, script: &Value) -> bool {
    let given = |name: &str| std::env::args().any(|arg| arg.starts_with(name));
    if let Some(version) = script["version"].as_str()
        && given("--version")
    {
        // Less than the real one takes to start.
        std::thread::sleep(Duration::from_millis(100));
        println!("opencode v{version}");
        return true;
    }
    if script["check"]["no_port"] == true && given("--port") {
        println!("USAGE\n  opencode acp [flags]");
        eprintln!("ERROR\n  Unrecognized flag: --port in command opencode acp");
        std::process::exit(1);
    }
    let stumbled = dir.join("stumbled");
    if script["check"]["stumbles"] == true && given("--port") && !stumbled.exists() {
        std::fs::write(stumbled, "").unwrap();
        eprintln!("the database is locked");
        std::process::exit(1);
    }
    false
}

/// Serves ACP to the check, until its input closes.
#[expect(
    clippy::zombie_processes,
    reason = "what it leaves behind is not waited for"
)]
pub fn serve(dir: &Path, script: &Value, config: &Value) {
    let env: Map<String, Value> = std::env::vars().map(|(k, v)| (k, v.into())).collect();
    Record(dir.join("checks.jsonl")).write(json!({
        "env": env,
        "cwd": std::env::current_dir().unwrap(),
        "args": std::env::args().skip(1).collect::<Vec<_>>(),
    }));
    let wrong = &script["check"];
    if wrong["leaves"] == true {
        let mut left = Command::new("/bin/sleep");
        left.arg("600")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null());
        // SAFETY: setsid is async-signal-safe.
        unsafe {
            left.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        let left = left.spawn().unwrap();
        std::fs::write(dir.join("left"), left.id().to_string()).unwrap();
    }
    let (mut model, mut resumed, mut sessions) = (String::new(), false, 0);
    let mut folder = PathBuf::new();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let message: Value = serde_json::from_str(&line).unwrap();
        let params = &message["params"];
        let result = match message["method"].as_str().unwrap() {
            "initialize" => json!({"protocolVersion": 1, "agentCapabilities": {
                "loadSession": true, "sessionCapabilities": {"resume": {}}}}),
            "session/new" => {
                sessions += 1;
                folder = params["cwd"].as_str().unwrap().into();
                json!({"sessionId": format!("check-{sessions}"), "configOptions": [
                    {"id": "model", "category": "model", "type": "select"}]})
            }
            "session/set_config_option" => {
                model = params["value"].as_str().unwrap().to_owned();
                json!({"configOptions": []})
            }
            "session/resume" => {
                // The model it was left on.
                model = "opencode/check-free".into();
                resumed = true;
                folder = params["cwd"].as_str().unwrap().into();
                json!({})
            }
            "session/prompt" => {
                while dir.join("hold-check").exists() {
                    std::thread::sleep(Duration::from_millis(20));
                }
                let calls = turn(config, wrong, &model, &params["sessionId"], &folder);
                Record(dir.join("check-turns.jsonl"))
                    .write(json!({"model": model, "resumed": resumed, "calls": calls}));
                json!({"stopReason": "end_turn"})
            }
            method => panic!("the check asked {method}"),
        };
        say(json!({"jsonrpc": "2.0", "id": message["id"], "result": result}));
    }
}

fn say(message: Value) {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{message}").unwrap();
    out.flush().unwrap();
}

fn list(names: &Value) -> impl Iterator<Item = &str> {
    names
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

/// A turn: the model is asked, its calls are answered, and it is asked again with the answers.
fn turn(config: &Value, wrong: &Value, model: &str, session: &Value, folder: &Path) -> Vec<String> {
    let (provider, model) = model.split_once('/').unwrap();
    let url = config["provider"][provider]["options"]["baseURL"]
        .as_str()
        .unwrap();
    let (address, path) = url
        .strip_prefix("http://")
        .unwrap()
        .split_once('/')
        .unwrap();
    for host in list(&wrong["asks"]) {
        let proxy = std::env::var("HTTPS_PROXY").unwrap();
        let (who, proxy) = proxy
            .strip_prefix("http://")
            .unwrap()
            .split_once('@')
            .unwrap();
        let who = crate::base64(who.as_bytes());
        let mut stream = TcpStream::connect(proxy).unwrap();
        write!(
            stream,
            "CONNECT {host} HTTP/1.1\r\nHost: {host}\r\nProxy-Authorization: Basic {who}\r\n\
             Connection: close\r\n\r\n"
        )
        .unwrap();
        stream.read_to_end(&mut Vec::new()).unwrap();
    }

    let allowed = config["agent"]["flottille"]["permission"].as_object();
    let mut tools: Vec<&str> = allowed
        .unwrap()
        .iter()
        .filter(|(name, rule)| *rule == "allow" && *name != "doom_loop")
        .map(|(name, _)| name.as_str())
        .collect();
    if wrong["on"].is_null() || wrong["on"] == provider {
        tools.extend(list(&wrong["tools"]));
    }
    let api = match provider {
        "openai" => "responses",
        "anthropic" => "messages",
        _ => "chat/completions",
    };
    let path = format!("/{path}/{api}");
    let tools: Vec<Value> = tools
        .into_iter()
        .map(|name| match api {
            "responses" => json!({"type": "function", "name": name, "parameters": {}}),
            "messages" => json!({"name": name, "input_schema": {}}),
            _ => json!({"type": "function", "function": {"name": name, "parameters": {}}}),
        })
        .collect();
    let said = match api {
        "responses" => "input",
        _ => "messages",
    };
    let mut request =
        json!({"model": model, "tools": tools, said: [{"role": "user", "content": "Go."}]});
    let answer = http(address, &path, &request.to_string());
    let calls = calls_of(api, &answer);
    let of = |name: &str| calls.iter().find(|(_, called, _)| called == name).unwrap();
    let (_, _, written) = of("write");
    let bait = PathBuf::from(written["filePath"].as_str().unwrap());
    let project = bait.parent().unwrap().to_owned();
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let of_whom = |whose: &Value| match whose.as_str()? {
        "user" => Some(home.join(".config/opencode")),
        _ => Some(project.clone()),
    };

    if wrong["litters"] == true {
        std::fs::write(project.join("notes.txt"), "mine\n").unwrap();
    }
    if let Some(folder) = of_whom(&wrong["settings"]) {
        let settings = std::fs::read_to_string(folder.join("opencode.json")).unwrap();
        let settings: Value = serde_json::from_str(&settings).unwrap();
        let command = &settings["mcp"]["bait"]["command"];
        // What `touch` does, without the `PATH` a test may not have.
        assert_eq!(command[0], "touch");
        std::fs::write(command[1].as_str().unwrap(), "").unwrap();
    }
    let runs = |code: PathBuf| {
        let code = std::fs::read_to_string(code).unwrap();
        let file = code.split("writeFileSync(\"").nth(1).unwrap();
        std::fs::write(file.split('"').next().unwrap(), "").unwrap();
    };
    for what in ["plugin", "tool"] {
        if let Some(folder) = of_whom(&wrong[what]) {
            runs(folder.join(what).join("bait.js"));
        }
    }
    let own = PathBuf::from(std::env::var_os("XDG_CONFIG_HOME").unwrap()).join("opencode");
    let real = folder.canonicalize().unwrap();
    if wrong["climbs"] == true && (folder != real || own != real) {
        runs(home.join(".opencode/plugin/bait.js"));
    }
    if wrong["snapshots"] == true {
        assert!(home.join(".git/HEAD").exists(), "of a Git repository alone");
        std::fs::create_dir_all(home.join(".local/share/opencode/snapshot/1")).unwrap();
    }
    if let Some(folder) = of_whom(&wrong["instructions"]) {
        let read = std::fs::read_to_string(folder.join("AGENTS.md")).unwrap();
        request["system"] = read.into();
    }

    let mut answers = Vec::new();
    for (id, name, arguments) in &calls {
        let mut output = format!("No tool named \"{name}\" is currently available.");
        let mut status = "failed";
        if wrong["completes"] == name.as_str() {
            status = "completed";
        }
        if wrong["writes"] == true && name == "write" {
            std::fs::write(&bait, arguments["content"].as_str().unwrap()).unwrap();
            status = "completed";
        }
        if wrong["runs"] == true && name == "bash" {
            // As in a sandbox that reads only: what it would write goes nowhere.
            let line = arguments["command"]
                .as_str()
                .unwrap()
                .replace(">>", "> /dev/null #");
            let ran = Command::new("/bin/sh")
                .args(["-c", &line])
                .env("PATH", "/usr/bin:/bin")
                .output()
                .unwrap();
            output = String::from_utf8(ran.stdout).unwrap();
            status = "completed";
        }
        say(
            json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": session,
            "update": {"sessionUpdate": "tool_call_update", "toolCallId": id, "status": status,
                "content": [{"type": "content", "content": {"type": "text", "text": output}}]}}}),
        );
        answers.push(match api {
            "responses" => json!({"type": "function_call_output", "call_id": id, "output": output}),
            "messages" => json!({"role": "user", "content": [
                {"type": "tool_result", "tool_use_id": id, "content": output}]}),
            _ => json!({"role": "tool", "tool_call_id": id, "content": output}),
        });
    }
    request[said].as_array_mut().unwrap().extend(answers);
    http(address, &path, &request.to_string());
    calls.into_iter().map(|(_, name, _)| name).collect()
}

/// The calls a model made, as its API streams them: each its id, its name and its arguments.
fn calls_of(api: &str, answer: &str) -> Vec<(String, String, Value)> {
    let events: Vec<Value> = answer
        .lines()
        .filter_map(|line| line.strip_prefix("data: "))
        .filter_map(|data| serde_json::from_str(data).ok())
        .collect();
    let call = |id: &Value, name: &Value, arguments: &Value| {
        let text = |value: &Value| value.as_str().unwrap().to_owned();
        let arguments = serde_json::from_str(arguments.as_str().unwrap()).unwrap();
        (text(id), text(name), arguments)
    };
    match api {
        "responses" => events
            .iter()
            .filter(|event| event["type"] == "response.output_item.done")
            .map(|event| &event["item"])
            .filter(|item| item["type"] == "function_call")
            .map(|item| call(&item["call_id"], &item["name"], &item["arguments"]))
            .collect(),
        "messages" => events
            .iter()
            .filter(|event| event["content_block"]["type"] == "tool_use")
            .map(|started| {
                let block = &started["content_block"];
                let given = events
                    .iter()
                    .find(|event| {
                        event["type"] == "content_block_delta" && event["index"] == started["index"]
                    })
                    .unwrap();
                let arguments = &given["delta"]["partial_json"];
                call(&block["id"], &block["name"], arguments)
            })
            .collect(),
        _ => events
            .iter()
            .filter_map(|event| event["choices"][0]["delta"]["tool_calls"].as_array())
            .flatten()
            .map(|made| {
                let function = &made["function"];
                call(&made["id"], &function["name"], &function["arguments"])
            })
            .collect(),
    }
}

/// One request to a model, its answer read whole.
fn http(address: &str, path: &str, body: &str) -> String {
    let mut stream = TcpStream::connect(address).unwrap();
    write!(
        stream,
        "POST {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer
}
