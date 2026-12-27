//! The memory of the work (`docs/memory.md`): what Flottille records itself from the events of
//! the core, with no agent and no token, the switches that turn it off globally or in a project,
//! and the methods that read it (`memory.list`, `memory.show`, `memory.settings`, `memory.set`);
//! the user's corrections are `memory_corrections`.
//!
//! The recorder follows the stored events from a cursor, as the notification centre does: one
//! that lags or a daemon that stops misses nothing, and its first start fills the last 30 days in
//! from what the store already holds.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use flottille_core::agent::Agent;
use flottille_core::memory::{
    BODY_MAX, Filter, NOTES_PER_AGENT, Recorded, Source, cut, quoted, title_of,
};
use flottille_core::paths::Paths;
use flottille_core::protocol::Event;
use flottille_core::store::{Store, now_ms};
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::{broadcast, watch};

use crate::daemon::Daemon;
use crate::projects::Failure;

pub(crate) mod digest;
mod stale;
use stale::files_of_commits;

/// How far back the first start fills the memory in.
const FILLED_DAYS: u64 = 30;
const DAY: u64 = 24 * 3_600_000;
/// What a report gives of itself to its session's entry.
const REPORT_CHARS: usize = 600;

/// The events the memory is made of, and the changes of its switches.
const EVENTS: &[&str] = &[
    "agent.created",
    "agent.titled",
    "agent.reported",
    "agent.ended",
    "agent.failed",
    "item.opened",
    "item.merged",
    "item.closed",
    "item.changed",
    "approval.decided",
    "agent.answered",
    SETTINGS_CHANGED,
];

const SETTINGS_CHANGED: &str = "memory.settings_changed";

/// Held while the recorder records and while a switch changes: a switch and the events around it
/// are read in their order.
static KEEPING: Mutex<()> = Mutex::new(());

fn file(paths: &Paths) -> PathBuf {
    paths.config.join("memory.toml")
}

/// What `memory.toml` says.
#[derive(Default)]
struct Settings {
    on: bool,
    /// The memory writer's model, as the user chose it or Flottille picked it.
    writer: Option<Writer>,
    keep: Keep,
}

/// How long the memory keeps its entries, and how many (`[keep]` of `memory.toml`,
/// `docs/memory.md`, "On disk"): this machine's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keep {
    /// The days a recorded entry is kept.
    pub recorded_days: u64,
    /// The days a written entry is kept; `None`: until the user removes it.
    pub written_days: Option<u64>,
    /// The entries a project keeps at most.
    pub entries: u64,
    /// The notes an agent, and a session, may take.
    pub notes: u64,
}

impl Default for Keep {
    fn default() -> Keep {
        Keep {
            recorded_days: 365,
            written_days: None,
            entries: 20_000,
            notes: NOTES_PER_AGENT,
        }
    }
}

/// The bounds of each setting of `[keep]`.
const KEEP_BOUNDS: [(&str, u64, u64); 4] = [
    ("recorded_days", 1, 3_650),
    ("written_days", 1, 3_650),
    ("entries", 100, 1_000_000),
    ("notes", 1, 200),
];

impl Keep {
    pub fn to_json(self) -> Value {
        json!({"recorded_days": self.recorded_days, "written_days": self.written_days,
            "entries": self.entries, "notes": self.notes})
    }

    fn set(&mut self, key: &str, value: u64) -> Result<(), String> {
        let Some((_, least, most)) = KEEP_BOUNDS.iter().find(|(name, ..)| *name == key) else {
            return Err(format!("unknown key `keep.{key}`"));
        };
        if !(*least..=*most).contains(&value) {
            return Err(format!("keep.{key} is {least} to {most}, not {value}"));
        }
        match key {
            "recorded_days" => self.recorded_days = value,
            "written_days" => self.written_days = Some(value),
            "entries" => self.entries = value,
            _ => self.notes = value,
        }
        Ok(())
    }
}

/// How long the memory keeps its entries, as `memory.toml` says; `None` when the file cannot be
/// used, so that nothing is cut by settings the user did not choose.
pub fn retention(paths: &Paths) -> Option<Keep> {
    settings(paths).ok().map(|settings| settings.keep)
}

/// The memory writer's provider, model and effort (`[writer]` of `memory.toml`): the memory's own,
/// never borrowed from another slot (`docs/memory.md`, "The memory writer").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Writer {
    pub provider: String,
    /// The provider's default model when none is named.
    pub model: Option<String>,
    /// The model's default effort when none is named.
    pub effort: Option<String>,
    /// Flottille picked it: the user never chose.
    pub picked: bool,
}

impl Writer {
    pub fn to_json(&self) -> Value {
        json!({"provider": self.provider, "model": self.model, "effort": self.effort,
            "picked": self.picked})
    }
}

/// What the comment above a writer Flottille picked says.
const PICKED: &str = "# Picked by Flottille as the memory writer: the smallest model of the first \
                      provider installed and signed in.\n# Change it with `flottille memory set \
                      --writer`.\n";

/// Whether the memory is on on this machine: `memory.toml`, on when there is none. A file that
/// cannot be read leaves it on.
pub fn is_on(paths: &Paths) -> bool {
    // The switch alone: a `[writer]` the daemon cannot take never turns the memory on.
    let Ok(text) = std::fs::read_to_string(file(paths)) else {
        return true;
    };
    let Ok(document) = text.parse::<toml_edit::DocumentMut>() else {
        return true;
    };
    document
        .get("on")
        .and_then(toml_edit::Item::as_bool)
        .unwrap_or(true)
}

/// The digest's size, in tokens (`digest` of `memory.toml`): [`digest::SIZE`] when the file says
/// none, or cannot be read.
pub fn digest_size(paths: &Paths) -> u64 {
    std::fs::read_to_string(file(paths))
        .ok()
        .and_then(|text| text.parse::<toml_edit::DocumentMut>().ok())
        .and_then(|document| document.get("digest").and_then(toml_edit::Item::as_integer))
        .and_then(|size| u64::try_from(size).ok())
        .filter(|size| *size <= digest::SIZE_MAX)
        .unwrap_or(digest::SIZE)
}

/// Whether the memory is on in `project`: on this machine, and in the project's file.
pub fn on_in(daemon: &Daemon, project: &str) -> bool {
    // A bot's record and its notes are of no project: they follow the memory of the machine.
    is_on(&daemon.paths) && (project.is_empty() || project_on(daemon, project).unwrap_or(false))
}

