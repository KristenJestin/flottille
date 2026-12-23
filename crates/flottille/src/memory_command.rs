//! `flottille memory`: the memory of the work (`docs/cli.md`, "The memory"): its entries listed,
//! shown, written, edited, moved, pinned and removed, its types, and its settings.

use clap::Subcommand;
use flottille_core::paths::Paths;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde_json::{Map, Value, json};

use crate::client::Client;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// The notes that ended `memory notes` lists, the newest first.
const ENDED: usize = 10;

/// What became of a note, with its date: when it was taken while it waits, then when it ended.
fn note_line(note: &Value) -> String {
    format!(
        "{}  {}",
        local(&note["at"]),
        note["said"].as_str().unwrap_or_default()
    )
}

// Parsed once per run, and boxed by `Command` already: the filters of `list` cost nothing kept
// inline.
#[allow(clippy::large_enum_variant)]
#[derive(Subcommand)]
pub enum MemoryAction {
    /// The entries, newest first: a project's and the global ones, the global ones alone, or a
    /// bot's own memory
    List {
        /// This project's entries, and the global ones
        #[arg(long, conflicts_with = "bot")]
        project: Option<String>,
        /// The global entries only
        #[arg(long, conflicts_with = "bot")]
        global: bool,
        /// This bot's own memory alone (its name or its id), asked of the bot's machine
        #[arg(long)]
        bot: Option<String>,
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
    /// One entry whole, or what became of a note (N-12)
    Show {
        id: String,
        #[arg(long)]
        json: bool,
    },
    /// Write an entry of your own
    #[command(group(clap::ArgGroup::new("scope").required(true).args(["project", "global", "bot"])))]
    Write {
        /// This project's entry
        #[arg(long)]
        project: Option<String>,
        /// A global entry, read in every project
        #[arg(long)]
        global: bool,
        /// An entry of this bot's own memory (its name or its id), on the bot's machine
        #[arg(long)]
        bot: Option<String>,
        /// Its type (memo, decision, lesson, preference, or one added)
        #[arg(long = "type", value_name = "TYPE")]
        kind: String,
        #[arg(long)]
        title: String,
        #[arg(long)]
        body: Option<String>,
        /// A field of its type, as name=text (why=…, set_aside=…, user_said=…)
        #[arg(long = "field", value_name = "NAME=TEXT")]
        fields: Vec<String>,
        /// When what it says happened: a day (2026-11-01) or an instant; now when left out
        #[arg(long)]
        at: Option<String>,
        /// What it is about, as kind=value (ticket=#208, pull=#212, file=src/a.rs, commit=…)
        #[arg(long = "source", value_name = "KIND=VALUE")]
        sources: Vec<String>,
        /// The decision it replaces
        #[arg(long)]
        replaces: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Correct an entry: what it had is kept as a revision, and the memory writer no longer
    /// updates it
    Edit {
        id: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        body: Option<String>,
        /// A field of its type, as name=text
        #[arg(long = "field", value_name = "NAME=TEXT")]
        fields: Vec<String>,
        #[arg(long)]
        at: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Move an entry to another project, to the global scope, or into a bot's own memory
    #[command(group(clap::ArgGroup::new("to").required(true).args(["project", "global", "to_bot"])))]
    Move {
        id: String,
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        global: bool,
        /// Into this bot's own memory (its name or its id): the entry is the one of the bot's
        /// machine
        #[arg(long)]
        to_bot: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Remove an entry: it is deleted, with what it replaced
    Rm {
        id: String,
        #[arg(long)]
        json: bool,
    },
    /// Pin an entry, or unpin it with --off
    Pin {
        id: String,
        #[arg(long)]
        off: bool,
        #[arg(long)]
        json: bool,
    },
    /// The types, each with when to use it
    Types {
        #[arg(long)]
        json: bool,
    },
    /// Add a type, edit one, or retire one
    #[command(group(clap::ArgGroup::new("what").required(true).args(["when", "retire"])))]
    Type {
        name: String,
        /// What it is for, and when to use it
        #[arg(long)]
        when: Option<String>,
        /// Who writes it: agents (filed from their notes, and you) or user
        #[arg(long, conflicts_with = "retire")]
        writers: Option<String>,
        /// project, global or both
        #[arg(long, conflicts_with = "retire")]
        scopes: Option<String>,
        /// A field of its own, its name ending with ! when it is required (user_said!)
        #[arg(long = "field", value_name = "NAME", conflicts_with = "retire")]
        fields: Vec<String>,
        /// It takes no new entry; its entries stay
        #[arg(long)]
        retire: bool,
        #[arg(long)]
        json: bool,
    },
    /// Turn the memory on or off on this machine, or in a project; choose the memory writer's
    /// model and the size of the digest a session starts with; say how long it keeps its entries
    #[command(group(clap::ArgGroup::new("what").required(true).multiple(true)
        .args(["on", "off", "private", "no_private", "writer", "recorded_days", "written_days",
            "entries", "notes", "digest"])))]
    Set {
        #[arg(long)]
        project: Option<String>,
        #[arg(long, conflicts_with = "off")]
        on: bool,
        #[arg(long)]
        off: bool,
        /// A private word of the project (a client, a product, a person), once per word: a
        /// global entry may not name it. Replaces those before
        #[arg(
            long,
            value_name = "WORD",
            requires = "project",
            conflicts_with = "no_private"
        )]
        private: Vec<String>,
        /// Clears the project's private words
        #[arg(long, requires = "project")]
        no_private: bool,
        /// The memory writer's provider (claude, codex…), this machine's
        #[arg(long, value_name = "PROVIDER", conflicts_with = "project")]
        writer: Option<String>,
        /// The memory writer's model; its provider's default when left out
        #[arg(long, requires = "writer")]
        model: Option<String>,
        /// The memory writer's effort; its model's default when left out
        #[arg(long, requires = "writer")]
        effort: Option<String>,
        /// The days a recorded entry is kept (365)
        #[arg(long, conflicts_with = "project")]
        recorded_days: Option<u64>,
        /// The days a written entry is kept; 0: until removed, as it is unless set
        #[arg(long, conflicts_with = "project")]
        written_days: Option<u64>,
        /// The entries a project keeps at most (20000)
        #[arg(long, conflicts_with = "project")]
        entries: Option<u64>,
        /// The notes an agent, and a session, may take (20)
        #[arg(long, conflicts_with = "project")]
        notes: Option<u64>,
        /// The digest's size in tokens, 0 to 1500, 0 for none; this machine's
        #[arg(long, value_name = "TOKENS", conflicts_with = "project")]
        digest: Option<u64>,
        #[arg(long)]
        json: bool,
    },
    /// The notes the memory writer has not filed yet, why they wait, and what became of the last
    Notes {
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// File the notes waiting now, whatever failed before
    File {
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
    let scope = match (entry["project"].as_str(), entry["bot"].as_str()) {
        (Some(project), _) => format!("project {project}"),
        (None, Some(bot)) => format!("bot {bot}"),
        (None, None) => "global".to_owned(),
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
            bot,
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
            let mut client = client()?;
            if let Some(named) = bot {
                let (id, machine) = bot_of(&mut client, &named)?;
                params.insert("bot".into(), json!(id));
                client = on(paths, client, machine)?;
            }
            let listed = client.request("memory.list", Value::Object(params))?;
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
            say(json, &shown_entry, || match shown_entry.get("note") {
                Some(note) => note_line(note),
                None => shown(&shown_entry["entry"]),
            });
        }
        MemoryAction::Set {
            project,
            on,
            off,
            private,
            no_private,
            writer,
            model,
            effort,
            recorded_days,
            written_days,
            entries,
            notes,
            digest,
            json,
        } => {
            let mut params = json!({"project": project});
            if let Some(size) = digest {
                params["digest"] = json!(size);
            }
            if on || off {
                params["on"] = json!(on);
            }
            if !private.is_empty() || no_private {
                params["private"] = json!(private);
            }
            if let Some(provider) = writer {
                params["writer"] = json!({"provider": provider, "model": model, "effort": effort});
            }
            let mut keep = Map::new();
            let values = [
                ("recorded_days", recorded_days),
                ("written_days", written_days),
                ("entries", entries),
                ("notes", notes),
            ];
            for (name, value) in values {
                if let Some(value) = value {
                    keep.insert(name.into(), json!(value));
                }
            }
            if !keep.is_empty() {
                params["keep"] = Value::Object(keep);
            }
            let set = client()?.request("memory.set", params)?;
            say(json, &set, || {
                let state = |on: &Value| if on == true { "on" } else { "off" };
                let mut text = match set["project"]["name"].as_str() {
                    Some(name) => {
                        format!("The memory is {} in {name}.", state(&set["project"]["on"]))
                    }
                    None => format!("The memory is {} on this machine.", state(&set["on"])),
                };
                if let Some(private) = set["project"]["private"].as_array() {
                    let words: Vec<&str> = private.iter().filter_map(Value::as_str).collect();
                    text.push_str(&match words.is_empty() {
                        true => "\nNo private words.".to_owned(),
                        false => format!("\nPrivate words: {}.", words.join(", ")),
                    });
                }
                if let Some(writer) = set["writer"].as_object() {
                    text.push_str(&format!("\nThe memory writer: {}.", writer_line(writer)));
                }
                if digest.is_some() {
                    match set["digest"].as_u64() {
                        Some(0) => text.push_str("\nA session starts with no digest."),
                        Some(size) => text.push_str(&format!(
                            "\nA session starts with a digest of {size} tokens at most."
                        )),
                        None => {}
                    }
                }
                if set["keep"].is_object() {
                    text.push_str(&format!("\n{}", keep_line(&set["keep"])));
                }
                text
            });
        }
        MemoryAction::Write {
            project,
            global,
            bot,
            kind,
            title,
            body,
            fields,
            at,
            sources,
            replaces,
            json,
        } => {
            let mut params = json!({
                "scope": match (global, &bot) {
                    (true, _) => "global",
                    (false, Some(_)) => "bot",
                    (false, None) => "project",
                },
                "type": kind,
                "title": title,
                "fields": fields_of(&fields)?,
            });
            let optional = [
                ("project", project),
                ("body", body),
                ("at", at),
                ("replaces", replaces),
            ];
            for (key, value) in optional {
                if let Some(value) = value {
                    params[key] = json!(value);
                }
            }
            if !sources.is_empty() {
                let sources = pairs(&sources, "--source")?;
                params["sources"] = Value::Array(
                    sources
                        .into_iter()
                        .map(|(kind, value)| json!({"kind": kind, "value": value}))
                        .collect(),
                );
            }
            let mut client = client()?;
            if let Some(named) = bot {
                let (id, machine) = bot_of(&mut client, &named)?;
                params["bot"] = json!(id);
                client = on(paths, client, machine)?;
            }
            let written = client.request("memory.write", params)?;
            say(json, &written, || {
                format!("Written: {}", line(&written["entry"]))
            });
        }
        MemoryAction::Edit {
            id,
            title,
            body,
            fields,
            at,
            json,
        } => {
            let mut params = json!({"id": id});
            for (key, value) in [("title", title), ("body", body), ("at", at)] {
                if let Some(value) = value {
                    params[key] = json!(value);
                }
            }
            if !fields.is_empty() {
                params["fields"] = fields_of(&fields)?;
            }
            let edited = client()?.request("memory.edit", params)?;
            say(json, &edited, || shown(&edited["entry"]));
        }
        MemoryAction::Move {
            id,
            project,
            global,
            to_bot,
            json,
        } => {
            let mut client = client()?;
            let params = match (global, to_bot.as_deref()) {
                (true, _) => json!({"id": id, "scope": "global"}),
                (false, Some(named)) => {
                    let (bot, machine) = bot_of(&mut client, named)?;
                    client = on(paths, client, machine)?;
                    json!({"id": id, "scope": "bot", "bot": bot})
                }
                (false, None) => json!({"id": id, "scope": "project", "project": project}),
            };
            let moved = client.request("memory.move", params)?;
            say(json, &moved, || {
                let entry = &moved["entry"];
                let place = match (entry["project"].as_str(), &to_bot) {
                    (Some(project), _) => format!("project {project}"),
                    (None, Some(named)) => format!("the memory of {named}"),
                    (None, None) => "the global entries".to_owned(),
                };
                format!(
                    "{id} is {} in {place}.",
                    entry["id"].as_str().unwrap_or_default()
                )
            });
        }
        MemoryAction::Rm { id, json } => {
            let removed = client()?.request("memory.remove", json!({"id": id}))?;
            say(json, &removed, || format!("{id} is removed."));
        }
        MemoryAction::Pin { id, off, json } => {
            let pinned = client()?.request("memory.pin", json!({"id": id, "pinned": !off}))?;
            say(json, &pinned, || match off {
                true => format!("{id} is unpinned."),
                false => format!("{id} is pinned."),
            });
        }
        MemoryAction::Types { json } => {
            let types = client()?.request("memory.types", json!({}))?;
            say(json, &types, || {
                types["types"]
                    .as_array()
                    .map_or(&[][..], Vec::as_slice)
                    .iter()
                    .map(type_line)
                    .collect::<Vec<_>>()
                    .join("\n")
            });
        }
        MemoryAction::Type {
            name,
            when,
            writers,
            scopes,
            fields,
            retire,
            json,
        } => {
            let answer = match retire {
                true => client()?.request("memory.type_retire", json!({"name": name}))?,
                false => {
                    let mut params = json!({"name": name, "when": when});
                    if let Some(writers) = writers {
                        params["writers"] = json!(writers);
                    }
                    if let Some(scopes) = scopes {
                        params["scopes"] = json!(scopes);
                    }
                    if !fields.is_empty() {
                        params["fields"] = Value::Array(
                            fields
                                .iter()
                                .map(|field| match field.strip_suffix('!') {
                                    Some(name) => json!({"name": name, "required": true}),
                                    None => json!({"name": field, "required": false}),
                                })
                                .collect(),
                        );
                    }
                    client()?.request("memory.type_set", params)?
                }
            };
            say(json, &answer, || type_line(&answer["type"]));
        }
        MemoryAction::Notes { project, json } => {
            let notes = client()?.request("memory.notes", json!({"project": project}))?;
            say(json, &notes, || {
                let listed = notes["notes"].as_array().map_or(&[][..], Vec::as_slice);
                let ended = notes["ended"].as_array().map_or(&[][..], Vec::as_slice);
                let mut lines: Vec<String> = listed
                    .iter()
                    .map(|note| {
                        format!(
                            "{:<7}{}  {:<14}{}",
                            note["id"].as_str().unwrap_or_default(),
                            local(&note["at"]),
                            note["agent"].as_str().unwrap_or_default(),
                            note["text"]
                                .as_str()
                                .unwrap_or_default()
                                .lines()
                                .next()
                                .unwrap_or_default()
                        )
                    })
                    .collect();
                if let Some(projects) = notes["projects"].as_object() {
                    for (name, waiting) in projects {
                        if let Some(why) = waiting["why"].as_str() {
                            lines.push(format!("{name}: waiting: {why}"));
                        }
                    }
                }
                if listed.is_empty() {
                    lines.push("No note waiting.".into());
                }
                if !ended.is_empty() {
                    lines.push("The last ones that ended:".into());
                    lines.extend(ended.iter().take(ENDED).map(note_line));
                }
                lines.join("\n")
            });
        }
        MemoryAction::File { json } => {
            let filed = client()?.request("memory.file_now", json!({}))?;
            say(json, &filed, || {
                let projects: Vec<&str> = filed["projects"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect();
                match projects.is_empty() {
                    true => "No note to file.".to_owned(),
                    false => format!("Filing the notes of {}.", projects.join(", ")),
                }
            });
        }
    }
    Ok(())
}

/// `name=text` pairs, each split at its first `=`.
/// The bot `named` (its name or its id) as `bot.list` gives it: its id, and the machine it runs
/// on when it is another one, which its own memory is asked of (`docs/memory.md`, "A bot's
/// memory").
fn bot_of(client: &mut Client, named: &str) -> Result<(String, Option<String>)> {
    let listed = client.request("bot.list", json!({}))?;
    let bot = listed["bots"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|bot| {
            bot["id"] == named
                || bot["name"]
                    .as_str()
                    .is_some_and(|name| name.eq_ignore_ascii_case(named.trim()))
        })
        .ok_or_else(|| format!("there is no bot {named}"))?;
    Ok((
        bot["id"].as_str().unwrap_or_default().to_owned(),
        bot["machine"].as_str().map(str::to_owned),
    ))
}

/// `client`, or one carried to `machine` when the bot runs on another one: the same request, run
/// there through the same code (`docs/remote.md`, "Machines are one").
fn on(paths: &Paths, client: Client, machine: Option<String>) -> Result<Client> {
    match machine {
        None => Ok(client),
        Some(machine) => {
            Client::connect_on(paths, Some(&machine))?.ok_or_else(|| "the daemon stopped".into())
        }
    }
}

fn pairs(items: &[String], flag: &str) -> Result<Vec<(String, String)>> {
    items
        .iter()
        .map(|item| {
            let (name, text) = item
                .split_once('=')
                .ok_or_else(|| format!("{flag} is name=text, not {item}"))?;
            Ok((name.to_owned(), text.to_owned()))
        })
        .collect()
}

fn fields_of(items: &[String]) -> Result<Value> {
    Ok(Value::Object(
        pairs(items, "--field")?
            .into_iter()
            .map(|(name, text)| (name, json!(text)))
            .collect(),
    ))
}

fn type_line(kind: &Value) -> String {
    let mut marks = vec![
        kind["writers"].as_str().unwrap_or_default().to_owned(),
        kind["scopes"].as_str().unwrap_or_default().to_owned(),
        format!("by {}", kind["by"].as_str().unwrap_or_default()),
    ];
    if kind["retired"] == true {
        marks.push("retired".to_owned());
    }
    format!(
        "{:<14}{}  ({})",
        kind["name"].as_str().unwrap_or_default(),
        kind["when"].as_str().unwrap_or_default(),
        marks.join(", ")
    )
}

fn keep_line(keep: &Value) -> String {
    let written = match keep["written_days"].as_u64() {
        Some(days) => format!("{days} days"),
        None => "until removed".to_owned(),
    };
    format!(
        "Kept: recorded entries {} days, written entries {written}, {} entries a project, {} \
         notes a session.",
        keep["recorded_days"], keep["entries"], keep["notes"]
    )
}

fn writer_line(writer: &Map<String, Value>) -> String {
    let mut line = writer["provider"].as_str().unwrap_or_default().to_owned();
    if let Some(model) = writer["model"].as_str() {
        line.push_str(&format!(" {model}"));
    }
    if let Some(effort) = writer["effort"].as_str() {
        line.push_str(&format!(", effort {effort}"));
    }
    if writer["picked"] == true {
        line.push_str(" (picked by Flottille)");
    }
    line
}

fn say(json: bool, answer: &Value, text: impl FnOnce() -> String) {
    if json {
        println!("{answer}");
    } else {
        println!("{}", text());
    }
}
