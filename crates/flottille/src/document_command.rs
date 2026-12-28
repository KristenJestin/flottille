//! `flottille document`: the documents the user's bots and sessions handed them (`docs/cli.md`,
//! "Documents"): listed, read, compared, corrected, restored, written to a file, removed.

use std::cmp::Reverse;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use flottille_core::paths::Paths;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde_json::{Value, json};

use crate::client::Client;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Subcommand)]
pub enum DocumentAction {
    /// The documents, each with its last version, the last changed first
    List {
        /// Only those this bot or session handed (its id)
        #[arg(long)]
        agent: Option<String>,
        /// Only those of this project's sessions
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// A document's text, and what is left for you to choose in it
    Show {
        /// Its id
        document: String,
        /// The text of this version instead of the last
        #[arg(long, value_name = "N")]
        version: Option<u64>,
        #[arg(long)]
        json: bool,
    },
    /// The versions of a document: who wrote each, and what it changed
    History {
        document: String,
        #[arg(long)]
        json: bool,
    },
    /// What changed between two versions, passage by passage
    Compare {
        document: String,
        /// The version before `--to` when left out
        #[arg(long, value_name = "N")]
        from: Option<u64>,
        /// The last one when left out
        #[arg(long, value_name = "N")]
        to: Option<u64>,
        #[arg(long)]
        json: bool,
    },
    /// Make an older version the document's text again: a new version, and none is lost
    Restore {
        document: String,
        version: u64,
        #[arg(long)]
        json: bool,
    },
    /// Write a document to a file, as Markdown
    Export {
        document: String,
        /// The file, which is made
        #[arg(long, value_name = "FILE")]
        to: PathBuf,
        /// The text of this version instead of the last
        #[arg(long, value_name = "N")]
        version: Option<u64>,
        /// Write over the file when there is one
        #[arg(long)]
        force: bool,
        #[arg(long)]
        json: bool,
    },
    /// Correct a document, or choose where you and its author both wrote
    Edit {
        document: String,
        #[command(flatten)]
        with: Correction,
        /// The version the file was written from, as `show` and `export` say it: what its author
        /// wrote since is kept
        #[arg(long, value_name = "N", requires = "file")]
        since: Option<u64>,
        #[arg(long)]
        json: bool,
    },
    /// Remove a document and all its versions
    Remove {
        document: String,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Args)]
#[group(required = true, multiple = false)]
pub struct Correction {
    /// The file that holds its whole text from now on (`-`: what is piped in)
    #[arg(long, value_name = "FILE")]
    file: Option<PathBuf>,
    /// Put its author's words in place of yours in this passage, by its number in `show`
    #[arg(long, value_name = "N")]
    take: Option<u64>,
    /// Keep yours in this passage
    #[arg(long, value_name = "N")]
    keep: Option<u64>,
}

/// The client that asks the document `id`: this machine's, or one carried to the machine it is
/// on, with the last copy of it here, which is what is read while that machine is off.
fn asking(paths: &Paths, id: &str) -> Result<(Client, Option<Value>)> {
    let mut client = Client::connect_or_start(paths)?;
    let Ok(copy) = client.request("document.show", json!({"document": id})) else {
        // Said by what is asked next.
        return Ok((client, None));
    };
    match copy["document"]["machine"].as_str() {
        None => Ok((client, None)),
        Some(machine) => {
            let there = Client::connect_on(paths, Some(machine))?.ok_or("the daemon stopped")?;
            Ok((there, Some(copy)))
        }
    }
}

/// `document.show`, asked where the document is; its last copy here when that machine does not
/// answer and the version asked is the one it has.
fn read_there(paths: &Paths, id: &str, version: Option<u64>) -> Result<Value> {
    let (mut client, copy) = asking(paths, id)?;
    let asked = json!({"document": id, "version": version});
    match (client.request("document.show", asked), copy) {
        (Err(why), Some(copy)) if version.is_none() || version == copy["version"].as_u64() => {
            eprintln!("{why}: this is its last copy here.");
            Ok(copy)
        }
        (shown, _) => shown,
    }
}

pub fn run(paths: &Paths, action: DocumentAction) -> Result<()> {
    match action {
        DocumentAction::List {
            agent,
            project,
            json,
        } => {
            let mut listed = Client::connect_or_start(paths)?
                .whole("document.list", json!({"agent": agent, "project": project}))?;
            // Read by pages, they come by creation.
            if let Some(documents) = listed["documents"].as_array_mut() {
                documents.sort_by_key(|document| Reverse(document["version"]["at"].as_u64()));
            }
            say(json, &listed, || {
                let documents = array(&listed["documents"]);
                match documents.is_empty() {
                    true => "No document: a bot or a session hands you one.".into(),
                    false => documents.iter().map(line).collect::<Vec<_>>().join("\n"),
                }
            });
        }
        DocumentAction::Show {
            document,
            version,
            json,
        } => {
            let shown = read_there(paths, &document, version)?;
            // Beside the text, never in it: what is printed may go to a file.
            if !json {
                eprintln!(
                    "Version {}. Corrected in a file: `flottille document edit {document} --file \
                     <file> --since {}`.",
                    shown["version"], shown["version"]
                );
            }
            say(json, &shown, || {
                let mut text = text(&shown["text"]).trim_end().to_owned();
                for choice in array(&shown["choices"]) {
                    let words = |key: &str| choice[key].as_str().unwrap_or("(deleted)").to_owned();
                    text.push_str(&format!(
                        "\n\n[{}] {}\n{}",
                        choice["id"],
                        match choice["by"] == "user" {
                            true => format!(
                                "You wrote here twice. Yours:\n{}\nYours, from elsewhere:",
                                words("mine")
                            ),
                            false => format!(
                                "You both wrote here. Yours:\n{}\nIts author's:",
                                words("mine")
                            ),
                        },
                        words("other")
                    ));
                }
                text
            });
        }
        DocumentAction::History { document, json } => {
            let history = asking(paths, &document)?
                .0
                .request("document.history", json!({"document": document}))?;
            say(json, &history, || {
                let mut lines = vec![line(&history["document"])];
                if let Some(dropped) = history["dropped"].as_u64().filter(|dropped| *dropped > 0) {
                    lines.push(format!("{dropped} older versions are no longer kept"));
                }
                lines.extend(array(&history["versions"]).iter().map(version_line));
                lines.join("\n")
            });
        }
        DocumentAction::Compare {
            document,
            from,
            to,
            json,
        } => {
            let compared = asking(paths, &document)?.0.request(
                "document.compare",
                json!({"document": document, "from": from, "to": to}),
            )?;
            say(json, &compared, || compared_text(&compared));
        }
        DocumentAction::Restore {
            document,
            version,
            json,
        } => {
            let restored = asking(paths, &document)?.0.request(
                "document.restore",
                json!({"document": document, "version": version}),
            )?;
            say(json, &restored, || match kept(&restored) {
                Some(kept) => kept,
                None => line(&restored["document"]),
            });
        }
        DocumentAction::Export {
            document,
            to,
            version,
            force,
            json,
        } => {
            let shown = read_there(paths, &document, version)?;
            export(&to, text(&shown["text"]), force)?;
            let written = json!({"document": document, "version": shown["version"],
                "file": std::path::absolute(&to).unwrap_or(to)});
            say(json, &written, || {
                format!(
                    "Wrote version {} to {} (--since {} when you correct it there).",
                    written["version"],
                    text(&written["file"]),
                    written["version"]
                )
            });
        }
        DocumentAction::Edit {
            document,
            with,
            since,
            json,
        } => {
            let edited = match (with.file, with.take, with.keep) {
                (Some(file), ..) => {
                    let written = read(&file)?;
                    let Some(since) = since else {
                        let last = read_there(paths, &document, None)?["version"].clone();
                        return Err(format!(
                            "say the version the file was written from: --since {last} for the \
                             last one"
                        )
                        .into());
                    };
                    let shown = read_there(paths, &document, Some(since))?;
                    let from = text(&shown["text"]);
                    let (mut client, _) = asking(paths, &document)?;
                    client.request(
                        "document.edit",
                        json!({"document": document, "text": written, "from": from, "apart": true}),
                    )?
                }
                (None, take, keep) => asking(paths, &document)?.0.request(
                    "document.choose",
                    json!({"document": document, "choice": take.or(keep),
                        "take": take.is_some()}),
                )?,
            };
            say(json, &edited, || {
                if let Some(kept) = kept(&edited) {
                    return kept;
                }
                let mut said = line(&edited["document"]);
                if edited["masked"] == true {
                    said.push_str("\nWhat looked like a secret in it was masked.");
                }
                if let Some(over) = edited["over"].as_str() {
                    said.push_str(&format!("\nWith what you both wrote it {over}."));
                }
                said
            });
        }
        DocumentAction::Remove { document, json } => {
            let removed = asking(paths, &document)?
                .0
                .request("document.remove", json!({"document": document}))?;
            say(json, &removed, || format!("Removed {document}."));
        }
    }
    Ok(())
}

/// What is said when the document's machine is off, or is taking what was written before: what the
/// user wrote waits here, and is made there after.
fn kept(answer: &Value) -> Option<String> {
    let why = answer["waits"].as_str()?;
    Some(match answer["queued"] == true {
        true => format!("Kept here, sent in its turn: {why}."),
        false => format!("Kept here until its machine is back: {why}."),
    })
}

/// Writes the file the user named, and no other: one that is there stays unless they said so.
fn export(to: &Path, text: &str, force: bool) -> Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true);
    match force {
        true => options.create(true).truncate(true),
        false => options.create_new(true),
    };
    let named = |error: std::io::Error| match error.kind() {
        std::io::ErrorKind::AlreadyExists => {
            format!("{} is there already: --force writes over it", to.display())
        }
        _ => format!("{}: {error}", to.display()),
    };
    options
        .open(to)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .map_err(|error| named(error).into())
}