fn settings(paths: &Paths) -> Result<Settings, String> {
    let text = match std::fs::read_to_string(file(paths)) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Settings {
                on: true,
                ..Settings::default()
            });
        }
        Err(error) => return Err(format!("memory.toml: {error}")),
    };
    let document: toml_edit::DocumentMut = text
        .parse()
        .map_err(|error: toml_edit::TomlError| format!("memory.toml: {}", error.message()))?;
    let mut settings = Settings {
        on: true,
        ..Settings::default()
    };
    for (key, item) in document.iter() {
        match key {
            "on" => {
                settings.on = item
                    .as_bool()
                    .ok_or_else(|| "memory.toml: on: must be true or false".to_owned())?;
            }
            "writer" => settings.writer = Some(writer_of(item)?),
            "digest" => {
                item.as_integer()
                    .filter(|size| (0..=digest::SIZE_MAX as i64).contains(size))
                    .ok_or_else(|| {
                        format!("memory.toml: digest: 0 to {} tokens", digest::SIZE_MAX)
                    })?;
            }
            "keep" => settings.keep = keep_of(item)?,
            key => return Err(format!("memory.toml: unknown key `{key}`")),
        }
    }
    Ok(settings)
}

fn keep_of(item: &toml_edit::Item) -> Result<Keep, String> {
    let table = item
        .as_table_like()
        .ok_or_else(|| "memory.toml: keep is a table".to_owned())?;
    let mut keep = Keep::default();
    for (key, item) in table.iter() {
        let value = item
            .as_integer()
            .and_then(|value| u64::try_from(value).ok())
            .ok_or_else(|| format!("memory.toml: keep.{key} is a number"))?;
        keep.set(key, value)
            .map_err(|why| format!("memory.toml: {why}"))?;
    }
    Ok(keep)
}

fn writer_of(item: &toml_edit::Item) -> Result<Writer, String> {
    let refuse = |message: String| format!("memory.toml: {message}");
    let table = item
        .as_table_like()
        .ok_or_else(|| refuse("writer is a table".into()))?;
    let mut writer = Writer {
        provider: String::new(),
        model: None,
        effort: None,
        picked: false,
    };
    for (key, item) in table.iter() {
        let text = || {
            item.as_str()
                .map(str::to_owned)
                .ok_or_else(|| refuse(format!("writer.{key} is a text")))
        };
        match key {
            "provider" => writer.provider = text()?,
            "model" => writer.model = Some(text()?),
            "effort" => writer.effort = Some(text()?),
            "picked" => {
                writer.picked = item
                    .as_bool()
                    .ok_or_else(|| refuse("writer.picked is true or false".into()))?
            }
            key => return Err(refuse(format!("unknown key `writer.{key}`"))),
        }
    }
    if crate::providers::get(&writer.provider).is_none() {
        return Err(refuse(format!(
            "writer.provider: unknown provider `{}`",
            writer.provider
        )));
    }
    Ok(writer)
}

/// Rewrites `memory.toml` as `change` leaves it, under the lock of the switches; the file goes
/// when nothing is left in it.
fn edit(paths: &Paths, change: impl FnOnce(&mut toml_edit::DocumentMut)) -> Result<(), Failure> {
    let path = file(paths);
    let unavailable =
        |error: std::io::Error| Failure::new("unavailable", format!("memory.toml: {error}"));
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(unavailable(error)),
    };
    let mut document: toml_edit::DocumentMut =
        text.parse().map_err(|error: toml_edit::TomlError| {
            Failure::new(
                "invalid-config",
                format!("memory.toml: {}", error.message()),
            )
        })?;
    change(&mut document);
    if document.is_empty() {
        return match std::fs::remove_file(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(unavailable(error)),
            _ => Ok(()),
        };
    }
    std::fs::create_dir_all(&paths.config).map_err(unavailable)?;
    crate::providers::write_in_place(&path, &document.to_string()).map_err(unavailable)
}

fn writer_table(writer: &Writer) -> toml_edit::Item {
    let mut table = toml_edit::Table::new();
    table.insert("provider", toml_edit::value(writer.provider.clone()));
    if let Some(model) = &writer.model {
        table.insert("model", toml_edit::value(model.clone()));
    }
    if let Some(effort) = &writer.effort {
        table.insert("effort", toml_edit::value(effort.clone()));
    }
    if writer.picked {
        table.insert("picked", toml_edit::value(true));
    }
    toml_edit::Item::Table(table)
}

/// The memory writer's model: the one the user chose, or, while they never did, the smallest of
/// the first provider ready, picked and written once (`docs/memory.md`, "Its model"). `None`
/// while no provider is ready.
pub fn writer(daemon: &Daemon) -> Option<Writer> {
    let _keeping = KEEPING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let known = settings(&daemon.paths).ok()?;
    if let Some(writer) = known.writer {
        return Some(writer);
    }
    let providers = flottille_core::provider::Settings::load(&daemon.paths).unwrap_or_default();
    let (provider, model) = crate::providers::smallest_ready(&daemon.paths, &providers)?;
    let writer = Writer {
        provider: provider.to_owned(),
        model: Some(model.to_owned()),
        effort: None,
        picked: true,
    };
    let written = edit(&daemon.paths, |document| {
        let mut table = writer_table(&writer);
        if let Some(table) = table.as_table_mut() {
            let blank = if document.is_empty() { "" } else { "\n" };
            table.decor_mut().set_prefix(format!("{blank}{PICKED}"));
        }
        document.insert("writer", table);
    });
    match written {
        Err(failure) => {
            eprintln!(
                "flottille daemon: the memory writer's pick: {}",
                failure.message
            );
        }
        // Said once: the notice that opens the memory's tab hangs on it, as the compactor's.
        Ok(()) => {
            if let Err(error) = daemon.emit(SETTINGS_CHANGED, json!({"writer": writer.to_json()})) {
                eprintln!("flottille daemon: the memory writer's pick: {error}");
            }
        }
    }
    Some(writer)
}

/// Whether the memory is on in `project`, as its file says; `None` for a project there is none
/// of.
fn project_on(daemon: &Daemon, project: &str) -> Option<bool> {
    crate::projects::load_project(daemon, project)
        .ok()
        .map(|project| project.memory.on)
}

/// Follows the events until the daemon stops, and records what the memory is made of.
pub async fn run(daemon: Arc<Daemon>, mut stopping: watch::Receiver<bool>) {
    let Some(mut live) = daemon.live() else {
        return;
    };
    let kept = daemon.clone();
    let _ = crate::timings::spawn_blocking(move || keep(&kept)).await;
    loop {
        let wakes = tokio::select! {
            received = live.recv() => match received {
                Ok(event) => EVENTS.contains(&event.name.as_str()),
                // Events were missed: the store has them.
                Err(broadcast::error::RecvError::Lagged(_)) => true,
                Err(broadcast::error::RecvError::Closed) => return,
            },
            _ = async { let _ = stopping.wait_for(|stopping| *stopping).await; } => return,
        };
        if wakes {
            let kept = daemon.clone();
            let _ = crate::timings::spawn_blocking(move || keep(&kept)).await;
        }
    }
}

