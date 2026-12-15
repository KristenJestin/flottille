//! `flottille memory`: the memory of the work (`docs/cli.md`, "The memory"): its entries listed
//! and shown, and its switches.

use clap::Subcommand;
use flottille_core::paths::Paths;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde_json::{Map, Value, json};

use crate::client::Client;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

// Parsed once per run, and boxed by `Command` already: the filters of `list` cost nothing kept
// inline.
#[allow(clippy::large_enum_variant)]
#[derive(Subcommand)]
pub enum MemoryAction {
    /// The entries, newest first: a project's and the global ones, or the global ones alone
    List {
        /// This project's entries, and the global ones
        #[arg(long)]
        project: Option<String>,
        /// The global entries only
        #[arg(long)]
        global: bool,
        /// Only this type (session, pull, ticket, request, answer…)
        #[arg(long = "type", value_name = "TYPE")]
        kind: Option<String>,
        /// Only those holding these words, best matched first
        #[arg(long)]
        words: Option<String>,
        /// From this day (2026-11-01) or instant (2026-11-12T13:00Z) on
        #[arg(long)]
        since: Option<String>,
        /// Up to this day, included, or before this instant
        #[arg(long)]
        until: Option<String>,
        #[arg(long)]
        ticket: Option<String>,
        #[arg(long)]
        pull: Option<String>,
        /// Only those about this path or folder
        #[arg(long)]
        file: Option<String>,
        /// Only those of this session (an agent's id)
        #[arg(long)]
        session: Option<String>,
        /// The replaced entries too
        #[arg(long)]
        all: bool,
        #[arg(long)]
        limit: Option<usize>,
        /// The next page, as the previous one said it
        #[arg(long)]
        cursor: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// One entry whole
    Show {
        id: String,
        #[arg(long)]
        json: bool,
    },
    /// Turn the memory on or off on this machine, or in a project
    Set {
        #[arg(long)]
        project: Option<String>,
        #[arg(long, conflicts_with = "off", required_unless_present = "off")]
        on: bool,
        #[arg(long)]
        off: bool,
        #[arg(long)]
        json: bool,
    },
}

/// `at`, in milliseconds, as a day and a time of this machine.
fn local(at: &Value) -> String {
    Timestamp::from_millisecond(at.as_i64().unwrap_or_default())
        .map(|at| {
            at.to_zoned(TimeZone::system())
                .strftime("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

fn line(entry: &Value) -> String {
    let mark = match (&entry["stale"]["stale"], &entry["stale"]["gone"]) {
        (_, Value::Bool(true)) => "  (its commit is gone or not fetched yet)",
        (Value::Bool(true), _) => "  (stale)",
        _ => "",
    };
    format!(
        "{:<7}{}  {:<9}{}{mark}",
        entry["id"].as_str().unwrap_or_default(),
        local(&entry["at"]),
        entry["type"].as_str().unwrap_or_default(),
        entry["title"].as_str().unwrap_or_default()
    )
}

/// What the stale check read of each repository of an entry: `stale: 2 commits of origin/main
/// changed its files since`, `its commit is gone from api`.
fn stale_lines(entry: &Value) -> Vec<String> {
    let Some(repositories) = entry["stale"]["repositories"].as_array() else {
        return Vec::new();
    };
    repositories
        .iter()
        .filter_map(|read| {
            let path = read["path"].as_str().unwrap_or(".");
            let base = read["base"].as_str().unwrap_or_default();
            let place = match path {
                "." => String::new(),
                path => format!(" ({path})"),
            };
            if read["gone"] == true {
                return Some(format!(
                    "its commit is gone{place}: not in the repository, removed or not fetched yet"
                ));
            }
            match read["commits"].as_u64()? {
                0 => None,
                1 => Some(format!(
                    "stale: 1 commit of {base}{place} changed its files since"
                )),
                n => Some(format!(
                    "stale: {n} commits of {base}{place} changed its files since"
                )),
            }
        })
        .collect()
}

/// An entry's files and commits per repository, one line each.
fn place_lines(entry: &Value) -> Vec<String> {
    let mut lines = Vec::new();
    let prefix = |path: &str| match path {
        "." => String::new(),
        path => format!("{path}: "),
    };
    if let Some(files) = entry["files"].as_object() {
        for (path, files) in files {
            let files: Vec<&str> = files
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            lines.push(format!("files: {}{}", prefix(path), files.join(", ")));
        }
    }
    if let Some(commits) = entry["commits"].as_object() {
        for (path, commit) in commits {
            lines.push(format!(
                "commit: {}{}",
                prefix(path),
                commit.as_str().unwrap_or_default()
            ));
        }
    }
    lines
}

fn by(entry: &Value) -> String {
    match &entry["by"] {
        Value::String(by) => by.clone(),
        other => other.to_string(),
    }
}

fn shown(entry: &Value) -> String {
    let scope = match entry["project"].as_str() {
        Some(project) => format!("project {project}"),
        None => "global".to_owned(),
    };
    let mut out = format!(
        "{} · {} · {} · {} · by {}\n{}",
        entry["id"].as_str().unwrap_or_default(),
        entry["type"].as_str().unwrap_or_default(),
        scope,
        local(&entry["at"]),
        by(entry),
        entry["title"].as_str().unwrap_or_default()
    );
    if let Some(body) = entry["body"].as_str().filter(|body| !body.is_empty()) {
        for line in body.lines() {
            out.push_str(&format!("\n  {line}"));
        }
    }
    let listed = |name: &str| {
        entry[name]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .map(|item| {
                        format!(
                            "{} {}",
                            item["kind"].as_str().unwrap_or_default(),
                            item["value"]
                                .as_str()
                                .or(item["entry"].as_str())
                                .unwrap_or_default()
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    let sources = listed("sources");
    if !sources.is_empty() {
        out.push_str(&format!("\n  sources: {}", sources.join(", ")));
    }
    let links = listed("links");
    if !links.is_empty() {
        out.push_str(&format!("\n  links: {}", links.join(", ")));
    }
    for line in place_lines(entry).into_iter().chain(stale_lines(entry)) {
        out.push_str(&format!("\n  {line}"));
    }
    let mut marks = Vec::new();
    if entry["filled"] == true {
        marks.push("filled in".to_owned());
    }
    if let Some(outside) = entry["outside"].as_array().filter(|o| !o.is_empty()) {
        let fields: Vec<&str> = outside.iter().filter_map(Value::as_str).collect();
        marks.push(format!("outside: {}", fields.join(", ")));
    }
    if entry["state"] == "replaced" {
        marks.push("replaced".to_owned());
    }
    if !marks.is_empty() {
        out.push_str(&format!("\n  {}", marks.join(" · ")));
    }
    out
}

pub fn run(paths: &Paths, action: MemoryAction) -> Result<()> {
    let client = || Client::connect_or_start(paths);
    match action {
        MemoryAction::List {
            project,
            global,
            kind,
            words,
            since,
            until,
            ticket,
            pull,
            file,
            session,
            all,
            limit,
            cursor,
            json,
        } => {
            let mut params = Map::new();
            let fields = [
                ("project", project.clone()),
                ("type", kind),
                ("words", words),
                ("since", since),
                ("until", until),
                ("ticket", ticket),
                ("pull", pull),
                ("file", file),
                ("session", session),
                ("cursor", cursor),
            ];
            for (key, value) in fields {
                if let Some(value) = value {
                    params.insert(key.into(), json!(value));
                }
            }
            if global && project.is_some() {
                params.insert("scope".into(), json!("global"));
            }
            if all {
                params.insert("state".into(), json!("all"));
            }
            if let Some(limit) = limit {
                params.insert("limit".into(), json!(limit));
            }
            let listed = client()?.request("memory.list", Value::Object(params))?;
            say(json, &listed, || {
                let entries = listed["entries"].as_array().map_or(&[][..], Vec::as_slice);
                if entries.is_empty() {
                    return "No entry.".into();
                }
                let mut text = entries.iter().map(line).collect::<Vec<_>>().join("\n");
                if let Some(cursor) = listed["cursor"].as_str() {
                    text.push_str(&format!("\nMore: --cursor {cursor}"));
                }
                text
            });
        }
        MemoryAction::Show { id, json } => {
            let shown_entry = client()?.request("memory.show", json!({"id": id}))?;
            say(json, &shown_entry, || shown(&shown_entry["entry"]));
        }
        MemoryAction::Set {
            project,
            on,
            off,
            json,
        } => {
            let _ = off;
            let set = client()?.request("memory.set", json!({"project": project, "on": on}))?;
            say(json, &set, || {
                let state = |on: &Value| if on == true { "on" } else { "off" };
                match set["project"]["name"].as_str() {
                    Some(name) => {
                        format!("The memory is {} in {name}.", state(&set["project"]["on"]))
                    }
                    None => format!("The memory is {} on this machine.", state(&set["on"])),
                }
            });
        }
    }
    Ok(())
}

fn say(json: bool, answer: &Value, text: impl FnOnce() -> String) {
    if json {
        println!("{answer}");
    } else {
        println!("{}", text());
    }
}
