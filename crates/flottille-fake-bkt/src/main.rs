//! A scripted `bkt` (<https://github.com/avivsinai/bitbucket-cli>) for the tests of Flottille's
//! Bitbucket reads and writes (`docs/forges.md`, `docs/commands.md`), so that no test ever calls
//! Bitbucket nor uses anyone's sign-in. It answers the few commands Flottille runs, in the shapes
//! `docs/forges.md` takes from the pinned release's source, and records every call.
//!
//! # Its folder
//!
//! Everything goes through one folder, named by `FLOTTILLE_FAKE_BKT_DIR`:
//!
//! - `script.json`, written by the test (optional), read again at every call;
//! - `received.jsonl`, written by the fake: one `{"args": [...], "env": {...}}` per call, `env`
//!   holding the forge variables it was given (`BKT_TOKEN`, `BKT_CONFIG_DIR`).
//!
//! `auth login` and `auth logout` play the scripted sign-in every fake shares
//! (`crates/flottille-fake-gh/src/sign_in.rs`, #1185); signed out, it lists no context.
//!
//! # The script
//!
//! ```json
//! {"contexts": [{"name": "cloud", "host": "bitbucket.org"}],
//!  "pulls": {"acme/api": [{"id": 12, "title": "…", "state": "OPEN", "…": "…"}]},
//!  "checks": {"acme/api": {"12": [{"state": "SUCCESSFUL", "name": "build"}]}},
//!  "api": {"/repositories/acme/api/pullrequests/12/comments": {"values": []}},
//!  "pipelines": {"acme/api": [{"uuid": "{…}", "build_number": 7, "…": "…"}]},
//!  "steps": {"acme/api": {"7": [{"uuid": "{…}", "name": "test", "…": "…"}]}},
//!  "logs": {"acme/api": {"7": {"{step uuid}": "the log"}}},
//!  "fail": {"acme/api": "404 Not Found"}}
//! ```
//!
//! `contexts` are what `bkt context list --json` lists (a context on `bitbucket.org` is Cloud,
//! any other host is Data Center; without the key, one Cloud context named `cloud`). Like the
//! real one, every other command needs `--context <name>` naming one of them, and the repository
//! given as `--workspace` (Cloud) or `--project` (Data Center) and `--repo`: the script's
//! repositories are keyed `<workspace or project>/<repo>`. `pulls` holds what `bkt pr list --json`
//! prints in `pull_requests` (`--state` filters, `all` keeps every one; a Cloud pull request's
//! `source.commit.hash` and a Data Center one's `fromRef.latestCommit` are passed through as the
//! script gives them; one with `"unlisted": true` is left out of the list, as one older than the
//! newest `bkt` lists is, while `pr edit` and the like still find it), `checks` the `statuses`
//! of `bkt pr checks <id> --json` (a pull request with no entry answers `null`, as a commit with
//! no status does), `api` the body `bkt api <path>` prints (a path it does not hold
//! is a 404), `pipelines` the pipelines of a Cloud repository as Bitbucket's API gives them (newest
//! first; `target.ref_name` for a branch's, `target.source` for a pull request's), which
//! `bkt api /repositories/<w>/<r>/pipelines/` passes through and `bkt pipeline list --json`
//! prints the way `bkt` models them, with an empty `target.ref.name` (it maps `ref.name` while the
//! API says `ref_name`; seen with v0.37.0), `steps` the `steps` of `bkt pipeline view <build>
//! --json` and `logs` what `bkt pipeline logs <build> [--step <uuid>]` prints (the last step's by
//! default), and `fail` makes every call on that repository end with 1, saying its text.
//! `status_fail` (`"Error: 503 Service Unavailable (api.bitbucket.org)"`) makes `context list`, the
//! sign-in check, end with 1 saying that text, as a check that could not reach the service does
//! (#1315). `read_delay_ms` makes every call but `context list` wait that long first, as a slow network
//! does; each record in `received.jsonl` then also holds `at`, the milliseconds since the epoch
//! the call started at, so that a test sees which calls ran together.
//! `step_fail` (`{"acme/api": {"publish": "Error: 502 Bad Gateway"}}`) makes `pr comment`,
//! `edit`, `decline`, `publish` or `approve` of that repository alone fail that way.
//! `edit_starts` (`{"acme/api": {"12": [{"state": "INPROGRESS", "name": "build"}]}}`) adds those
//! statuses to what `pr checks` answers for that pull request once a `pr edit` or `pr publish`
//! was received: the checks a change starts.
//! `comment_fail` (`{"acme/api": {"Typo.": "Error: 502 Bad Gateway"}}`) makes `pr comment` fail
//! that way when its `--text` holds the key, the other comments posting.
//! `pr approve <id>` prints `✓ Approved pull request #N` for a pull request of `pulls`, and
//! `bkt api /repositories/<w>/<r>/pullrequests/<id>/request-changes --method POST` answers the
//! participant it made, as Bitbucket Cloud's API does (assumed shape, `docs/forges.md`).
//! `pipeline_fail` makes `pipeline list` alone fail that way, and `checks_fail`
//! (`{"acme/api": {"12": "Error: 404 Not Found"}}`) `pr checks` of that pull request alone.
//!
//! The review threads (#359): `bkt api <…>/pullrequests/<id>/comments --method POST --input
//! <json>` answers a Cloud comment (a reply with `parent.id`, which must be a comment `api` holds
//! at that pull request's `…/comments`), numbered `replied` (1 by default);
//! `…/comments/<n>/resolve` with `POST` resolves a top-level one and `DELETE` opens it again;
//! Data Center's are described at `data_center_comment`. A `versions` (`{"<path>": [0, 1]}`) makes
//! the nth read of that path say the nth version, as a comment edited between two reads does.
//!
//! `bkt api <path> --method POST [--input <json>]` starts a run of a Cloud repository
//! (`/repositories/<w>/<r>/pipelines/`, answering the new pipeline numbered `triggered`, 1 by
//! default) or stops one of `pipelines` (`…/pipelines/<uuid>/stopPipeline`, answering nothing);
//! `pipeline view` gives of the run `pipelines` holds what `bkt` decodes (its `uuid`, number,
//! `state` and times; neither its branch nor its selector, see `decoded`), and
//! `bkt api /repositories/<w>/<r>/pipelines/<uuid>` the one of `pipelines` with that uuid.
//! `pipeline run` takes `--var KEY=VALUE` as the real one does, and prints the new run's uuid,
//! `{N}`, N being `triggered`.
//!
//! The writes answer as `bkt` does when they work: `pr create` prints `✓ Created pull request #N`
//! (N is `created`, 1 by default), `pr merge` prints `✓ Merged pull request #N` and `pipeline run`
//! `✓ Triggered pipeline {N} on <w>/<r> (PENDING)`. `pr comment <id> --text T` prints `✓ Commented on pull request #N`
//! and `pr edit <id>` (`--title`, `--description`, at least one) `✓ Updated pull request #N`, as
//! `pkg/cmd/pr/pr.go` does (`:1707`, `:829`); both need a pull request of `pulls`, as does `pr decline <id>` (it prints `Declined pull
//! request #N`, `pkg/cmd/pr/pr.go` v0.37.0). With `strategies` (`{"acme/api": ["merge_commit"]}`), `pr merge` fails for a `--strategy` the
//! repository's list does not hold, as the server refuses it; `refuses` (`{"acme/api": "400 Bad Request: …"}`) makes it refuse
//! every merge with that message, and `merge_delay_ms` makes it answer only after that long, as a
//! server that hangs; `queued` (`true`) makes it answer that the merge goes on in the background, as v0.43.1 does. `after_merge` (`{"<path>": <body>}`) is what `bkt api` answers for that path once a
//! `pr merge` was received, instead of the `api` body: a string is an error it fails with. A pull request whose `checks` is the
//! string `"unreadable"` has a `bkt pr checks --json` answer without `statuses`, as a `bkt` whose
//! output changed shape.
//!
//! `cut` (`{"pr create": {"pulls": {…}}}`) makes a write that is done and never answered
//! (`crates/flottille-fake-gh/src/cut.rs`).
//!
//! # Page sizes
//!
//! Bitbucket Cloud refuses a `pagelen` above the maximum of the endpoint (`400 Bad Request:
//! Invalid pagelen`, seen with `bkt` v0.37.0: its pull request list takes 50 at most), and
//! Atlassian's REST documentation names no maximum for the other endpoints Flottille reads, so the
//! fake refuses above `MAX_PAGELEN` (50, the value safe everywhere) on `pr list --limit` and on a
//! Cloud `bkt api` `pagelen`. A Cloud `api` body that holds more `values` than the `pagelen` asked
//! is served page by page, `next` an absolute link as the server gives it (`?page=2&pagelen=…`);
//! a Data Center body is served by `limit` and `start` (`isLastPage`, `nextPageStart`). A body
//! that says its own `next` or `isLastPage` is passed through as it is.
//!
//! A Cloud `api` `--param q=updated_on>="<time>"` keeps the `values` whose `updated_on` is that
//! time or later (compared as the RFC 3339 texts they are), as Bitbucket's filter does; and
//! `--param target.ref_name=<branch>` keeps the pipelines whose `target.ref_name` is that branch,
//! as the pipelines endpoint's query does. The fake reads no other filter.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