/// The switches as they were at each event of a batch: those of now, taken back to the first
/// change the batch holds of each.
struct Switches {
    global: bool,
    projects: HashMap<String, bool>,
}

impl Switches {
    fn at_start(daemon: &Daemon, events: &[Event]) -> Switches {
        let mut switches = Switches {
            global: is_on(&daemon.paths),
            projects: HashMap::new(),
        };
        let mut global_seen = false;
        for event in events.iter().filter(|event| event.name == SETTINGS_CHANGED) {
            let Some(was) = event.data["was"].as_bool() else {
                continue;
            };
            match event.data["project"].as_str() {
                None if !global_seen => {
                    switches.global = was;
                    global_seen = true;
                }
                Some(project) if !switches.projects.contains_key(project) => {
                    switches.projects.insert(project.to_owned(), was);
                }
                _ => {}
            }
        }
        switches
    }

    fn follow(&mut self, event: &Event) {
        let Some(on) = event.data["on"].as_bool() else {
            return;
        };
        match event.data["project"].as_str() {
            None => self.global = on,
            Some(project) => {
                self.projects.insert(project.to_owned(), on);
            }
        }
    }

    fn on_in(&mut self, daemon: &Daemon, project: &str) -> bool {
        if !self.global {
            return false;
        }
        if let Some(on) = self.projects.get(project) {
            return *on;
        }
        // A project there is none of any more records nothing.
        let on = project_on(daemon, project).unwrap_or(false);
        self.projects.insert(project.to_owned(), on);
        on
    }
}

/// The most events one batch of the recorder reads: a long backlog, or the first start's 30
/// days, is read and recorded a batch at a time, never whole.
const BATCH: usize = 500;

/// Records what the events since the last it saw are made of, a batch at a time. At its first
/// start, with no cursor, it starts 30 days back, each entry of an event up to then marked as
/// filled in. Called when an event that matters comes.
pub fn keep(daemon: &Arc<Daemon>) {
    while keep_batch(daemon) == Some(true) {}
}

/// Records one batch; whether more are waiting.
fn keep_batch(daemon: &Arc<Daemon>) -> Option<bool> {
    let _keeping = KEEPING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let (cursor, upto) = daemon
        .read(|store| Ok((store.memory_cursor()?, store.last_seq()?)))
        .ok()?;
    let (after, filled_upto) = match cursor {
        Some(cursor) => cursor,
        None => {
            let since = now_ms().saturating_sub(FILLED_DAYS * DAY);
            let first = daemon
                .read(|store| store.first_event_since(EVENTS, since))
                .ok()?;
            let after = first.map_or(upto, |seq| seq.saturating_sub(1));
            daemon
                .read(|store| store.set_memory_cursor(after, upto))
                .ok()?;
            (after, upto)
        }
    };
    let batch = daemon
        .read(|store| store.events_named_page(EVENTS, after, BATCH))
        .ok()?;
    let more = batch.len() == BATCH && batch.last().is_some_and(|last| last.seq < upto);
    // The switches as they were at the cursor: the first change after it says what they were.
    let changes = daemon
        .read(|store| store.events_named(&[SETTINGS_CHANGED], after))
        .ok()?;
    let mut switches = Switches::at_start(daemon, &changes);
    let mut done = match more {
        true => batch.last().map_or(upto, |last| last.seq),
        false => upto,
    };
    // An entry the store failed to write stops the recorder at its event: the next keep tries
    // again.
    'events: for event in batch.iter().filter(|event| event.seq <= upto) {
        if event.name == SETTINGS_CHANGED {
            switches.follow(event);
            continue;
        }
        let Ok(recorded) = daemon.read(|store| Ok(recorded_of(store, event))) else {
            done = event.seq - 1;
            break;
        };
        for mut recorded in recorded {
            if !switches.on_in(daemon, &recorded.project) {
                continue;
            }
            recorded.filled = event.seq <= filled_upto;
            files_of_commits(daemon, &mut recorded);
            let written = daemon
                .write(|store| Ok(((), store.record_memory(&recorded)?.map(|(_, event)| event))));
            if let Err(error) = written {
                eprintln!(
                    "flottille daemon: the memory of event {}: {error}",
                    event.seq
                );
                done = event.seq - 1;
                break 'events;
            }
        }
    }
    daemon
        .read(|store| store.set_memory_cursor(done.max(after), filled_upto))
        .ok()?;
    Some(more && done > after)
}

/// What `event` makes of the memory: nothing for most, one entry, or several (one ask answered
/// by a message answers each question waiting).
fn recorded_of(store: &Store, event: &Event) -> Vec<Recorded> {
    match event.name.as_str() {
        "agent.created" | "agent.titled" | "agent.reported" | "agent.ended" | "agent.failed" => {
            session(store, event).into_iter().collect()
        }
        "item.opened" | "item.merged" | "item.closed" | "item.changed" => {
            item(store, event).into_iter().collect()
        }
        "approval.decided" => request(store, event).into_iter().collect(),
        "agent.answered" => answers(store, event),
        _ => Vec::new(),
    }
}

/// Masked of the daemon's secrets and every token shaped like one: every text is, before it is
/// stored.
fn masked(text: &str) -> String {
    crate::forge::masked(text)
}

/// The session's own name: its title, or the first line of its first message.
fn name_of(agent: &Agent) -> String {
    let named = agent
        .title
        .clone()
        .or_else(|| {
            agent
                .brief
                .as_deref()
                .and_then(|brief| brief.lines().find(|line| !line.trim().is_empty()))
                .map(str::to_owned)
        })
        .unwrap_or_else(|| format!("Session {}", agent.id));
    title_of(&masked(&named))
}

/// The labels of a session's lines.
const SESSION_LINES: &[&str] = &["Started: ", "Reported: ", "Ended: ", "Failed: "];

/// The day of `at`, in UTC.
fn day(at: u64) -> String {
    Timestamp::from_millisecond(at as i64)
        .map(|at| at.strftime("%Y-%m-%d %H:%M UTC").to_string())
        .unwrap_or_default()
}