fn read(file: &Path) -> Result<String> {
    if file == Path::new("-") {
        let mut text = String::new();
        std::io::stdin().read_to_string(&mut text)?;
        return Ok(text);
    }
    std::fs::read_to_string(file).map_err(|error| format!("{}: {error}", file.display()).into())
}

fn say(json: bool, answer: &Value, text: impl FnOnce() -> String) {
    if json {
        println!("{answer}");
    } else {
        println!("{}", text());
    }
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn array(value: &Value) -> &[Value] {
    value.as_array().map_or(&[][..], Vec::as_slice)
}

/// One document on a line: its id, title, kind, author and last version.
fn line(document: &Value) -> String {
    let from = match (document["author"].as_str(), document["project"].as_str()) {
        (Some(author), Some(project)) => format!(", from {author} in {project}"),
        (Some(author), None) => format!(", from {author}"),
        (None, Some(project)) => format!(", from {project}"),
        (None, None) => String::new(),
    };
    let on = match (document["machine"].as_str(), document["waiting"].as_u64()) {
        (None, _) => String::new(),
        (Some(machine), None | Some(0)) => format!(", on {machine}"),
        (Some(machine), Some(1)) => format!(", on {machine}, 1 correction waits for it"),
        (Some(machine), Some(count)) => format!(", on {machine}, {count} corrections wait for it"),
    };
    let left = match document["choices"].as_u64().unwrap_or(0) {
        0 => String::new(),
        left => format!(", {left} to choose"),
    };
    format!(
        "{} {} ({}{from}{on}): {}{left}",
        text(&document["id"]),
        text(&document["title"]),
        text(&document["kind"]),
        version_line(&document["version"])
    )
}

/// `version 3, you, Tue 2026-12-22 09:10: 2 changed`.
fn version_line(version: &Value) -> String {
    let when = version["at"]
        .as_i64()
        .and_then(|ms| Timestamp::from_millisecond(ms).ok())
        .map(|at| {
            at.to_zoned(TimeZone::system())
                .strftime("%a %Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default();
    let by = match version["by"] == "user" {
        true => "you",
        false => "its author",
    };
    format!(
        "version {}, {by}, {when}: {}",
        version["number"],
        text(&version["said"])
    )
}

fn compared_text(compared: &Value) -> String {
    let changes = array(&compared["changes"]);
    let mut said = match compared["from"].as_u64() {
        Some(from) => format!("From version {from} to version {}:", compared["to"]),
        None => format!("Version {}, the first kept:", compared["to"]),
    };
    if changes.is_empty() {
        said.push_str("\nNo passage changed.");
    }
    for change in changes {
        let prefixed = |sign: char, key: &str| -> String {
            text(&change[key])
                .lines()
                .map(|line| format!("\n{sign} {line}"))
                .collect()
        };
        said.push('\n');
        said.push_str(&match text(&change["change"]) {
            "added" => prefixed('+', "after"),
            "removed" => prefixed('-', "before"),
            "moved" => prefixed('~', "after"),
            _ => prefixed('-', "before") + &prefixed('+', "after"),
        });
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_waits_behind_others_is_not_said_to_wait_for_its_machine() {
        let off = json!({"waits": "server is offline since 14:05"});
        assert_eq!(
            kept(&off).unwrap(),
            "Kept here until its machine is back: server is offline since 14:05."
        );
        let queued = json!({"waits": "server has yet to take what was written before",
            "queued": true});
        assert_eq!(
            kept(&queued).unwrap(),
            "Kept here, sent in its turn: server has yet to take what was written before."
        );
        assert_eq!(kept(&json!({"changed": true})), None);
    }
}