#[path = "../../flottille-fake-gh/src/cut.rs"]
mod cut;
#[path = "../../flottille-fake-gh/src/sign_in.rs"]
mod sign_in;

/// The largest `pagelen` the fake accepts: Bitbucket Cloud's pull request list takes 50 at most.
const MAX_PAGELEN: usize = 50;

/// What Bitbucket Cloud answers to a `pagelen` it does not take, as `bkt` prints it.
const INVALID_PAGELEN: &str = "400 Bad Request: Invalid pagelen";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir =
        PathBuf::from(std::env::var_os("FLOTTILLE_FAKE_BKT_DIR").expect("FLOTTILLE_FAKE_BKT_DIR"));
    let env: Map<String, Value> = ["BKT_TOKEN", "BKT_CONFIG_DIR"]
        .iter()
        .filter_map(|name| Some((name.to_string(), Value::from(std::env::var(name).ok()?))))
        .collect();
    let mut record = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("received.jsonl"))
        .expect("the record");
    // One `write` of the whole line: `writeln!` on a `File` writes the JSON piece by piece, and
    // the pieces of two processes appending together would mix (#325).
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64);
    let line = format!("{}\n", json!({"args": args, "env": env, "at": at}));
    record.write_all(line.as_bytes()).expect("the record");
    let script: Value = std::fs::read_to_string(dir.join("script.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| json!({}));
    if let Some(code) = auth(&dir, &script, &args) {
        std::process::exit(code);
    }
    // Signed out, `bkt auth logout` removed the host's contexts with its credentials.
    let script = match sign_in::signed_in(&dir, &script) {
        true => script,
        false => {
            let mut script = script;
            script["contexts"] = json!([]);
            script
        }
    };
    cut::cut(&dir, &script, &args);
    std::process::exit(answer(&script, &args));
}

/// `bkt auth login` and `bkt auth logout` (`pkg/cmd/auth/auth.go`, `pkg/oauth/flow.go`): Cloud's
/// `--web` says the address to open when it cannot open a browser itself, and waits for the
/// browser's answer; none for any other command.
fn auth(dir: &Path, script: &Value, args: &[String]) -> Option<i32> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    Some(match words.as_slice() {
        // `login [host]` takes its host as one word: without it, `bkt` asks "Bitbucket base URL" on
        // a terminal and ends "host is required when not running in a TTY" on a null input (#1529).
        ["auth", "login", rest @ ..] if login_host(rest).is_none() => {
            sign_in::record(dir, json!({"login": args, "pid": std::process::id()}));
            eprintln!("Error: host is required when not running in a TTY");
            sign_in::record(dir, json!({"ended": "refused"}));
            1
        }
        ["auth", "login", ..] => sign_in::login(dir, script, args, |address, _| {
            println!("Authenticating with Bitbucket Cloud via OAuth...");
            println!("Failed to open browser: no browser here");
            println!("Open this URL manually:\n  {address}");
        }),
        ["auth", "logout", ..] => sign_in::logout(dir, args),
        _ => return None,
    })
}