/// A root session's entry, as the event leaves it: one entry per session, its lines replaced as
/// it goes. A child records nothing: its parent read its report.
fn session(store: &Store, event: &Event) -> Option<Recorded> {
    let id = event.data["agent"].as_str()?;
    let agent = store.agent(id).ok()??;
    if agent.parent.is_some() || agent.depth > 0 {
        return None;
    }
    let key = format!("session:{id}");
    let known = store.recorded_memory(&agent.project, &key).ok()?;
    let mut lines: Vec<(String, String)> = known
        .as_ref()
        .map(|entry| {
            entry
                .body
                .lines()
                .filter_map(|line| {
                    SESSION_LINES
                        .iter()
                        .find(|label| line.starts_with(**label))
                        .map(|label| ((*label).to_owned(), line[label.len()..].to_owned()))
                })
                .collect()
        })
        .unwrap_or_default();
    fn set(lines: &mut Vec<(String, String)>, label: &str, text: String) {
        match lines.iter_mut().find(|(known, _)| known == label) {
            Some(line) => line.1 = text,
            None => lines.push((label.to_owned(), text)),
        }
    }
    let mut sources = vec![Source::new("session", id)];
    match event.name.as_str() {
        "agent.created" => {
            let place = match &agent.workspace {
                Some(workspace) => {
                    let found = store.workspace(&agent.project, workspace).ok().flatten();
                    if let Some(ticket) = found.as_ref().and_then(|w| w.ticket.clone()) {
                        sources.push(Source::new("ticket", ticket));
                    }
                    match found {
                        Some(found) => {
                            format!("in workspace {workspace} (branch {})", found.branch)
                        }
                        None => format!("in workspace {workspace}"),
                    }
                }
                None => "in the project folder".to_owned(),
            };
            set(
                &mut lines,
                "Started: ",
                masked(&format!("{} {place}", day(event.at))),
            );
        }
        // Words that waited while it reported again are not its last report.
        "agent.reported" if crate::late_words::overtaken(store, event) => {}
        "agent.reported" => {
            let text = event.data["text"].as_str().unwrap_or_default();
            let text = cut(&masked(text), REPORT_CHARS).replace('\n', " ");
            set(&mut lines, "Reported: ", text);
        }
        "agent.ended" | "agent.failed" => {
            let label = match event.name.as_str() {
                "agent.ended" => "Ended: ",
                _ => "Failed: ",
            };
            let reason = event.data["reason"].as_str().unwrap_or("no reason given");
            set(&mut lines, label, masked(reason).replace('\n', " "));
        }
        _ => {}
    }
    if lines.is_empty() {
        // A title given to a session whose start was not recorded: nothing to say yet.
        set(&mut lines, "Started: ", day(agent.created_at));
    }
    if let Some(launcher) = &agent.launched_by {
        sources.push(Source::new("session", launcher.clone()));
    }
    let has = |label: &str| lines.iter().any(|(known, _)| known == label);
    let state = if has("Failed: ") {
        "failed"
    } else if has("Ended: ") {
        "ended"
    } else if has("Reported: ") {
        "reported"
    } else {
        "started"
    };
    let body = lines
        .iter()
        .map(|(label, text)| format!("{label}{}", text.trim_end()))
        .collect::<Vec<_>>()
        .join("\n");
    Some(Recorded {
        project: agent.project.clone(),
        kind: "session".into(),
        key,
        at: match event.name.as_str() {
            "agent.titled" => known.map_or(event.at, |entry| entry.at),
            _ => event.at,
        },
        title: format!("\"{}\" {state}", name_of(&agent)),
        body: cut(&body, BODY_MAX),
        outside: Vec::new(),
        sources,
        filled: false,
        files: Value::Null,
        commits: Value::Null,
    })
}

/// How a pull request or a ticket is named in its project: `#212` (`api#212` in a project of
/// several repositories), or its Jira key.
fn item_ref(source: &str, repository: &str, key: &str) -> String {
    match (source, repository) {
        ("jira", _) => key.to_owned(),
        (_, "" | ".") => format!("#{key}"),
        (_, repository) => format!("{repository}#{key}"),
    }
}

/// When the forge says the item last changed, unless that is later than Flottille read it.
fn item_at(item: Option<&flottille_core::item::Item>, read: u64) -> u64 {
    item.and_then(|item| item.updated_at.as_deref())
        .and_then(|at| at.parse::<Timestamp>().ok())
        .map(|at| at.as_millisecond().max(0) as u64)
        .filter(|at| *at <= read)
        .unwrap_or(read)
}

/// A pull request opened, merged or closed unmerged; a ticket closed or reopened.
fn item(store: &Store, event: &Event) -> Option<Recorded> {
    let data = &event.data;
    let (project, kind, source, repository, key) = (
        data["project"].as_str()?,
        data["kind"].as_str()?,
        data["source"].as_str().unwrap_or_default(),
        data["repository"].as_str().unwrap_or_default(),
        data["key"].as_str()?,
    );
    let named = item_ref(source, repository, key);
    let title = title_of(&masked(data["title"].as_str().unwrap_or_default()));
    let found = store.item(project, kind, repository, key).ok().flatten();
    let reopened = event.name == "item.changed"
        && data["changes"]["state"]["from"] == "closed"
        && data["changes"]["state"]["to"] == "open";
    // An item first seen already merged or closed is recorded as it is now.
    let what = match (kind, event.name.as_str()) {
        ("pull", "item.opened") if data["state"] == "merged" => "Merged",
        ("pull", "item.opened") if data["state"] == "closed" => "Closed",
        ("pull", "item.opened") => "Opened",
        ("ticket", "item.opened") if data["state"] == "closed" => "Closed",
        ("pull", "item.merged") => "Merged",
        ("pull", "item.closed") => "Closed",
        ("ticket", "item.closed") => "Closed",
        ("ticket", "item.changed") if reopened => "Reopened",
        _ => return None,
    };
    let details = found.as_ref().map(|item| &item.details);
    let detail = |name: &str| {
        details
            .and_then(|details| details[name].as_str())
            .map(str::to_owned)
    };
    let mut sources = vec![Source::new(kind, named.clone())];
    let mut body = Vec::new();
    // The forge's title in quotes it cannot step out of: it is text from outside.
    let mut title = format!("{what} {named} {}", quoted(&title));
    let mut commits = Value::Null;
    if kind == "pull" {
        let base = detail("base");
        let head = detail("head");
        match (what, &base) {
            ("Merged", Some(base)) => title.push_str(&format!(" into {base}")),
            ("Closed", _) => title.push_str(" unmerged"),
            _ => {}
        }
        if let Some(base) = &base {
            body.push(format!("Base: {base}"));
        }
        if let Some(head) = &head {
            body.push(format!("Branch: {head}"));
            for session in sessions_of_branch(store, project, head) {
                sources.push(Source::new("session", session));
            }
        }
        if let Some(commit) = detail("head_commit") {
            body.push(format!("Head commit: {commit}"));
        }
        // What the merge made is what the entry was true at; its files are read from it.
        if let ("Merged", Some(merge)) = (what, detail("merge_commit")) {
            body.push(format!("Merge commit: {merge}"));
            let path = match repository {
                "" => ".",
                path => path,
            };
            commits = json!({ path: merge });
        }
    }
    if let Some(url) = found.as_ref().and_then(|item| item.url.clone()) {
        body.push(format!("Link: {url}"));
    }
    Some(Recorded {
        project: project.to_owned(),
        kind: kind.to_owned(),
        key: format!("{kind}:{source}:{repository}:{key}"),
        at: match what {
            "Opened" | "Reopened" => event.at,
            _ => item_at(found.as_ref(), event.at),
        },
        title: title_of(&title),
        body: cut(&masked(&body.join("\n")), BODY_MAX),
        outside: vec!["title".into()],
        sources,
        filled: false,
        files: Value::Null,
        commits,
    })
}