/// The host `bkt auth login` was given: its one word that is neither a flag nor a flag's value.
fn login_host<'a>(args: &[&'a str]) -> Option<&'a str> {
    const TAKING_A_VALUE: [&str; 5] = [
        "--kind",
        "--username",
        "--token",
        "--auth-method",
        "--alias",
    ];
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word {
            word if TAKING_A_VALUE.contains(word) => {
                words.next();
            }
            word if word.starts_with('-') => {}
            word => return Some(word),
        }
    }
    None
}

/// The contexts `bkt context list --json` lists.
fn contexts(script: &Value) -> Vec<Value> {
    match script["contexts"].as_array() {
        Some(contexts) => contexts.clone(),
        None => vec![json!({"name": "cloud", "host": "bitbucket.org", "active": false})],
    }
}

/// A script's `delay_ms` makes the sign-in check slow, as a program that hangs on the network.
fn wait(script: &Value) {
    if let Some(ms) = script["delay_ms"].as_u64() {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
}

/// A script's `read_delay_ms` makes every read slow, as a network does.
fn wait_to_read(script: &Value) {
    if let Some(ms) = script["read_delay_ms"].as_u64() {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
}

/// What `bkt` prints for `args`, and its exit code.
fn answer(script: &Value, args: &[String]) -> i32 {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    if words == ["--version"] {
        println!("bkt version 0.37.0");
        return 0;
    }
    let option = |name: &str| {
        words
            .iter()
            .position(|word| *word == name)
            .and_then(|at| words.get(at + 1).copied())
    };
    let positional: Vec<&str> = {
        let mut found = Vec::new();
        let mut at = 0;
        while let Some(word) = words.get(at) {
            // The flags that take no value.
            let alone = ["--json", "--undo", "--close-source", "--draft"];
            if word.starts_with("--") && !word.contains('=') && !alone.contains(word) {
                at += 2;
                continue;
            }
            if !word.starts_with('-') {
                found.push(*word);
            }
            at += 1;
        }
        found
    };
    if positional[..positional.len().min(2)] == ["context", "list"] {
        wait(script);
        if let Some(why) = script["status_fail"].as_str() {
            eprintln!("{why}");
            return 1;
        }
        println!("{}", json!({"contexts": contexts(script)}));
        return 0;
    }
    // Every other command is asked for a context, and for its repository.
    let Some(context) = contexts(script)
        .into_iter()
        .find(|c| option("--context").is_some() && c["name"].as_str() == option("--context"))
    else {
        eprintln!(
            "Error: no active context; run `bkt context use <name>` (or --context names none)"
        );
        return 1;
    };
    wait_to_read(script);
    let cloud = context["host"] == "bitbucket.org";
    let (owner_flag, owner_key) = match cloud {
        true => ("--workspace", "workspace"),
        false => ("--project", "project"),
    };
    let is_api = positional.first() == Some(&"api");
    // Every `--param key=value` of `bkt api`.
    let params: Vec<(&str, &str)> = words
        .windows(2)
        .filter(|pair| pair[0] == "--param")
        .filter_map(|pair| pair[1].split_once('='))
        .collect();
    let (Some(owner), Some(repo)) = (option(owner_flag), option("--repo")) else {
        if is_api {
            return api(
                script,
                positional[1],
                &params,
                option("--method"),
                option("--input"),
            );
        }
        eprintln!(
            "Error: context must supply workspace and repo; use --workspace/--repo if needed"
        );
        return 1;
    };
    let key = format!("{owner}/{repo}");
    if let Some(failure) = script["fail"][&key].as_str() {
        eprintln!("{failure}");
        return 1;
    }
    let mut payload = json!({owner_key: owner, "repo": repo});
    match positional.as_slice() {
        ["pr", "list"] => {
            if cloud
                && option("--limit")
                    .and_then(|limit| limit.parse::<usize>().ok())
                    .is_some_and(|limit| limit > MAX_PAGELEN)
            {
                eprintln!("{INVALID_PAGELEN}");
                return 1;
            }
            let state = option("--state").unwrap_or("OPEN").to_uppercase();
            let pulls: Vec<Value> = script["pulls"][&key]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|pull| pull["unlisted"] != true)
                .filter(|pull| state == "ALL" || pull["state"].as_str() == Some(&state))
                .cloned()
                .collect();
            payload["pull_requests"] = Value::from(pulls);
        }
        ["pr", "checks", id] => {
            if let Some(failure) = script["checks_fail"][&key][*id].as_str() {
                eprintln!("{failure}");
                return 1;
            }
            payload["pull_request"] = json!(id.parse::<u64>().unwrap_or(0));
            payload["commit"] = json!("0123456789abcdef");
            match &script["checks"][&key][*id] {
                // A commit with no status: `bkt` answers `null` (a nil Go slice), not `[]`.
                Value::Null => payload["statuses"] = Value::Null,
                Value::String(shape) if shape == "unreadable" => {}
                statuses => payload["statuses"] = statuses.clone(),
            }
            if written_yet()
                && let Some(started) = script["edit_starts"][&key][*id].as_array()
            {
                let mut statuses = payload["statuses"].as_array().cloned().unwrap_or_default();
                statuses.extend(started.iter().cloned());
                payload["statuses"] = Value::from(statuses);
            }
        }
        ["pipeline", "list"] => {
            if let Some(failure) = script["pipeline_fail"][&key].as_str() {
                eprintln!("{failure}");
                return 1;
            }
            // `bkt` decodes `target.ref.name`, which the API never sends: it is always empty.
            payload["pipelines"] = script["pipelines"][&key]
                .as_array()
                .into_iter()
                .flatten()
                .map(|pipeline| {
                    let mut listed = pipeline.clone();
                    listed["target"] =
                        json!({"type": pipeline["target"]["type"], "ref": {"name": ""}});
                    listed
                })
                .collect();
        }
        ["pipeline", "view", build] => {
            let Some(steps) = script["steps"][&key].get(*build) else {
                eprintln!("Error: 404 Not Found: pipeline {build}");
                return 1;
            };
            let number = build.parse::<u64>().unwrap_or(0);
            // The run as the script's pipelines hold it (its uuid, state and times), when they do.
            payload["pipeline"] = script["pipelines"][&key]
                .as_array()
                .into_iter()
                .flatten()
                .find(|pipeline| pipeline["build_number"] == number)
                .map(decoded)
                .unwrap_or_else(|| json!({"build_number": number}));
            payload["steps"] = steps.clone();
        }
        ["pipeline", "logs", build] => {
            let Some(logs) = script["logs"][&key][*build].as_object() else {
                eprintln!("Error: 404 Not Found: pipeline {build}");
                return 1;
            };
            let step = option("--step").map(str::to_owned).or_else(|| {
                let steps = script["steps"][&key][*build].as_array()?;
                Some(steps.last()?["uuid"].as_str()?.to_owned())
            });
            match step.as_deref().and_then(|step| logs.get(step)?.as_str()) {
                Some(log) => print!("{log}"),
                None => {
                    eprintln!("Error: 404 Not Found: the log of that step");
                    return 1;
                }
            }
            return 0;
        }
        ["pr", "create"] => {
            println!(
                "✓ Created pull request #{}",
                script["created"].as_u64().unwrap_or(1)
            );
            return 0;
        }
        [
            "pr",
            verb @ ("comment" | "edit" | "decline" | "publish" | "approve"),
            id,
        ] => {
            let held = script["pulls"][&key]
                .as_array()
                .into_iter()
                .flatten()
                .any(|pull| id.parse().ok() == pull["id"].as_u64());
            if !held {
                eprintln!("Error: 404 Not Found: pull request {id}");
                return 1;
            }
            if let Some(failure) = script["step_fail"][&key][*verb].as_str() {
                eprintln!("{failure}");
                return 1;
            }
            if *verb == "comment"
                && let Some(failure) = script["comment_fail"][&key].as_object().and_then(|fails| {
                    let text = option("--text").unwrap_or_default();
                    fails
                        .iter()
                        .find(|(needle, _)| text.contains(needle.as_str()))
                        .and_then(|(_, failure)| failure.as_str())
                })
            {
                eprintln!("{failure}");
                return 1;
            }
            if *verb == "approve" {
                println!("✓ Approved pull request #{id}");
            } else if *verb == "publish" {
                println!("✓ Published pull request #{id}");
            } else if *verb == "decline" {
                println!("Declined pull request #{id}");
            } else if *verb == "comment" {
                if option("--text").is_none_or(str::is_empty) {
                    eprintln!("Error: --text is required");
                    return 1;
                }
                println!("✓ Commented on pull request #{id}");
            } else {
                let flags = [
                    "--title",
                    "--description",
                    "--reviewer",
                    "--remove-reviewer",
                ];
                if flags.iter().all(|flag| option(flag).is_none()) {
                    eprintln!(
                        "Error: at least one of --title, --body, --description or a reviewer is \
                         required"
                    );
                    return 1;
                }
                println!("✓ Updated pull request #{id}");
            }
            return 0;
        }
        ["pr", "merge", id] => {
            let strategy = option("--strategy").unwrap_or_default();
            if let Some(refusal) = script["refuses"][&key].as_str() {
                eprintln!("Error: {refusal}");
                return 1;
            }
            if let Some(ms) = script["merge_delay_ms"].as_u64() {
                std::thread::sleep(std::time::Duration::from_millis(ms));
            }
            if let Some(allowed) = script["strategies"][&key].as_array()
                && !allowed.iter().any(|s| s == strategy)
            {
                eprintln!(
                    "Error: 400 Bad Request: the merge strategy {strategy} is not allowed for \
                     this repository"
                );
                return 1;
            }
            if script["queued"] == true {
                println!(
                    "Merge queued for pull request #{id}. Bitbucket will finish it in the \
                     background. Run `bkt pr view {id}` to check the state."
                );
                return 0;
            }
            println!("✓ Merged pull request #{id}");
            return 0;
        }
        ["pipeline", "run"] => {
            println!(
                "✓ Triggered pipeline {{{}}} on {key} (PENDING)",
                script["triggered"].as_u64().unwrap_or(1)
            );
            return 0;
        }
        _ => {
            eprintln!(
                "fake bkt: not a command Flottille runs: {}",
                words.join(" ")
            );
            return 2;
        }
    }
    println!("{payload}");
    0
}

/// A write of a Data Center pull request's comments: `POST
/// /rest/api/1.0/projects/<p>/repos/<r>/pull-requests/<id>/comments` with `text` (and `parent.id`
/// for a reply) answers the new comment, numbered `replied` (1 by default); `PUT …/comments/<n>`
/// with the comment's `version` and `threadResolved` or `state` answers it changed, for a comment
/// the script's `api` holds at that path, refusing another version, as Data Center does.
fn data_center_comment(script: &Value, method: &str, path: &str, input: Option<&str>) -> i32 {
    let body: Value = input
        .and_then(|input| serde_json::from_str(input).ok())
        .unwrap_or(Value::Null);
    let parts: Vec<&str> = path
        .trim_start_matches("/rest/api/1.0/")
        .split('/')
        .collect();
    match (method, parts.as_slice()) {
        ("POST", ["projects", _, "repos", _, "pull-requests", _, "comments"]) => {
            let Some(text) = body["text"].as_str().filter(|t| !t.is_empty()) else {
                eprintln!("Error: 400 Bad Request: text is required");
                return 1;
            };
            println!(
                "{}",
                json!({"id": script["replied"].as_u64().unwrap_or(1), "version": 0, "text": text,
                    "parent": body["parent"]})
            );
            0
        }
        ("PUT", ["projects", _, "repos", _, "pull-requests", _, "comments", _]) => {
            let Some(held) = script["api"].get(path) else {
                eprintln!("Error: 404 Not Found: {path}");
                return 1;
            };
            if body["version"] != held["version"] {
                eprintln!(
                    "Error: 409 Conflict: You are attempting to modify a comment based on out-of-date information."
                );
                return 1;
            }
            let mut changed = held.clone();
            for key in ["threadResolved", "state"] {
                if !body[key].is_null() {
                    changed[key] = body[key].clone();
                }
            }
            changed["version"] = json!(held["version"].as_u64().unwrap_or(0) + 1);
            println!("{changed}");
            0
        }
        _ => {
            eprintln!("fake bkt: not a call Flottille makes: {method} {path}");
            2
        }
    }
}

/// Whether a `pr edit` or `pr publish` was received.
fn written_yet() -> bool {
    std::env::var_os("FLOTTILLE_FAKE_BKT_DIR")
        .and_then(|dir| std::fs::read_to_string(PathBuf::from(dir).join("received.jsonl")).ok())
        .is_some_and(|record| {
            record
                .lines()
                .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                .any(|call| {
                    call["args"][0] == "pr"
                        && matches!(call["args"][1].as_str(), Some("edit" | "publish"))
                })
        })
}

/// Whether a `pr merge` was received, this one included.
fn merged_yet() -> bool {
    std::env::var_os("FLOTTILLE_FAKE_BKT_DIR")
        .and_then(|dir| std::fs::read_to_string(PathBuf::from(dir).join("received.jsonl")).ok())
        .is_some_and(|record| {
            record
                .lines()
                .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                .any(|call| call["args"][0] == "pr" && call["args"][1] == "merge")
        })
}

/// The body the script holds for `path`: its `api`, else the `pipelines` of a Cloud repository,
/// or one of them by its uuid.
fn body_of(script: &Value, path: &str) -> Option<Value> {
    if let Some(body) = script["api"].get(path) {
        return Some(body.clone());
    }
    if let Some((repository, uuid)) = path
        .strip_prefix("/repositories/")
        .and_then(|rest| rest.split_once("/pipelines/"))
        .filter(|(_, uuid)| !uuid.is_empty() && !uuid.contains('/'))
    {
        return script["pipelines"]
            .get(repository)?
            .as_array()?
            .iter()
            .find(|pipeline| pipeline["uuid"].as_str() == Some(uuid))
            .cloned();
    }
    let repository = path
        .strip_prefix("/repositories/")?
        .strip_suffix("/pipelines/")?;
    Some(json!({"values": script["pipelines"].get(repository)?}))
}

/// A pipeline of the API as `bkt pipeline view --json` prints it: the fields its `Pipeline` decodes
/// (`pkg/bbcloud/client.go:139-152`, v0.37.0) and no other. Its `target.ref.name` is a field the
/// API never sends, so it is empty; the branch, the commit, the selector and who stopped the run
/// are not there.
fn decoded(pipeline: &Value) -> Value {
    let state = &pipeline["state"];
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    json!({
        "uuid": text(&pipeline["uuid"]),
        "build_number": pipeline["build_number"],
        "state": {"result": {"name": text(&state["result"]["name"])},
            "stage": {"name": text(&state["stage"]["name"])}, "name": text(&state["name"])},
        "target": {"type": text(&pipeline["target"]["type"]), "ref": {"name": ""}},
        "created_on": text(&pipeline["created_on"]),
        "completed_on": text(&pipeline["completed_on"])
    })
}

/// `bkt api <path>`: the script's body for that path, as the server answers it. A `next` link is
/// followed as `bkt` does: an absolute URL has its host and the `/2.0` of the base path cut.
fn api(
    script: &Value,
    path: &str,
    params: &[(&str, &str)],
    method: Option<&str>,
    input: Option<&str>,
) -> i32 {
    let relative = path
        .strip_prefix("https://api.bitbucket.org")
        .unwrap_or(path)
        .trim_start_matches("/2.0");
    let (path, query) = relative.split_once('?').unwrap_or((relative, ""));
    let mut asked: Vec<(&str, &str)> = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .collect();
    asked.extend(params);
    let get = |name: &str| {
        asked
            .iter()
            .rev()
            .find(|(key, _)| *key == name)
            .and_then(|(_, value)| value.parse::<usize>().ok())
    };
    if let Some(method) = method.filter(|method| *method != "GET") {
        return posted(script, method, path, input);
    }
    let after_merge = script["after_merge"].get(path).filter(|_| merged_yet());
    if let Some(failure) = after_merge.and_then(Value::as_str) {
        eprintln!("Error: {failure}");
        return 1;
    }
    let Some(mut body) = after_merge.cloned().or_else(|| body_of(script, path)) else {
        eprintln!("Error: 404 Not Found: {path}");
        return 1;
    };
    // A comment changed between two reads (`versions`, `{"<path>": [0, 1]}`): the nth read of the
    // path says the nth version, the last one for every read after, while `PUT` is judged against
    // the `version` the script's `api` holds.
    if let Some(versions) = script["versions"][path]
        .as_array()
        .filter(|v| !v.is_empty())
    {
        let reads = std::env::var_os("FLOTTILLE_FAKE_BKT_DIR")
            .and_then(|dir| std::fs::read_to_string(PathBuf::from(dir).join("received.jsonl")).ok())
            .map_or(0, |record| {
                record
                    .lines()
                    .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                    .filter(|call| {
                        let args = call["args"].as_array().cloned().unwrap_or_default();
                        args.first().and_then(Value::as_str) == Some("api")
                            && args.get(1).and_then(Value::as_str) == Some(path)
                            && !args.iter().any(|arg| arg == "--method")
                    })
                    .count()
            });
        // The read being answered is already recorded.
        body["version"] = versions[reads.saturating_sub(1).min(versions.len() - 1)].clone();
    }
    // Whether `bkt api` merges a `--param` into a path that already holds a `?` is not proven: the
    // newest-first order of the pipelines is asked as a param, never inside the path.
    if path.ends_with("/pipelines/")
        && !params
            .iter()
            .any(|(key, value)| *key == "sort" && *value == "-created_on")
    {
        eprintln!("400 Bad Request: the pipelines are asked newest first with --param sort");
        return 1;
    }
    let since = params.iter().find_map(|(key, value)| {
        (*key == "q").then(|| value.strip_prefix("updated_on>=\"")?.strip_suffix('"'))?
    });
    if let (Some(since), Some(values)) = (since, body["values"].as_array()) {
        let kept: Vec<Value> = values
            .iter()
            .filter(|value| value["updated_on"].as_str().is_some_and(|at| at >= since))
            .cloned()
            .collect();
        body["values"] = Value::from(kept);
    }
    // The pipelines of one branch, as `target.ref_name` asks them.
    let named = params
        .iter()
        .find_map(|(key, value)| (*key == "target.ref_name").then_some(*value));
    if let (Some(named), Some(values)) = (named, body["values"].as_array()) {
        let kept: Vec<Value> = values
            .iter()
            .filter(|value| value["target"]["ref_name"] == named)
            .cloned()
            .collect();
        body["values"] = Value::from(kept);
    }
    let values = body["values"].as_array().cloned();
    if path.starts_with("/rest/api/") {
        // Data Center clamps a `limit` it does not take, and says where the next page starts.
        if let (Some(values), Some(limit)) = (values, get("limit"))
            && body.get("isLastPage").is_none()
        {
            let start = get("start").unwrap_or(0);
            let end = (start + limit).min(values.len());
            body["values"] = Value::from(values[start.min(end)..end].to_vec());
            body["isLastPage"] = json!(end >= values.len());
            if end < values.len() {
                body["nextPageStart"] = json!(end);
            }
        }
    } else if let Some(pagelen) = get("pagelen") {
        if pagelen > MAX_PAGELEN {
            eprintln!("{INVALID_PAGELEN}");
            return 1;
        }
        if let Some(values) = values
            && body.get("next").is_none()
        {
            let page = get("page").unwrap_or(1);
            let (from, to) = ((page - 1) * pagelen, page * pagelen);
            body["values"] =
                Value::from(values[from.min(values.len())..to.min(values.len())].to_vec());
            body["pagelen"] = json!(pagelen);
            body["page"] = json!(page);
            if to < values.len() {
                body["next"] = json!(format!(
                    "https://api.bitbucket.org/2.0{path}?pagelen={pagelen}&page={}",
                    page + 1
                ));
            }
        }
    }
    println!("{body}");
    0
}

/// A `bkt api --method POST` of Pipelines: `/repositories/<w>/<r>/pipelines/` starts a run, whose
/// body must name a branch's target, and answers it numbered `triggered` (1 by default);
/// `…/pipelines/<uuid>/stopPipeline` stops a run of the script's `pipelines`, answering nothing, as
/// the server's 204 does. Anything else is not a call Flottille makes.
fn posted(script: &Value, method: &str, path: &str, input: Option<&str>) -> i32 {
    if path.starts_with("/rest/api/1.0/") {
        return data_center_comment(script, method, path, input);
    }
    let Some(rest) = path.strip_prefix("/repositories/") else {
        eprintln!("fake bkt: not a call Flottille makes: {method} {path}");
        return 2;
    };
    let parts: Vec<&str> = rest.split('/').collect();
    // The comments the script holds for that pull request, as `api` gives them.
    let comment_of = |owner: &str, repo: &str, id: &str, comment: &str| {
        let comments = format!("/repositories/{owner}/{repo}/pullrequests/{id}/comments");
        script["api"][&comments]["values"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|c| comment.parse().ok() == c["id"].as_u64())
            .cloned()
    };
    match (method, parts.as_slice()) {
        ("POST", [owner, repo, "pullrequests", id, "comments"]) => {
            let body: Value = input
                .and_then(|input| serde_json::from_str(input).ok())
                .unwrap_or(Value::Null);
            let Some(text) = body["content"]["raw"].as_str().filter(|t| !t.is_empty()) else {
                eprintln!("Error: 400 Bad Request: content.raw is required");
                return 1;
            };
            let parent = body["parent"]["id"].as_u64();
            if let Some(parent) = parent
                && comment_of(owner, repo, id, &parent.to_string()).is_none()
            {
                eprintln!("Error: 404 Not Found: comment {parent}");
                return 1;
            }
            println!(
                "{}",
                json!({"id": script["replied"].as_u64().unwrap_or(1), "type": "pullrequest_comment",
                    "content": {"raw": text}, "parent": parent.map(|id| json!({"id": id})),
                    "deleted": false})
            );
            0
        }
        (
            "POST" | "DELETE",
            [
                owner,
                repo,
                "pullrequests",
                id,
                "comments",
                comment,
                "resolve",
            ],
        ) => {
            let Some(found) = comment_of(owner, repo, id, comment) else {
                eprintln!("Error: 404 Not Found: comment {comment}");
                return 1;
            };
            if found["parent"].is_object() {
                eprintln!("Error: 400 Bad Request: only a top-level comment can be resolved");
                return 1;
            }
            if method == "POST" {
                println!(
                    "{}",
                    json!({"type": "comment_resolution", "user": {"display_name": "Someone"},
                        "created_on": "2026-11-01T10:00:00+00:00"})
                );
            }
            0
        }
        ("POST", [owner, repo, "pipelines", ""]) => {
            let body: Value = input
                .and_then(|input| serde_json::from_str(input).ok())
                .unwrap_or(Value::Null);
            let target = &body["target"];
            if target["type"] != "pipeline_ref_target" || target["ref_name"].as_str().is_none() {
                eprintln!("Error: 400 Bad Request: a pipeline needs a target");
                return 1;
            }
            let number = script["triggered"].as_u64().unwrap_or(1);
            println!(
                "{}",
                json!({"type": "pipeline", "uuid": format!("{{{number}}}"),
                    "build_number": number, "state": {"name": "PENDING"}, "target": target,
                    "repository": {"full_name": format!("{owner}/{repo}")}})
            );
            0
        }
        ("POST", [_, _, "pullrequests", id, "request-changes"]) => {
            println!(
                "{}",
                json!({"role": "REVIEWER", "state": "changes_requested",
                    "approved": false, "pull_request": id.parse::<u64>().unwrap_or(0)})
            );
            0
        }
        ("PUT", [_, _, "pullrequests", id]) => {
            let body: Value = input
                .and_then(|input| serde_json::from_str(input).ok())
                .unwrap_or(Value::Null);
            if body["destination"]["branch"]["name"].as_str().is_none() {
                eprintln!("Error: 400 Bad Request: a destination needs a branch");
                return 1;
            }
            println!(
                "{}",
                json!({"id": id.parse::<u64>().unwrap_or(0), "state": "OPEN"})
            );
            0
        }
        ("POST", [owner, repo, "pipelines", uuid, "stopPipeline"]) => {
            let known = script["pipelines"][format!("{owner}/{repo}")]
                .as_array()
                .into_iter()
                .flatten()
                .any(|pipeline| pipeline["uuid"].as_str() == Some(*uuid));
            if !known {
                eprintln!("Error: 404 Not Found: pipeline {uuid}");
                return 1;
            }
            0
        }
        _ => {
            eprintln!("fake bkt: not a call Flottille makes: {method} {path}");
            2
        }
    }
}