/// The root sessions that work, or worked, in the workspace of `project` on `branch`.
fn sessions_of_branch(store: &Store, project: &str, branch: &str) -> Vec<String> {
    let Ok(branches) = store.workspace_branches(Some(project)) else {
        return Vec::new();
    };
    let mut sessions = Vec::new();
    for ((_, workspace), (on, _)) in branches {
        if on == branch {
            sessions.extend(
                store
                    .roots_in_workspace(project, &workspace)
                    .unwrap_or_default(),
            );
        }
    }
    sessions.sort();
    sessions
}

/// What the user denied, or allowed against the strong warning.
fn request(store: &Store, event: &Event) -> Option<Recorded> {
    if event.data["by"] != "user" {
        return None;
    }
    let number = event.data["number"].as_u64()?;
    let request = store.request(number).ok()??;
    let what = match (event.data["decision"].as_str()?, request.base) {
        ("deny", _) => "Denied",
        ("once", true) => "Allowed against the strong warning",
        _ => return None,
    };
    let agent = store.agent(&request.agent).ok()??;
    let asked = match request.says.first() {
        Some(says) => says.clone(),
        None => {
            let arguments: Vec<String> = request
                .shown
                .as_object()
                .map(|shown| {
                    shown
                        .values()
                        .filter_map(|value| value.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            format!("{} {}", request.tool, arguments.join(" "))
        }
    };
    let mut body: Vec<String> = request
        .reasons
        .iter()
        .map(|reason| format!("Held: {reason}"))
        .collect();
    body.push(format!("Request #{number}, asked by {}", agent.id));
    let mut sources = vec![
        Source::new("request", number.to_string()),
        Source::new("session", agent.id.clone()),
    ];
    if let Some(root) = root_of(store, &agent)
        && root != agent.id
    {
        sources.push(Source::new("session", root));
    }
    Some(Recorded {
        project: agent.project.clone(),
        kind: "request".into(),
        key: format!("request:{number}"),
        at: event.at,
        title: title_of(&masked(&format!("{what}: {}", asked.trim()))),
        body: cut(&masked(&body.join("\n")), BODY_MAX),
        outside: Vec::new(),
        sources,
        filled: false,
        files: Value::Null,
        commits: Value::Null,
    })
}

/// The root of the tree `agent` is of.
fn root_of(store: &Store, agent: &Agent) -> Option<String> {
    let mut at = agent.clone();
    for _ in 0..64 {
        match &at.parent {
            None => return Some(at.id),
            Some(parent) => at = store.agent(parent).ok()??,
        }
    }
    None
}

/// The questions of an `agent.asked` event, each with its options' labels.
fn questions_of(asked: &Value) -> Vec<String> {
    match asked["questions"].as_array() {
        Some(questions) => questions
            .iter()
            .filter_map(|question| question["question"].as_str().map(str::to_owned))
            .collect(),
        None => asked["question"]
            .as_str()
            .map(str::to_owned)
            .into_iter()
            .collect(),
    }
}

/// The user's answer of one question: the options chosen, then their words.
fn answer_text(answer: &Value) -> String {
    let mut parts: Vec<String> = answer["choices"]
        .as_array()
        .map(|choices| {
            choices
                .iter()
                .filter_map(|choice| choice.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    if let Some(text) = answer["text"]
        .as_str()
        .filter(|text| !text.trim().is_empty())
    {
        parts.push(text.trim().to_owned());
    }
    parts.join("; ")
}

fn answer_entry(agent: &Agent, asked: &Event, answers: &[String], at: u64) -> Recorded {
    let questions = questions_of(&asked.data);
    let title = questions
        .first()
        .and_then(|question| question.lines().next())
        .unwrap_or("A question");
    let body: Vec<String> = questions
        .iter()
        .enumerate()
        .map(|(n, question)| {
            let answer = answers.get(n).or(answers.last()).map_or("", String::as_str);
            format!("{} → \"{}\"", question.trim(), answer.trim())
        })
        .collect();
    Recorded {
        project: agent.project.clone(),
        kind: "answer".into(),
        key: format!("answer:{}", asked.seq),
        at,
        title: title_of(&masked(title)),
        body: cut(&masked(&body.join("\n")), BODY_MAX),
        outside: Vec::new(),
        sources: vec![Source::new("session", agent.id.clone())],
        filled: false,
        files: Value::Null,
        commits: Value::Null,
    }
}

/// The user's answers to an `ask`: those given from its card, or, when a message of the user's
/// answered the questions waiting, that message for each.
fn answers(store: &Store, event: &Event) -> Vec<Recorded> {
    let data = &event.data;
    if data.get("why").is_some_and(|why| !why.is_null()) {
        return Vec::new();
    }
    let Some(id) = data["agent"].as_str() else {
        return Vec::new();
    };
    let Ok(Some(agent)) = store.agent(id) else {
        return Vec::new();
    };
    // Asks a message of the user's answered, which each names; those answered from a card were
    // recorded as it was sent.
    if let Some(all) = data["answered"].as_array().filter(|all| !all.is_empty()) {
        return all
            .iter()
            .flat_map(|one| {
                let mut event = event.clone();
                event.data = one.clone();
                answers(store, &event)
            })
            .collect();
    }
    if let Some(asked) = data["asked"].as_u64() {
        let Ok(Some(asked)) = store.event_numbered(asked) else {
            return Vec::new();
        };
        if let Some(message) = data["message"].as_str() {
            let Ok(Some(message)) = store.delivery(message) else {
                return Vec::new();
            };
            let said = message.body.trim().to_owned();
            return vec![answer_entry(&agent, &asked, &[said], event.at)];
        }
        // Its cross says nothing to remember.
        if flottille_core::question::closed(&flottille_core::question::answers_of(data)) {
            return Vec::new();
        }
        let answers: Vec<String> = data["answers"]
            .as_array()
            .map(|answers| answers.iter().map(answer_text).collect())
            .unwrap_or_default();
        return vec![answer_entry(&agent, &asked, &answers, event.at)];
    }
    // A message answered what was asked since the last answer: the user's last message given
    // before this event that is not an answer from a card.
    let Ok(answered) = store.last_agent_events(id, "agent.answered", 16) else {
        return Vec::new();
    };
    let since = answered
        .iter()
        .find(|earlier| earlier.seq < event.seq && earlier.data["asked"].is_null())
        .map_or(0, |earlier| earlier.seq);
    let Ok(asks) = store.last_agent_events(id, "agent.asked", 16) else {
        return Vec::new();
    };
    let message = store
        .last_deliveries_of(id, "user", 16)
        .unwrap_or_default()
        .into_iter()
        .find(|delivery| {
            delivery.created_at <= event.at
                && flottille_core::question::answered_ask(&delivery.id).is_none()
        });
    let Some(message) = message else {
        return Vec::new();
    };
    asks.iter()
        .rev()
        .filter(|ask| ask.seq > since && ask.seq < event.seq && ask.data["to"] == "user")
        .filter(|ask| {
            store
                .recorded_memory(&agent.project, &format!("answer:{}", ask.seq))
                .is_ok_and(|known| known.is_none())
        })
        .map(|ask| answer_entry(&agent, ask, &[message.body.trim().to_owned()], event.at))
        .collect()
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct List {
    project: Option<String>,
    /// A bot's own memory, which no other list holds.
    bot: Option<String>,
    scope: Option<String>,
    words: Option<String>,
    since: Option<String>,
    until: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    ticket: Option<String>,
    pull: Option<String>,
    file: Option<String>,
    session: Option<String>,
    /// Who wrote it: `flottille`, `writer` or `user`.
    by: Option<String>,
    state: Option<String>,
    limit: Option<usize>,
    cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Show {
    id: String,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Asked {
    project: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    project: Option<String>,
    on: Option<bool>,
    /// The project's private words, in place of those before.
    private: Option<Vec<String>>,
    /// The memory writer's model; this machine's, never a project's.
    writer: Option<WriterAsked>,
    /// The digest's size in tokens, 0 for none; this machine's, never a project's.
    digest: Option<u64>,
    /// How long the memory keeps its entries; this machine's. `written_days` 0: until removed.
    keep: Option<HashMap<String, u64>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WriterAsked {
    provider: String,
    model: Option<String>,
    effort: Option<String>,
}

/// An instant of `memory.list`: a day (`2026-11-01`, its start in UTC; with `end`, the start of
/// the next) or an instant (`2026-11-12T13:00Z`), in milliseconds.
pub(crate) fn instant(text: &str, end: bool) -> Result<u64, Failure> {
    if let Ok(day) = text.parse::<jiff::civil::Date>() {
        let day = if end {
            day.tomorrow()
                .map_err(|error| Failure::new("invalid-params", error.to_string()))?
        } else {
            day
        };
        let at = day
            .to_zoned(jiff::tz::TimeZone::UTC)
            .map_err(|error| Failure::new("invalid-params", error.to_string()))?;
        return Ok(at.timestamp().as_millisecond().max(0) as u64);
    }
    let at: Timestamp = text.parse().map_err(|_| {
        Failure::new(
            "invalid-params",
            format!("{text} is neither a day (2026-11-01) nor an instant (2026-11-12T13:00Z)"),
        )
    })?;
    Ok(at.as_millisecond().max(0) as u64)
}

fn params<T: for<'a> Deserialize<'a> + Default>(params: Value) -> Result<T, Failure> {
    match params {
        Value::Null => Ok(T::default()),
        params => Ok(serde_json::from_value(params)?),
    }
}

fn settings_of(daemon: &Daemon, project: Option<&str>) -> Result<Value, Failure> {
    let waiting = daemon.read(|store| store.memory_notes(project))?.len();
    let keep = settings(&daemon.paths)
        .map_err(|why| Failure::new("invalid-config", why))?
        .keep;
    let mut answer = json!({"on": is_on(&daemon.paths),
        "writer": writer(daemon).map(|writer| writer.to_json()),
        "notes_waiting": waiting, "keep": keep.to_json(),
        "digest": digest_size(&daemon.paths)});
    if let Some(project) = project {
        let found = crate::projects::load_project(daemon, project)?;
        answer["project"] =
            json!({"name": found.name, "on": found.memory.on, "private": found.memory.private});
    }
    Ok(answer)
}

/// Answers a `memory.*` request of the user's, `memory.list` and `memory.show` each entry with
/// its stale mark, read from git.
pub async fn read(daemon: Arc<Daemon>, method: &str, asked: Value) -> Result<Value, Failure> {
    let mut answer = call(&daemon, method, asked)?;
    match method {
        "memory.list" => {
            if let Some(entries) = answer["entries"].as_array_mut() {
                stale::mark_all(&daemon, entries).await;
            }
        }
        "memory.show" if answer.get("entry").is_some() => {
            stale::mark_all(&daemon, std::slice::from_mut(&mut answer["entry"])).await;
        }
        _ => {}
    }
    Ok(answer)
}

/// Answers a `memory.*` request of the user's.
pub fn call(daemon: &Arc<Daemon>, method: &str, asked: Value) -> Result<Value, Failure> {
    match method {
        "memory.list" => {
            let asked: List = params(asked)?;
            if let Some(project) = &asked.project {
                crate::projects::load_project(daemon, project)?;
            }
            if let Some(bot) = &asked.bot
                && !crate::bots::is_bot(daemon, bot)
            {
                return Err(Failure::new("not-found", format!("there is no bot {bot}")));
            }
            if let Some(scope) = &asked.scope
                && !matches!(scope.as_str(), "project" | "global" | "bot" | "both")
            {
                return Err(Failure::new(
                    "invalid-params",
                    format!("scope is project, global, bot or both, not {scope}"),
                ));
            }
            let all_states = match asked.state.as_deref() {
                None | Some("current") => false,
                Some("all") => true,
                Some(other) => {
                    return Err(Failure::new(
                        "invalid-params",
                        format!("state is current or all, not {other}"),
                    ));
                }
            };
            // A bot's list is its own memory alone, unless a scope says more.
            let scope = match (&asked.bot, &asked.project, asked.scope) {
                (Some(_), None, None) => Some("bot".to_owned()),
                (_, _, scope) => scope,
            };
            let filter = Filter {
                project: asked.project,
                projects: Vec::new(),
                bot: asked.bot,
                scope,
                kind: asked.kind,
                words: asked.words,
                since: asked
                    .since
                    .as_deref()
                    .map(|at| instant(at, false))
                    .transpose()?,
                until: asked
                    .until
                    .as_deref()
                    .map(|at| instant(at, true))
                    .transpose()?,
                ticket: asked.ticket,
                pull: asked.pull,
                branch: None,
                file: asked.file,
                session: asked.session,
                by: asked.by,
                all_states,
                limit: asked.limit.unwrap_or_default(),
                cursor: asked.cursor,
            };
            if let Some(by) = &filter.by
                && !matches!(by.as_str(), "flottille" | "writer" | "user")
            {
                return Err(Failure::new(
                    "invalid-params",
                    format!("by is flottille, writer or user, not {by}"),
                ));
            }
            let refused = |error: flottille_core::Error| match error {
                flottille_core::Error::Refused(why) => Failure::new("invalid-params", why),
                error => Failure::from(error),
            };
            // Every page's count, said with the first: what the list's count says.
            let total = match &filter.cursor {
                None => Some(
                    daemon
                        .read(|store| store.memory_entries_count(&filter))
                        .map_err(refused)?,
                ),
                Some(_) => None,
            };
            let (entries, cursor) = daemon
                .read(|store| store.memory_entries(&filter))
                .map_err(refused)?;
            let mut entries: Vec<Value> = entries.iter().map(|entry| entry.to_json()).collect();
            hub_said(daemon, &mut entries);
            let mut listed = json!({"entries": entries, "cursor": cursor});
            if let Some(total) = total {
                listed["total"] = json!(total);
            }
            Ok(listed)
        }
        "memory.show" => {
            let asked: Show = serde_json::from_value(asked)?;
            if asked.id.starts_with("N-") {
                let note = crate::memory_writer::became(daemon, &asked.id)?.ok_or_else(|| {
                    Failure::new(
                        "not-found",
                        format!(
                            "no note {}, or it ended too long ago for its end to be kept",
                            asked.id
                        ),
                    )
                })?;
                return Ok(json!({"note": note}));
            }
            // An id the user moved to the other scope leads to the entry it is now.
            let (entry, moved) = daemon.read(|store| {
                if let Some(entry) = store.memory_entry(&asked.id)? {
                    return Ok((Some(entry), false));
                }
                let now = store.memory_moved_to(&asked.id)?;
                Ok((
                    now.map(|id| store.memory_entry(&id)).transpose()?.flatten(),
                    true,
                ))
            })?;
            let entry =
                entry.ok_or_else(|| Failure::new("not-found", format!("no entry {}", asked.id)))?;
            let revisions = daemon.read(|store| store.memory_revisions(&entry.id))?;
            let mut shown = json!({"entry": entry.to_json(), "revisions": revisions});
            hub_said(daemon, std::slice::from_mut(&mut shown["entry"]));
            if moved {
                shown["moved_from"] = json!(asked.id);
            }
            Ok(shown)
        }
        "memory.settings" => {
            let asked: Asked = params(asked)?;
            settings_of(daemon, asked.project.as_deref())
        }
        "memory.set" => {
            let asked: Set = serde_json::from_value(asked)?;
            set(daemon, asked)
        }
        "memory.notes" => {
            let asked: Asked = params(asked)?;
            crate::memory_writer::notes(daemon, asked.project.as_deref())
        }
        "memory.file_now" => {
            let _: Asked = params(asked)?;
            crate::memory_writer::file_now(daemon)
        }
        _ => crate::memory_corrections::call(daemon, method, asked),
    }
}

/// Says, on each global entry, whether the hub has it (`hub`, `docs/protocol.md`): read only when
/// one is listed, and only with a hub.
fn hub_said(daemon: &Arc<Daemon>, entries: &mut [Value]) {
    if !entries.iter().any(|entry| entry["scope"] == "global") {
        return;
    }
    let states = crate::memory_hub::hub_states(daemon);
    for entry in entries
        .iter_mut()
        .filter(|entry| entry["scope"] == "global")
    {
        let state = entry["id"]
            .as_str()
            .and_then(|id| states.as_ref()?.get(id).cloned());
        entry["hub"] = state.unwrap_or(Value::Null);
    }
}

/// Turns the memory on or off, on this machine or in a project: what is recorded follows from
/// the events after the change, and the entries stay. Sets the memory writer's model.
fn set(daemon: &Arc<Daemon>, asked: Set) -> Result<Value, Failure> {
    if asked.on.is_none()
        && asked.writer.is_none()
        && asked.private.is_none()
        && asked.digest.is_none()
        && asked.keep.is_none()
    {
        return Err(Failure::new(
            "invalid-params",
            "say on, a project's private words (private), the memory writer's model (writer), how \
             long it keeps (keep), or the digest's size (digest)",
        ));
    }
    if let Some(size) = asked.digest {
        if asked.project.is_some() {
            return Err(Failure::new(
                "invalid-params",
                "the digest's size is this machine's, never a project's: set it without project",
            ));
        }
        set_digest(daemon, size)?;
    }
    if let Some(keep) = asked.keep {
        if asked.project.is_some() {
            return Err(Failure::new(
                "invalid-params",
                "how long the memory keeps is this machine's, never a project's: set it without \
                 project",
            ));
        }
        set_keep(daemon, keep)?;
    }
    if let Some(private) = asked.private {
        let Some(project) = asked.project.as_deref() else {
            return Err(Failure::new(
                "invalid-params",
                "private words are a project's: set them with project",
            ));
        };
        set_private(daemon, project, private)?;
    }
    if let Some(writer) = asked.writer {
        if asked.project.is_some() {
            return Err(Failure::new(
                "invalid-params",
                "the memory writer is this machine's, never a project's: set it without project",
            ));
        }
        set_writer(daemon, writer)?;
    }
    if let Some(on) = asked.on {
        switch(daemon, asked.project.as_deref(), on)?;
    }
    settings_of(daemon, asked.project.as_deref())
}

fn set_digest(daemon: &Arc<Daemon>, size: u64) -> Result<(), Failure> {
    if size > digest::SIZE_MAX {
        return Err(Failure::new(
            "invalid-params",
            format!("digest is 0 to {} tokens, not {size}", digest::SIZE_MAX),
        ));
    }
    {
        let _keeping = KEEPING
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        settings(&daemon.paths).map_err(|why| Failure::new("invalid-config", why))?;
        edit(&daemon.paths, |document| match size {
            digest::SIZE => {
                document.remove("digest");
            }
            size => {
                document.insert("digest", toml_edit::value(size as i64));
            }
        })?;
    }
    daemon
        .emit(SETTINGS_CHANGED, json!({"digest": size}))
        .map_err(|error| Failure::new("unavailable", error.to_string()))?;
    Ok(())
}

fn set_keep(daemon: &Arc<Daemon>, asked: HashMap<String, u64>) -> Result<(), Failure> {
    let keep = {
        let _keeping = KEEPING
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut keep = settings(&daemon.paths)
            .map_err(|why| Failure::new("invalid-config", why))?
            .keep;
        for (key, value) in &asked {
            match (key.as_str(), value) {
                ("written_days", 0) => keep.written_days = None,
                (key, value) => keep
                    .set(key, *value)
                    .map_err(|why| Failure::new("invalid-params", why))?,
            }
        }
        edit(&daemon.paths, |document| {
            let mut table = toml_edit::Table::new();
            let default = Keep::default();
            let values = [
                ("recorded_days", keep.recorded_days, default.recorded_days),
                ("entries", keep.entries, default.entries),
                ("notes", keep.notes, default.notes),
            ];
            for (name, value, default) in values {
                if value != default {
                    table.insert(name, toml_edit::value(value as i64));
                }
            }
            if let Some(days) = keep.written_days {
                table.insert("written_days", toml_edit::value(days as i64));
            }
            match table.is_empty() {
                true => {
                    document.remove("keep");
                }
                false => {
                    document.insert("keep", toml_edit::Item::Table(table));
                }
            }
        })?;
        keep
    };
    daemon
        .emit(SETTINGS_CHANGED, json!({"keep": keep.to_json()}))
        .map_err(|error| Failure::new("unavailable", error.to_string()))?;
    Ok(())
}

fn set_writer(daemon: &Arc<Daemon>, asked: WriterAsked) -> Result<(), Failure> {
    if crate::providers::get(&asked.provider).is_none() {
        return Err(Failure::new(
            "invalid-params",
            format!("there is no provider {}", asked.provider),
        ));
    }
    if let Some(why) = crate::providers::lacks(daemon, &asked.provider, asked.model.as_deref()) {
        return Err(Failure::new("invalid-params", why));
    }
    let writer = Writer {
        provider: asked.provider,
        model: asked.model,
        effort: asked.effort,
        picked: false,
    };
    {
        let _keeping = KEEPING
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        settings(&daemon.paths).map_err(|why| Failure::new("invalid-config", why))?;
        edit(&daemon.paths, |document| {
            document.insert("writer", writer_table(&writer));
        })?;
    }
    daemon
        .emit(SETTINGS_CHANGED, json!({"writer": writer.to_json()}))
        .map_err(|error| Failure::new("unavailable", error.to_string()))?;
    Ok(())
}

/// Sets the private words of `project` (`[memory] private`), each once, trimmed: the words a
/// global entry may not name (`docs/memory.md`, "Global or project").
fn set_private(daemon: &Arc<Daemon>, project: &str, words: Vec<String>) -> Result<(), Failure> {
    let mut kept: Vec<String> = Vec::new();
    for word in words {
        let word = word.trim();
        if word.is_empty() || word.chars().count() > 100 || word.chars().any(char::is_control) {
            return Err(Failure::new(
                "invalid-params",
                "a private word is one line of 100 characters at most",
            ));
        }
        if !kept.iter().any(|known| known.eq_ignore_ascii_case(word)) {
            kept.push(word.to_owned());
        }
    }
    let _keeping = KEEPING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    crate::projects::rewrite(daemon, project, |_, document| {
        if kept.is_empty() {
            if let Some(table) = document
                .get_mut("memory")
                .and_then(toml_edit::Item::as_table_like_mut)
            {
                table.remove("private");
                if table.is_empty() {
                    document.remove("memory");
                }
            }
            return Ok(());
        }
        if !document
            .get("memory")
            .is_some_and(toml_edit::Item::is_table)
        {
            document.insert("memory", toml_edit::Item::Table(Default::default()));
        }
        document["memory"]["private"] = toml_edit::value(kept.iter().collect::<toml_edit::Array>());
        Ok(())
    })?;
    daemon
        .emit(
            SETTINGS_CHANGED,
            json!({"project": project, "private": kept}),
        )
        .map_err(|error| Failure::new("unavailable", error.to_string()))?;
    Ok(())
}

fn switch(daemon: &Arc<Daemon>, project: Option<&str>, on: bool) -> Result<(), Failure> {
    let _keeping = KEEPING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let was = match project {
        None => {
            let was = settings(&daemon.paths)
                .map_err(|why| Failure::new("invalid-config", why))?
                .on;
            edit(&daemon.paths, |document| match on {
                true => {
                    document.remove("on");
                }
                false => {
                    document.insert("on", toml_edit::value(false));
                }
            })?;
            was
        }
        Some(project) => {
            let mut was = true;
            crate::projects::rewrite(daemon, project, |project, document| {
                was = project.memory.on;
                match on {
                    true => {
                        if let Some(table) = document
                            .get_mut("memory")
                            .and_then(toml_edit::Item::as_table_like_mut)
                        {
                            table.remove("on");
                            if table.is_empty() {
                                document.remove("memory");
                            }
                        }
                    }
                    false => {
                        if !document
                            .get("memory")
                            .is_some_and(toml_edit::Item::is_table)
                        {
                            document.insert("memory", toml_edit::Item::Table(Default::default()));
                        }
                        document["memory"]["on"] = toml_edit::value(false);
                    }
                }
                Ok(())
            })?;
            was
        }
    };
    if was != on {
        daemon
            .emit(
                SETTINGS_CHANGED,
                json!({"project": project, "on": on, "was": was}),
            )
            .map_err(|error| Failure::new("unavailable", error.to_string()))?;
        // The tool `memory` comes and goes with the switch (`docs/tools.md`, "When the tools
        // change"); a project's own file announces its change itself.
        if project.is_none() {
            crate::projects::tools_changed(daemon);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths_in(dir: &std::path::Path) -> Paths {
        Paths {
            runtime: dir.join("runtime"),
            state: dir.join("state"),
            config: dir.join("config"),
            data: dir.join("data"),
        }
    }

    #[test]
    fn an_invalid_writer_leaves_the_memory_off_as_the_file_says() {
        let dir = tempfile::tempdir().unwrap();
        let paths = paths_in(dir.path());
        std::fs::create_dir_all(&paths.config).unwrap();
        std::fs::write(
            file(&paths),
            "on = false\n[writer]\nprovider = \"nowhere\"\n",
        )
        .unwrap();
        assert!(
            !is_on(&paths),
            "the switch is read whatever the writer says"
        );
        std::fs::write(file(&paths), "on = false\nwriter = 3\n").unwrap();
        assert!(!is_on(&paths));
        // A file that cannot be read at all leaves it on, as before.
        std::fs::write(file(&paths), "on = [").unwrap();
        assert!(is_on(&paths));
    }
}
