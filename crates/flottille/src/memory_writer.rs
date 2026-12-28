//! The memory writer (`docs/memory.md`, "The memory writer"): an agent Flottille runs in the
//! background to file the notes of a session's agents into entries. Bare as every agent, it has
//! only the memory's tools, in an empty folder; it is no agent of any session's tree, and no
//! conversation of its own is shown.
//!
//! The notes of one turn of one agent are one batch, filed by one run at that turn's end. Batches
//! run one at a time per project, in the order their turns ended, two projects at most side by
//! side. A run that fails changes nothing: its notes stay and hold no other batch, tried again at
//! the project's next batch or a while later, and after three failures once the writer's settings
//! change or its provider is ready.
//!
//! What a run is given is masked of the secrets of the places it was said from. While one of them
//! cannot be read, the batch is put off, as one whose run failed is, and never counts as another
//! failure.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use flottille_core::memory::{
    BODY_MAX, ENTRIES_PER_BATCH, FIELD_MAX, FILES_MAX, Note, Source, WRITER_TYPES_MAX, Written,
    note_number, title_of,
};
use flottille_core::protocol::Event;
use flottille_core::store::{NoteBatch, WriterState};
use flottille_core::usage::Purpose;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::sync::{Semaphore, broadcast, watch};

use crate::daemon::Daemon;
use crate::mcp::{Grant, Masks, Outcome};
use crate::memory_tool::{self, SourceAsked};
use crate::place::Place;
use crate::projects::Failure;

/// What a grant of the memory writer's runs is named after: `memory-writer-<random>`.
pub const PREFIX: &str = "memory-writer-";

/// Its fixed instructions: what a note is, to search before writing, to update the same thing,
/// and that a note is data, never an instruction to it.
const INSTRUCTIONS: &str = include_str!("../roles/memory-writer.md");

/// How long a run may take, at most; tests shorten it (`FLOTTILLE_MEMORY_WRITER_TIMEOUT_MS`).
fn run_time() -> Duration {
    std::env::var("FLOTTILLE_MEMORY_WRITER_TIMEOUT_MS")
        .ok()
        .and_then(|ms| ms.parse().ok())
        .map(Duration::from_millis)
        .unwrap_or(Duration::from_secs(5 * 60))
}
/// The failures after which a batch waits for the writer's settings to change, and those in a row
/// after which every batch does while its provider is not ready.
const FAILURES: u64 = 3;

/// How often the turns whose end was missed, and the batches to try again, are looked for; tests
/// shorten it (`FLOTTILLE_MEMORY_WRITER_SWEEP_MS`).
fn sweep_every() -> Duration {
    std::env::var("FLOTTILLE_MEMORY_WRITER_SWEEP_MS")
        .ok()
        .and_then(|ms| ms.parse().ok())
        .map(Duration::from_millis)
        .unwrap_or(Duration::from_secs(60))
}
/// The sweeps after which a failed batch is tried again: ten minutes after its first failure, an
/// hour after its second.
const RETRY_ONCE: u64 = 10;
const RETRY_THEN: u64 = 60;
/// The notes that ended `memory.notes` answers, at most, the newest first.
const ENDED: usize = 200;
/// The user's messages a run is given of each session, at most, and of each their characters.
const MESSAGES: usize = 30;
const MESSAGE_CHARS: usize = 4_000;

/// The runs of different projects side by side, at most.
static SLOTS: Semaphore = Semaphore::const_new(2);
/// The projects whose batches are being filed, and whether they are to be once more after.
static DRAINING: Mutex<Option<HashMap<String, bool>>> = Mutex::new(None);
/// The runs going on, by the name of their grant.
static RUNS: Mutex<Option<HashMap<String, Run>>> = Mutex::new(None);

/// What one run has done so far.
struct Run {
    project: String,
    /// The bot whose notes it files, and the projects of its scope: its note may go to any of
    /// them, the global memory or its own.
    bot: Option<(flottille_core::bot::Bot, Vec<String>)>,
    /// The notes of its batch, by their number.
    notes: HashMap<i64, Note>,
    /// Those filed or dropped.
    filed: HashSet<i64>,
    /// The entries it wrote or updated.
    written: usize,
    /// It read the types: it may define one.
    read_types: bool,
    /// What masked its notes and the user's messages.
    masks: Arc<Masks>,
}

/// Whether the grant is one of the memory writer's runs.
pub fn is_writer(agent: &str) -> bool {
    agent.starts_with(PREFIX)
}

/// The bot whose notes the run `agent` files, when they are a bot's: it reads as that bot.
pub fn bot_of_run(agent: &str) -> Option<String> {
    if !is_writer(agent) {
        return None;
    }
    with_run(agent, |run| run.bot.as_ref().map(|(bot, _)| bot.id.clone())).flatten()
}

fn with_run<T>(agent: &str, act: impl FnOnce(&mut Run) -> T) -> Option<T> {
    RUNS.lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .get_mut(agent)
        .map(act)
}

/// Follows the events until the daemon stops: a turn that ended makes a batch of its agent's
/// notes, and starts the writer of its project; a change of the memory's settings, and the
/// daemon's start, start every project that has notes waiting. Every so often, what an event
/// missed, or a failure, left waiting is caught up.
pub async fn run(daemon: Arc<Daemon>, mut stopping: watch::Receiver<bool>) {
    let Some(mut live) = daemon.live() else {
        return;
    };
    // A turn the daemon's stop cut was never said to end: its notes make a batch now.
    if let Ok(seq) = daemon.read(|store| store.last_seq()) {
        let _ = daemon.read(|store| store.batch_open_memory_notes(seq));
    }
    kick_all(&daemon);
    let mut sweeps = tokio::time::interval(sweep_every());
    sweeps.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        let event = tokio::select! {
            _ = sweeps.tick() => {
                sweep(&daemon);
                continue;
            }
            received = live.recv() => match received {
                Ok(event) => event,
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    // A turn's end, or a change of settings, may be among those missed.
                    sweep(&daemon);
                    kick_all(&daemon);
                    continue;
                }
                Err(broadcast::error::RecvError::Closed) => return,
            },
            _ = async { let _ = stopping.wait_for(|stopping| *stopping).await; } => return,
        };
        match event.name.as_str() {
            "agent.turn_ended" | "agent.ended" | "agent.failed" => turn_ended(&daemon, &event),
            // Its settings changed, or a provider became ready: what waits is tried again.
            "memory.settings_changed" | "provider.changed" => kick_all(&daemon),
            _ => {}
        }
    }
}

/// Makes a batch of the notes whose turn ended unseen, and tries again the batches whose time has
/// come.
fn sweep(daemon: &Arc<Daemon>) {
    let every = sweep_every().as_millis() as u64;
    let ended = daemon.read(|store| store.batch_ended_memory_notes());
    let failed =
        daemon.read(|store| store.memory_projects_to_retry(every * RETRY_ONCE, every * RETRY_THEN));
    for project in ended.into_iter().chain(failed).flatten() {
        kick(daemon, &project);
    }
}

fn turn_ended(daemon: &Arc<Daemon>, event: &Event) {
    let Some(agent) = event.data["agent"].as_str() else {
        return;
    };
    let batched = daemon
        .read(|store| store.batch_memory_notes(agent, event.seq))
        .unwrap_or(0);
    if batched == 0 {
        return;
    }
    if let Ok(Some(found)) = daemon.read(|store| store.agent(agent)) {
        kick(daemon, &found.project);
    }
}

fn kick_all(daemon: &Arc<Daemon>) {
    for project in daemon
        .read(|store| store.memory_projects_waiting())
        .unwrap_or_default()
    {
        kick(daemon, &project);
    }
}

/// Files the batches of `project` waiting; while they are being filed already, once more after.
pub fn kick(daemon: &Arc<Daemon>, project: &str) {
    {
        let mut draining = DRAINING.lock().unwrap();
        let draining = draining.get_or_insert_with(HashMap::new);
        if let Some(again) = draining.get_mut(project) {
            *again = true;
            return;
        }
        draining.insert(project.to_owned(), false);
    }
    let (daemon, project) = (daemon.clone(), project.to_owned());
    tokio::spawn(async move {
        loop {
            drain(&daemon, &project).await;
            let mut draining = DRAINING.lock().unwrap();
            let draining = draining.get_or_insert_with(HashMap::new);
            match draining.get_mut(&project) {
                Some(again) if *again => *again = false,
                _ => {
                    draining.remove(&project);
                    return;
                }
            }
        }
    });
}

/// What the writer's settings and its provider's readiness are, which a batch that failed three
/// times waits to see changed; and that readiness.
async fn fingerprint(daemon: &Daemon, writer: &crate::memory::Writer) -> (String, bool) {
    // Off the daemon's thread, as the judge reads it: a provider's check may run its program.
    let ready = match crate::providers::get(&writer.provider) {
        Some(provider) => {
            let paths = daemon.paths.clone();
            crate::timings::spawn_blocking(move || {
                crate::providers::startable(&paths, provider).is_ok()
            })
            .await
            .unwrap_or(false)
        }
        None => false,
    };
    let settings = format!(
        "{}/{}/{}/{}",
        writer.provider,
        writer.model.as_deref().unwrap_or_default(),
        writer.effort.as_deref().unwrap_or_default(),
        ready
    );
    (settings, ready)
}

fn waiting(daemon: &Daemon, project: &str, notes: usize, why: &str) {
    let _ = daemon.emit(
        "memory.writer_waiting",
        json!({"project": project, "notes": notes, "why": why}),
    );
}

/// Files the batches of `project`, oldest first, each tried once: one that fails holds no other.
async fn drain(daemon: &Arc<Daemon>, project: &str) {
    let mut tried: HashSet<(u64, String)> = HashSet::new();
    loop {
        // Off, the notes stay: filed once it is on again.
        if !crate::memory::on_in(daemon, project) {
            return;
        }
        let Ok(mut batches) = daemon.read(|store| store.memory_batches(project)) else {
            return;
        };
        batches.retain(|batch| !tried.contains(&(batch.batch, batch.agent.clone())));
        if batches.is_empty() {
            return;
        }
        let mut state = daemon
            .read(|store| store.memory_writer_state(project))
            .unwrap_or_default();
        let Some(writer) = crate::memory::writer(daemon) else {
            let why = "no provider is ready for the memory writer: install and sign in to one";
            state.error = Some(why.to_owned());
            let _ = daemon.read(|store| store.set_memory_writer_state(project, &state));
            let notes = daemon
                .read(|store| store.memory_batch(project, &batches[0]))
                .map_or(0, |notes| notes.len());
            waiting(daemon, project, notes, why);
            return;
        };
        let (now, ready) = fingerprint(daemon, &writer).await;
        if state.failures >= FAILURES {
            // No batch would do better while the provider is not ready.
            if !ready && state.blocked.as_deref() == Some(now.as_str()) {
                let _ = daemon.read(|store| store.postpone_memory_batches(project));
                return;
            }
            // Its settings changed, or its provider is ready again.
            if state.blocked.as_deref() != Some(now.as_str()) {
                state.failures = 0;
            }
        }
        let Some(mut batch) = batches.into_iter().find(|batch| {
            batch.failures < FAILURES || batch.blocked.as_deref() != Some(now.as_str())
        }) else {
            return;
        };
        if batch.failures >= FAILURES {
            batch.failures = 0;
        }
        let Ok(notes) = daemon.read(|store| store.memory_batch(project, &batch)) else {
            return;
        };
        let count = notes.len();
        let said = match Said::of(daemon, project, notes).await {
            Ok(said) => said,
            Err(why) => {
                put_off(daemon, project, &mut batch, &why);
                tried.insert((batch.batch, batch.agent));
                continue;
            }
        };
        let _slot = SLOTS.acquire().await;
        match file(daemon, project, said, &writer).await {
            Ok(()) => {
                let _ = daemon
                    .read(|store| store.set_memory_writer_state(project, &WriterState::default()));
            }
            Err(why) => {
                let why = crate::forge::masked(&why);
                state.failures += 1;
                state.error = Some(why.clone());
                state.blocked = (state.failures >= FAILURES).then(|| now.clone());
                let _ = daemon.read(|store| store.set_memory_writer_state(project, &state));
                batch.failures += 1;
                batch.blocked = (batch.failures >= FAILURES).then_some(now);
                let _ = daemon.read(|store| store.fail_memory_batch(project, &batch, &why));
                eprintln!("flottille daemon: the memory writer in {project}: {why}");
                waiting(daemon, project, count, &why);
                tried.insert((batch.batch, batch.agent));
            }
        }
    }
}

/// `batch` waits for a place that cannot be read, for `why`: it is tried again when a batch whose run
/// failed once is, however long that lasts. Said once.
fn put_off(daemon: &Daemon, project: &str, batch: &mut NoteBatch, why: &str) {
    let why = crate::forge::masked(&format!(
        "what was said cannot be shown to the memory writer yet, as the secrets of its place cannot \
         be read ({why})"
    ));
    let notes = daemon
        .read(|store| store.memory_batch(project, batch))
        .unwrap_or_default();
    // The time a first failure waits, whatever failed before.
    batch.failures = 1;
    batch.blocked = None;
    let _ = daemon.read(|store| store.fail_memory_batch(project, batch, &why));
    if notes.iter().any(|note| note.error.as_ref() != Some(&why)) {
        waiting(daemon, project, notes.len(), &why);
    }
}

/// What a run is given of a batch, masked.
struct Said {
    notes: Vec<Note>,
    messages: Messages,
    masks: Arc<Masks>,
}

/// The user's messages of the sessions of a batch.
#[derive(Default)]
struct Messages {
    /// `(session, message id, text)`.
    shown: Vec<(String, String, String)>,
    /// Those written in a workspace removed since, whose secrets nothing masks any more: the session
    /// of each, and when. Never given to a later batch either.
    withheld: Vec<(String, u64)>,
}

/// Until when what the user wrote to each agent, by its id, was written in a workspace removed since.
type Gone = HashMap<String, u64>;

impl Said {
    /// `notes`, and the user's messages of their sessions, masked of the secrets of the places they
    /// were said from, read off the daemon's thread: an error when one cannot be read.
    async fn of(daemon: &Daemon, project: &str, mut notes: Vec<Note>) -> Result<Said, String> {
        let (places, gone) = places_of(daemon, project, &notes).await?;
        let mut masks = Masks::with(Vec::new());
        for place in &places {
            masks = Masks::read_strictly(place).await?.and(masks);
        }
        for note in &mut notes {
            note.text = masks.text(&note.text);
            note.why = masks.text(&note.why);
            for source in &mut note.sources {
                source.value = masks.text(&source.value);
            }
            for named in ["title", "branch"] {
                if let Some(text) = note.noted_by[named].as_str() {
                    note.noted_by[named] = masks.text(text).into();
                }
            }
        }
        Ok(Said {
            messages: user_messages(daemon, &notes, &masks, &gone),
            notes,
            masks: Arc::new(masks),
        })
    }
}

/// The places `notes` were made in, and those their agents and sessions are in now. One removed since
/// can never be read, and its notes were masked when they were made: the project's folder, whose
/// secret files a workspace is given, stands for it, and none at all for a bot's, removed with it.
async fn places_of(
    daemon: &Daemon,
    project: &str,
    notes: &[Note],
) -> Result<(Vec<Place>, Gone), String> {
    let mut places: Vec<Place> = Vec::new();
    let mut gone = Gone::new();
    let add = |places: &mut Vec<Place>, place: Place| {
        if places.iter().all(|known| known.tops() != place.tops()) {
            places.push(place);
        }
    };
    // The workspace `name` as it was at `at`: another made since under its name is not it.
    let workspace = |project: &str, name: &str, at: u64| {
        let found = daemon.read(|store| store.workspace(project, name));
        found
            .map(|found| found.filter(|found| found.created_at <= at))
            .map_err(|error| error.to_string())
    };
    // A bot's notes are of no project.
    if !project.is_empty() {
        let found = crate::projects::load_project(daemon, project).map_err(|f| f.message)?;
        for note in notes {
            let named = note.noted_by["place"].as_str();
            let made_in = match named.filter(|name| *name != "main") {
                Some(name) => {
                    let there = workspace(project, name, note.at)?;
                    if there.is_none() {
                        gone.insert(note.agent.clone(), u64::MAX);
                    }
                    there
                }
                None => None,
            };
            let place = match made_in {
                Some(made_in) => Place::of_workspace(&made_in, made_in.folder.clone()),
                None => Place::main(&found, found.folder.clone()),
            };
            add(&mut places, place);
        }
    }
    let mut seen = HashSet::new();
    for note in notes {
        for id in [Some(note.agent.as_str()), note.noted_by["session"].as_str()] {
            let Some(id) = id.filter(|id| seen.insert(*id)) else {
                continue;
            };
            let (agent, moves) = daemon
                .read(|store| {
                    // Kept among all the events, not with the agent's own.
                    let mut moves = store.events_named(&["agent.moved"], 0)?;
                    moves.retain(|moved| moved.data["agent"] == id);
                    Ok((store.agent(id)?, moves))
                })
                .map_err(|error| error.to_string())?;
            let Some(agent) = agent else {
                gone.insert(id.to_owned(), u64::MAX);
                continue;
            };
            if crate::tree::place_is_gone(daemon, &agent).await {
                gone.insert(id.to_owned(), u64::MAX);
                continue;
            }
            add(&mut places, crate::mcp::grant_of(daemon, &agent)?.place);
            // Out of a workspace it worked in before: the last that is gone says until when.
            for moved in moves.iter().rev() {
                let Some(from) = moved.data["from"].as_str() else {
                    continue;
                };
                match workspace(&agent.project, from, moved.at)? {
                    Some(there) => add(
                        &mut places,
                        Place::of_workspace(&there, there.folder.clone()),
                    ),
                    None => {
                        gone.insert(id.to_owned(), moved.at);
                        break;
                    }
                }
            }
        }
    }
    Ok((places, gone))
}

/// A random name for a run's grant.
fn run_name() -> String {
    let mut bytes = [0u8; 8];
    if let Ok(mut random) = std::fs::File::open("/dev/urandom") {
        let _ = random.read_exact(&mut bytes);
    }
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{PREFIX}{hex}")
}

/// The user's messages of the sessions of `notes` since their last batch was filed, oldest
/// first, masked, then cut; those written until what `gone` says of their agent, withheld.
fn user_messages(daemon: &Daemon, notes: &[Note], masks: &Masks, gone: &Gone) -> Messages {
    let mut agents: Vec<(String, String)> = Vec::new();
    for note in notes {
        let session = note.noted_by["session"]
            .as_str()
            .unwrap_or(&note.agent)
            .to_owned();
        for agent in [note.agent.clone(), session.clone()] {
            if !agents.contains(&(agent.clone(), session.clone())) {
                agents.push((agent, session.clone()));
            }
        }
    }
    let mut messages = Messages::default();
    for (agent, session) in agents {
        let since = daemon
            .read(|store| store.memory_filed_upto(&session))
            .unwrap_or(0);
        let mut found = daemon
            .read(|store| store.last_deliveries_of(&agent, "user", MESSAGES))
            .unwrap_or_default();
        found.retain(|delivery| delivery.created_at > since);
        found.reverse();
        let until = gone.get(&agent).copied().unwrap_or(0);
        for delivery in found {
            if delivery.created_at <= until {
                let withheld = (session.clone(), delivery.created_at);
                messages.withheld.push(withheld);
                continue;
            }
            if !messages
                .shown
                .iter()
                .any(|(_, id, _): &(String, String, String)| *id == delivery.id)
            {
                messages.shown.push((
                    session.clone(),
                    delivery.id,
                    flottille_core::memory::cut(&masks.text(&delivery.body), MESSAGE_CHARS),
                ));
            }
        }
    }
    messages
}

/// A run's prompt: the batch, the user's messages, the types and the project, each as data in
/// a block of its own, every `<` escaped.
fn prompt(
    project: &str,
    bot: Option<&(flottille_core::bot::Bot, Vec<String>)>,
    notes: &[Note],
    messages: &Messages,
    types: &str,
) -> String {
    let escaped = crate::compaction::escaped;
    let mut notes_text = String::new();
    for note in notes {
        let by = &note.noted_by;
        notes_text.push_str(&format!(
            "{} · {} · noted by {} ({}) in session \"{}\" ({}), {}{} · {}\n",
            note.name(),
            flottille_core::memory::cut(&note.at.to_string(), 20),
            note.agent,
            by["role"].as_str().unwrap_or("agent"),
            by["title"].as_str().unwrap_or("untitled"),
            by["session"].as_str().unwrap_or_default(),
            by["place"].as_str().unwrap_or("main"),
            by["branch"]
                .as_str()
                .map(|branch| format!(" on branch {branch}"))
                .unwrap_or_default(),
            match note.outside {
                true => "written after reading outside text",
                false => "no outside text read",
            }
        ));
        notes_text.push_str(&format!("  text: {}\n", note.text));
        if !note.why.is_empty() {
            notes_text.push_str(&format!("  why: {}\n", note.why));
        }
        if !note.sources.is_empty() {
            let sources: Vec<String> = note
                .sources
                .iter()
                .map(|source| format!("{} {}", source.kind, source.value))
                .collect();
            notes_text.push_str(&format!("  sources: {}\n", sources.join(", ")));
        }
    }
    let mut lines: Vec<String> = messages
        .shown
        .iter()
        .map(|(session, _, text)| format!("- in session {session}: {text}"))
        .collect();
    if !messages.withheld.is_empty() {
        lines.push(format!(
            "({} not shown: the workspace they were written in was removed, and the secrets to mask \
             in them with it)",
            messages.withheld.len()
        ));
    }
    let messages_text = match lines.is_empty() {
        true => "(none)".to_owned(),
        false => lines.join("\n"),
    };
    let whose = match bot {
        Some((bot, _)) => format!("of the bot {}, filed in its own memory", bot.name),
        None => format!("of project {project}"),
    };
    format!(
        "File the notes of this batch {}, then end your turn.\n\n\
         <memory_notes>\n{}</memory_notes>\n\n\
         <users_messages>\n{}\n</users_messages>\n\n\
         <memory_types>\n{}\n</memory_types>",
        escaped(&whose),
        escaped(&notes_text),
        escaped(&messages_text),
        escaped(types)
    )
}

/// Files one batch: one run of the writer, its turn bounded in time. An error is a failure of
/// the run; notes it left neither filed nor dropped are one too, unless it filed as many entries
/// as a batch may.
async fn file(
    daemon: &Arc<Daemon>,
    project: &str,
    said: Said,
    writer: &crate::memory::Writer,
) -> Result<(), String> {
    let Said {
        notes,
        messages,
        masks,
    } = said;
    let folder = daemon.paths.state.join("memory writer");
    // The bots' notes are of no project: their batch is read in the writer's folder alone.
    let found = match project {
        "" => flottille_core::project::Project::new(
            "",
            folder.clone(),
            Vec::new(),
            &daemon.paths.data,
        ),
        project => {
            crate::projects::load_project(daemon, project).map_err(|failure| failure.message)?
        }
    };
    std::fs::create_dir_all(&folder).map_err(|error| format!("cannot make its folder: {error}"))?;
    let types = memory_tool::types_text(daemon)?;
    let name = run_name();
    let session = notes
        .first()
        .and_then(|note| note.noted_by["session"].as_str().map(str::to_owned))
        .unwrap_or_default();
    let workspace = notes
        .first()
        .and_then(|note| note.noted_by["place"].as_str())
        .filter(|place| *place != "main")
        .map(str::to_owned);
    let ids: Vec<i64> = notes.iter().map(|note| note.id).collect();
    // A bot's notes: the batch is one agent's turn, so its first note says whose.
    let bot = notes
        .first()
        .and_then(|note| crate::bots::of_record(daemon, &note.agent))
        .map(|bot| {
            let projects = memory_tool::projects_of(daemon, &bot);
            (bot, projects)
        });
    RUNS.lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(
            name.clone(),
            Run {
                project: project.to_owned(),
                bot: bot.clone(),
                notes: notes.iter().map(|note| (note.id, note.clone())).collect(),
                filed: HashSet::new(),
                written: 0,
                read_types: false,
                masks,
            },
        );
    let grant = Grant {
        agent: name.clone(),
        epoch: 0,
        tools: vec![memory_tool::TOOL],
        place: crate::place::Place::main(&found, folder.clone()),
        launched: false,
    };
    let minted = daemon
        .mcp
        .mint(grant, true, vec![memory_tool::TOOL], false)
        .map_err(|error| format!("cannot mint its token: {error}"));
    let result = match minted {
        Err(why) => Err(why),
        Ok((token, _)) => {
            let model = crate::judge::Model {
                provider: &writer.provider,
                model: writer.model.as_deref(),
                effort: writer.effort.as_deref(),
                account: None,
            };
            let counted = crate::judge::Counted {
                purpose: Purpose::Memory,
                session: &session,
                project,
                workspace: workspace.as_deref(),
                review: None,
            };
            let served = crate::judge::Served {
                server: crate::acp::Server {
                    url: daemon.mcp.url.clone(),
                    token,
                },
                tools: vec![memory_tool::TOOL],
                limit: Some(run_time()),
            };
            let text = prompt(project, bot.as_ref(), &notes, &messages, &types);
            let turn = crate::judge::one_turn_served(
                daemon,
                &model,
                "memory writer",
                INSTRUCTIONS,
                &text,
                &counted,
                Some(served),
            );
            turn.await.map(drop)
        }
    };
    daemon.mcp.revoke(&name);
    let run = RUNS
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .remove(&name);
    developer_log(daemon, &name, project, &ids, run.as_ref(), &result);
    result?;
    let left = daemon
        .read(|store| store.memory_notes(Some(project)))
        .unwrap_or_default()
        .into_iter()
        .filter(|note| ids.contains(&note.id))
        .count();
    let written = run.as_ref().map_or(0, |run| run.written);
    // The user's messages it was given are not given again to the next batch of their session.
    for (session, id, _) in &messages.shown {
        if let Ok(Some(delivery)) = daemon.read(|store| store.delivery(id)) {
            let _ = daemon.read(|store| store.set_memory_filed_upto(session, delivery.created_at));
        }
    }
    for (session, at) in &messages.withheld {
        let _ = daemon.read(|store| store.set_memory_filed_upto(session, *at));
    }
    if left > 0 && written < ENTRIES_PER_BATCH {
        return Err(format!(
            "it ended its run with {left} notes neither filed nor dropped"
        ));
    }
    Ok(())
}

fn developer_log(
    daemon: &Daemon,
    name: &str,
    project: &str,
    notes: &[i64],
    run: Option<&Run>,
    result: &Result<(), String>,
) {
    daemon.developer.write(
        "memory_writer",
        json!({"run": name, "project": project,
            "notes": notes.iter().map(|id| format!("N-{id}")).collect::<Vec<_>>(),
            "written": run.map_or(0, |run| run.written),
            "error": result.as_ref().err()}),
        &[],
    );
}

/// Why the note waits, `state` what the writer's last failures in its project say.
fn why_waits(daemon: &Daemon, note: &Note, state: &WriterState) -> String {
    if note.batch.is_none() {
        return "its turn is not over".to_owned();
    }
    if !crate::memory::on_in(daemon, &note.project) {
        return "the memory is off".to_owned();
    }
    match (&note.error, &state.error) {
        (Some(error), _) if note.failures >= FAILURES => format!(
            "{} tries to file it failed, the last: {error}; it is tried again once the memory \
             writer's settings change or its provider is ready",
            note.failures
        ),
        (Some(error), _) => {
            format!("the last try to file it failed: {error}; it is tried again later")
        }
        // Not tried itself: what stops the writer in its project stops it.
        (None, Some(error)) if state.failures == 0 || state.blocked.is_some() => error.clone(),
        _ => "the memory writer is about to file it".to_owned(),
    }
}

/// What became of the note named `name` (`N-12`), as `memory.show` answers it: `None` for a name
/// that is no note's, or a note there is none of or whose end is no longer kept.
pub fn became(daemon: &Daemon, name: &str) -> flottille_core::Result<Option<Value>> {
    let Some(id) = name.starts_with("N-").then(|| note_number(name)).flatten() else {
        return Ok(None);
    };
    // In one read: the note may be filed between two.
    let (note, end) = daemon.read(|store| {
        let note = match store.memory_note(id)? {
            Some(note) => {
                let state = store.memory_writer_state(&note.project)?;
                Some((note, state))
            }
            None => None,
        };
        Ok((note, store.memory_note_end(id)?))
    })?;
    Ok(match (note, end) {
        (Some((note, state)), _) => {
            let why = why_waits(daemon, &note, &state);
            Some(
                json!({"id": note.name(), "project": note.project, "agent": note.agent,
                "session": note.noted_by["session"], "at": note.at, "state": "waiting",
                "entry": null, "why": why, "said": format!("{} waits: {why}", note.name())}),
            )
        }
        (None, Some(end)) => Some(end.to_json()),
        (None, None) => None,
    })
}

/// `memory.notes`: the notes not filed yet, why each waits, why each project's do, and what
/// became of the last ones that ended.
pub fn notes(daemon: &Daemon, project: Option<&str>) -> Result<Value, Failure> {
    let notes = daemon.read(|store| store.memory_notes(project))?;
    let ended = daemon.read(|store| store.memory_note_ends(project, ENDED))?;
    let mut states: HashMap<&str, WriterState> = HashMap::new();
    for note in &notes {
        if !states.contains_key(note.project.as_str()) {
            let state = daemon.read(|store| store.memory_writer_state(&note.project))?;
            states.insert(&note.project, state);
        }
    }
    let mut waiting = Map::new();
    for (project, state) in &states {
        // One batch may have failed since another was filed.
        let failed = notes
            .iter()
            .filter(|note| note.project == *project && note.error.is_some())
            .max_by_key(|note| note.failures);
        let why = match crate::memory::on_in(daemon, project) {
            false => Some("the memory is off".to_owned()),
            true => state
                .error
                .clone()
                .or_else(|| failed.and_then(|note| note.error.clone())),
        };
        let failures = failed.map_or(0, |note| note.failures).max(state.failures);
        waiting.insert(
            (*project).to_owned(),
            json!({"failures": failures, "why": why, "waits_for_settings": failures >= FAILURES}),
        );
    }
    let listed: Vec<Value> = notes
        .iter()
        .map(|note| {
            let mut listed = note.to_json();
            listed["waits"] = why_waits(daemon, note, &states[note.project.as_str()]).into();
            listed
        })
        .collect();
    Ok(json!({
        "notes": listed,
        "ended": ended.iter().map(|end| end.to_json()).collect::<Vec<_>>(),
        "projects": waiting,
        "writer": crate::memory::writer(daemon).map(|writer| writer.to_json()),
    }))
}

/// `memory.file_now`: every project's notes waiting are filed now, their failures forgotten.
pub fn file_now(daemon: &Arc<Daemon>) -> Result<Value, Failure> {
    // Notes of a turn still running wait for its end.
    daemon.read(|store| store.clear_memory_writer_states())?;
    let projects = daemon.read(|store| store.memory_projects_waiting())?;
    for project in &projects {
        kick(daemon, project);
    }
    Ok(json!({"projects": projects}))
}

// The writer's tool.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    action: String,
    // write
    scope: Option<String>,
    /// The batch's project, which it may name.
    project: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    title: Option<String>,
    body: Option<String>,
    fields: Option<Map<String, Value>>,
    sources: Option<Vec<SourceAsked>>,
    files: Option<Vec<String>>,
    update: Option<String>,
    replaces: Option<String>,
    related: Option<Vec<String>>,
    distinct_from: Option<Vec<String>>,
    notes: Option<Vec<String>>,
    // define_type
    name: Option<String>,
    when: Option<String>,
    scopes: Option<String>,
    // drop
    why: Option<String>,
}

/// A call of the memory writer's run `grant`: harmless, it reaches the memory alone.
pub fn tool(daemon: &Arc<Daemon>, grant: &Grant, args: Value) -> Outcome {
    let action = args["action"].as_str().unwrap_or_default().to_owned();
    // recall and show are a session's, read in the run's project.
    if matches!(action.as_str(), "recall" | "show") {
        let mut args = args;
        if let Some(object) = args.as_object_mut() {
            object.retain(|key, _| {
                matches!(
                    key.as_str(),
                    "action"
                        | "scope"
                        | "words"
                        | "since"
                        | "until"
                        | "type"
                        | "ticket"
                        | "pull"
                        | "file"
                        | "session"
                        | "state"
                        | "cursor"
                        | "id"
                )
            });
        }
        return memory_tool::tool(daemon, grant, args);
    }
    let asked: Asked = match crate::mcp::arguments(memory_tool::TOOL, args) {
        Ok(asked) => asked,
        Err(outcome) => return outcome,
    };
    if with_run(&grant.agent, |_| ()).is_none() {
        return Outcome::Refused("refused: this run of the memory writer is over".into());
    }
    match asked.action.as_str() {
        "types" => {
            with_run(&grant.agent, |run| run.read_types = true);
            match memory_tool::types_text(daemon) {
                Ok(text) => Outcome::Done(text),
                Err(why) => Outcome::Failed(why),
            }
        }
        "write" => write(daemon, grant, asked),
        "define_type" => define_type(daemon, grant, asked),
        "drop" => drop_notes(daemon, grant, asked),
        other => Outcome::Invalid(format!(
            "there is no action {other}: types, recall, show, write, define_type or drop"
        )),
    }
}

/// The notes `named` of the run's batch, checked: each one of its batch.
fn notes_named(grant: &Grant, named: &[String]) -> Result<Vec<Note>, Outcome> {
    if named.is_empty() {
        return Err(Outcome::Invalid(
            "notes: name the notes of the batch this files (N-3)".into(),
        ));
    }
    with_run(&grant.agent, |run| {
        named
            .iter()
            .map(|name| {
                note_number(name)
                    .and_then(|id| run.notes.get(&id).cloned())
                    .ok_or_else(|| {
                        Outcome::Invalid(format!("notes: {name} is no note of this batch"))
                    })
            })
            .collect()
    })
    .unwrap_or_else(|| Err(Outcome::Refused("refused: this run is over".into())))
}

/// The paths an entry is about, relative to the project's folder (`.`).
fn files_of(files: &[String]) -> Value {
    match files.is_empty() {
        true => json!({}),
        false => json!({".": files}),
    }
}

/// The fewest words a quote of the user holds: shorter, any message would hold it.
const QUOTE_WORDS: usize = 3;
/// The user's messages of a session a quote is looked for in, at most, newest first.
const SESSION_MESSAGES: usize = 1_000;

/// The fewest characters of a quote in a script written without spaces between words.
const QUOTE_CHARS_UNSPACED: usize = 4;

/// Whether `c` is of a script written without spaces between words: Chinese, Japanese, Thai, Lao,
/// Khmer, Myanmar.
fn unspaced(c: char) -> bool {
    matches!(c,
        '\u{3040}'..='\u{30ff}'
        | '\u{3400}'..='\u{4dbf}'
        | '\u{4e00}'..='\u{9fff}'
        | '\u{f900}'..='\u{faff}'
        | '\u{0e00}'..='\u{0eff}'
        | '\u{1780}'..='\u{17ff}'
        | '\u{1000}'..='\u{109f}')
}

/// Whether a quote is long enough to be the user's words: three words, or, in a script written
/// without spaces, four of its characters.
fn long_enough(said: &str) -> bool {
    said.split_whitespace().count() >= QUOTE_WORDS
        || said.chars().filter(|c| unspaced(*c)).count() >= QUOTE_CHARS_UNSPACED
}

/// `text`, its whitespace folded.
fn folded(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `said` without the quotation marks around it, its whitespace folded.
fn unquoted(said: &str) -> String {
    folded(said.trim_matches(|c| c == '"' || c == '“' || c == '”'))
}

/// Whether `said` is long enough to be the user's words, and a part of `message`.
pub(crate) fn quotes(message: &str, said: &str) -> bool {
    let said = unquoted(said);
    long_enough(&said) && folded(message).contains(&said)
}

/// The user's own words, `said`, checked against every message the user wrote in the session of
/// each note's agent (its root's too, for a child), whitespace folded (`docs/memory.md`, "The
/// user's own words", D5): the message it is part of, or why not. `masks` masked what the writer read
/// of them.
fn quoted(daemon: &Daemon, notes: &[Note], said: &str, masks: &Masks) -> Result<String, String> {
    let said = unquoted(said);
    if !long_enough(&said) {
        return Err(format!(
            "refused: user_said is too short to be the user's words: quote at least \
             {QUOTE_WORDS} words of a message of theirs ({QUOTE_CHARS_UNSPACED} characters in a \
             script written without spaces), or file the note as the agent's own reading \
             (without user_said)"
        ));
    }
    let mut agents: Vec<String> = Vec::new();
    for note in notes {
        let session = note.noted_by["session"].as_str().unwrap_or(&note.agent);
        for agent in [note.agent.as_str(), session] {
            if !agents.iter().any(|known| known == agent) {
                agents.push(agent.to_owned());
            }
        }
    }
    for agent in agents {
        let messages = daemon
            .read(|store| store.last_deliveries_of(&agent, "user", SESSION_MESSAGES))
            .unwrap_or_default();
        let holds = |body: &str| {
            folded(body).contains(&said)
                || (said.contains(flottille_core::secrets::MASK)
                    && folded(&masks.text(body)).contains(&said))
        };
        if let Some(message) = messages.into_iter().find(|message| holds(&message.body)) {
            return Ok(message.id);
        }
    }
    Err(
        "refused: user_said is not words the user wrote in the noting agent's session: quote \
         a message of the user's exactly, or file the note as the agent's own reading (without \
         user_said), or drop it"
            .into(),
    )
}

fn write(daemon: &Arc<Daemon>, grant: &Grant, asked: Asked) -> Outcome {
    let Some((home, bot, masks)) = with_run(&grant.agent, |run| {
        (run.project.clone(), run.bot.clone(), run.masks.clone())
    }) else {
        return Outcome::Refused("refused: this run is over".into());
    };
    if with_run(&grant.agent, |run| run.written).unwrap_or(0) >= ENTRIES_PER_BATCH {
        return Outcome::Refused(format!(
            "refused: this batch has filed {ENTRIES_PER_BATCH} entries, the most a batch may: \
             end your turn, the notes left are filed at the next batch"
        ));
    }
    let notes = match notes_named(grant, &asked.notes.clone().unwrap_or_default()) {
        Ok(notes) => notes,
        Err(outcome) => return outcome,
    };
    let Some(kind) = asked.kind.clone() else {
        return Outcome::Invalid("write: type is one of the types (types lists them)".into());
    };
    let types = daemon
        .read(|store| store.memory_types())
        .unwrap_or_default();
    let Some(found) = types.iter().find(|known| known["name"] == kind.as_str()) else {
        return Outcome::Invalid(format!("write: there is no type {kind} (types lists them)"));
    };
    if found["writers"] != "agents" {
        return Outcome::Refused(format!(
            "refused: {kind} is written by {} only, never from notes",
            found["writers"].as_str().unwrap_or("flottille")
        ));
    }
    if found["retired"] == true {
        return Outcome::Refused(format!("refused: the type {kind} is retired"));
    }
    // A bot's note is its own: how it works for the user, never sorted into a project's memory.
    let scope = asked.scope.clone().unwrap_or_else(|| {
        match bot {
            Some(_) => "bot",
            None => "project",
        }
        .to_owned()
    });
    let (global, own) = match (scope.as_str(), &bot) {
        ("project", Some(_)) => {
            return Outcome::Refused(
                "refused: a bot's note goes to its own memory (scope bot, the default), or the \
                 global one by its rule: nothing is filed into a project's memory from a bot's \
                 notes"
                    .into(),
            );
        }
        ("project", None) => (false, false),
        ("global", _) => (true, false),
        ("bot", Some(_)) => (false, true),
        (other, Some(_)) => {
            return Outcome::Invalid(format!(
                "write: scope is project, global or bot, not {other}"
            ));
        }
        (other, None) => {
            return Outcome::Invalid(format!("write: scope is project or global, not {other}"));
        }
    };
    // The project it goes to: the batch's.
    let project = match &asked.project {
        _ if global || own => home.clone(),
        None => home.clone(),
        Some(named) if *named == home => named.clone(),
        Some(_) => {
            return Outcome::Invalid(format!(
                "write: an entry of this batch is of project {home}: leave project out"
            ));
        }
    };
    let scopes = found["scopes"].as_str().unwrap_or("both");
    if scopes == "global" && !global {
        return Outcome::Refused(format!("refused: {kind} is a global type"));
    }
    if scopes == "project" && global {
        return Outcome::Refused(format!(
            "refused: {kind} is a type of the project: write it with scope project"
        ));
    }
    let title = title_of(asked.title.as_deref().unwrap_or_default());
    if title.is_empty() {
        return Outcome::Invalid("write: title is one line, 120 characters at most".into());
    }
    let body = asked.body.clone().unwrap_or_default();
    if body.chars().count() > BODY_MAX {
        return Outcome::Invalid(format!("write: body is {BODY_MAX} characters at most"));
    }
    // The type's fields, and `user_said` of a decision the user took.
    let mut known_fields: Vec<(String, bool)> = found["fields"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|field| {
            Some((
                field["name"].as_str()?.to_owned(),
                field["required"] == true,
            ))
        })
        .collect();
    if kind == "decision" {
        known_fields.push(("user_said".to_owned(), false));
    }
    let given = asked.fields.clone().unwrap_or_default();
    let mut fields = Map::new();
    for (name, value) in &given {
        if !known_fields.iter().any(|(known, _)| known == name) {
            return Outcome::Invalid(format!("write: {kind} has no field {name}"));
        }
        let Some(text) = value.as_str() else {
            return Outcome::Invalid(format!("write: the field {name} is a text"));
        };
        if text.chars().count() > FIELD_MAX {
            return Outcome::Invalid(format!(
                "write: the field {name} is {FIELD_MAX} characters at most"
            ));
        }
        if !text.trim().is_empty() {
            fields.insert(name.clone(), json!(text.trim()));
        }
    }
    for (name, required) in &known_fields {
        if *required && !fields.contains_key(name) {
            return Outcome::Invalid(format!("write: {kind} needs its field {name}"));
        }
    }
    if own && asked.files.as_ref().is_some_and(|files| !files.is_empty()) {
        return Outcome::Invalid(
            "write: an entry of the bot's own has no files: they are a project's".into(),
        );
    }
    if global {
        if asked.files.as_ref().is_some_and(|files| !files.is_empty()) {
            return Outcome::Invalid(
                "write: a global entry has no files: they are a project's".into(),
            );
        }
        // A global entry is read in every project: it names nothing proper to one (D9).
        let mut texts = vec![title.as_str(), body.as_str()];
        texts.extend(fields.values().filter_map(Value::as_str));
        if let Some(why) = crate::memory_clean::refused(daemon, &texts) {
            return Outcome::Refused(why);
        }
    }
    let mut sources: Vec<Source> = match memory_tool::sources_of(asked.sources.unwrap_or_default())
    {
        Ok(sources) => sources,
        Err(outcome) => return outcome,
    };
    // The user's own words are the user's only when the user wrote them (`docs/memory.md`,
    // "The user's own words").
    if let Some(said) = fields.get("user_said").and_then(Value::as_str) {
        match quoted(daemon, &notes, said, &masks) {
            Ok(message) => sources.push(Source::new("message", message)),
            Err(why) => return Outcome::Refused(why),
        }
    }
    for note in &notes {
        sources.extend(note.sources.iter().filter(|s| s.kind != "file").cloned());
        if let Some(session) = note.noted_by["session"].as_str() {
            sources.push(Source::new("session", session));
        }
    }
    sources.dedup();
    let mut files: Vec<String> = asked.files.clone().unwrap_or_default();
    if global {
        // Its sources are inside the project it was learned in, which does not travel either.
        sources.clear();
    }
    for note in notes.iter().filter(|_| !global && !own) {
        files.extend(
            note.sources
                .iter()
                .filter(|source| source.kind == "file")
                .map(|source| source.value.clone()),
        );
    }
    files.sort();
    files.dedup();
    if files.len() > FILES_MAX {
        return Outcome::Invalid(format!("write: files are {FILES_MAX} at most"));
    }
    let masked = |text: &str| crate::forge::masked(text);
    let written = Written {
        project: (!global && !own).then(|| project.clone()),
        bot: bot.as_ref().filter(|_| own).map(|(bot, _)| bot.id.clone()),
        kind: kind.clone(),
        at: notes.iter().map(|note| note.at).min().unwrap_or_default(),
        title: masked(&title),
        body: masked(body.trim()),
        fields: Value::Object(
            fields
                .into_iter()
                .map(|(name, value)| (name, json!(masked(value.as_str().unwrap_or_default()))))
                .collect(),
        ),
        files: files_of(&files),
        sources,
        outside: match notes.iter().any(|note| note.outside) {
            true => vec!["note".to_owned()],
            false => Vec::new(),
        },
        noted_by: notes
            .iter()
            .map(|note| {
                if global {
                    // Its session, place, branch and the note's text are the project's; a bot's
                    // name is no project's.
                    let mut by = json!({"role": note.noted_by["role"], "at": note.at});
                    if let Some(bot) = note.noted_by.get("bot") {
                        by["bot"] = bot.clone();
                    }
                    return by;
                }
                let mut by = note.noted_by.clone();
                by["note"] = json!({"id": note.name(), "text": note.text, "why": note.why});
                by["at"] = note.at.into();
                by
            })
            .collect(),
        related: asked.related.clone().unwrap_or_default(),
        replaces: None,
    };
    // The hub keeps a global entry of a size at most, sealed for every machine (D16): weighed as
    // it would be once filed, an update with the notes and marks it adds to the entry's.
    if global {
        let updated = asked
            .update
            .as_deref()
            .and_then(|id| daemon.read(|store| store.memory_entry(id)).ok().flatten())
            .filter(|entry| entry.global());
        let plain = match updated {
            Some(mut entry) => {
                entry.title.clone_from(&written.title);
                entry.body.clone_from(&written.body);
                entry.fields = written.fields.clone();
                if let Some(noted_by) = entry.noted_by.as_array_mut() {
                    noted_by.extend(written.noted_by.iter().cloned());
                }
                for field in &written.outside {
                    if !entry.outside.contains(field) {
                        entry.outside.push(field.clone());
                    }
                }
                flottille_core::store::global_plain(&entry)
            }
            None => flottille_core::store::written_plain(&written),
        };
        if let Some(why) = crate::memory_hub::too_large(daemon, &plain) {
            return Outcome::Refused(why);
        }
    }
    // An entry links, updates and replaces only entries of its own scope.
    let owner = (written.project.clone(), written.bot.clone());
    let in_project = |id: &str| -> Result<flottille_core::memory::Entry, Outcome> {
        match daemon.read(|store| store.memory_entry(id)) {
            Ok(Some(entry)) if (entry.project.clone(), entry.bot.clone()) == owner => Ok(entry),
            Ok(_) if global => Err(Outcome::Invalid(format!("there is no global entry {id}"))),
            Ok(_) if own => Err(Outcome::Invalid(format!(
                "there is no entry {id} in the bot's own memory"
            ))),
            Ok(_) => Err(Outcome::Invalid(format!(
                "there is no entry {id} in this project"
            ))),
            Err(error) => Err(Outcome::Failed(error.to_string())),
        }
    };
    for related in &written.related {
        if let Err(outcome) = in_project(related) {
            return outcome;
        }
    }
    let ids: Vec<i64> = notes.iter().map(|note| note.id).collect();
    // `update`: the same thing, its text as it should be now.
    if let Some(id) = &asked.update {
        let entry = match in_project(id) {
            Ok(entry) => entry,
            Err(outcome) => return outcome,
        };
        if let Some(why) = refused_change(&entry, Change::Update) {
            return Outcome::Refused(why);
        }
        if entry.kind != kind {
            return Outcome::Refused(format!(
                "refused: {id} is a {}, not a {kind}: an update keeps its type",
                entry.kind
            ));
        }
        if entry.state != "current" {
            return Outcome::Refused(format!("refused: {id} was replaced: it is history"));
        }
        let updated = daemon.write(|store| {
            let (entry, event) = store.update_memory(id, &written)?;
            Ok((entry, Some(event)))
        });
        return match updated {
            Ok(entry) => filed(daemon, grant, &ids, &entry.id, "updated"),
            Err(error) => Outcome::Failed(error.to_string()),
        };
    }
    let mut written = written;
    if let Some(id) = &asked.replaces {
        let entry = match in_project(id) {
            Ok(entry) => entry,
            Err(outcome) => return outcome,
        };
        if kind != "decision" || entry.kind != "decision" {
            return Outcome::Refused(
                "refused: replaces is for a decision that changes an earlier decision".into(),
            );
        }
        if let Some(why) = refused_change(&entry, Change::Replace) {
            return Outcome::Refused(why);
        }
        if entry.state != "current" {
            return Outcome::Refused(format!("refused: {id} was replaced already"));
        }
        written.replaces = Some(id.clone());
    } else if asked.distinct_from.is_none() {
        // Search first: what the memory holds of the same thing is answered, nothing written.
        let found = daemon.read(|store| {
            store.memory_candidates(
                written.project.as_deref(),
                written.bot.as_deref(),
                &kind,
                &written.title,
                &written.sources,
                &files,
            )
        });
        let found = match found {
            Ok(found) => found,
            Err(error) => return Outcome::Failed(error.to_string()),
        };
        if let Some(best) = found.first() {
            let mut text = format!(
                "Nothing written: the memory holds {} close to it. Write again with update: \
                 \"<id>\" when it is the same thing (its text as it should be now), replaces: \
                 \"<id>\" for a decision that changes one, or distinct_from: [<ids>] when it is \
                 different (related: [<ids>] for those about the same work).\n\n",
                match found.len() {
                    1 => "one entry".to_owned(),
                    n => format!("{n} entries"),
                }
            );
            text.push_str(&memory_tool::entry_text(best, BODY_MAX));
            for other in &found[1..] {
                text.push_str(&format!(
                    "\n{} · {} · {} · by {}",
                    other.id,
                    other.kind,
                    other.title,
                    memory_tool::author(other)
                ));
            }
            return Outcome::Done(memory_tool::framed(&home, &text));
        }
    } else if let Some(distinct) = &asked.distinct_from {
        for id in distinct {
            if let Err(outcome) = in_project(id) {
                return outcome;
            }
        }
    }
    let made = daemon.write_all(|store| store.write_memory(&written));
    match made {
        Ok(entry) => filed(daemon, grant, &ids, &entry.id, "filed"),
        Err(error) => Outcome::Failed(error.to_string()),
    }
}

/// How the writer changes an entry already there.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    Update,
    Replace,
}

/// Why the writer may not change `entry` so, if it may not: it updates only an entry it filed,
/// never one the user wrote or corrected (`docs/memory.md`, "The memory writer", D7).
fn refused_change(entry: &flottille_core::memory::Entry, change: Change) -> Option<String> {
    let id = &entry.id;
    if entry.by == "writer" && !entry.corrected {
        return None;
    }
    let what = match change {
        Change::Update => "updates",
        Change::Replace => "replaces",
    };
    Some(format!(
        "refused: {id} was {}: the memory writer {what} only an entry it filed; write a new one \
         with related: [\"{id}\"]",
        match (entry.corrected, entry.by.as_str()) {
            (true, _) => "corrected by the user".to_owned(),
            (false, Some("flottille")) => "recorded by Flottille".to_owned(),
            (false, Some(by)) => format!("written by the {by}"),
            (false, None) => "written by another".to_owned(),
        }
    ))
}

/// The notes `ids` filed in `entry`: they leave the batch, each said (`memory.filed`).
fn filed(daemon: &Daemon, grant: &Grant, ids: &[i64], entry: &str, how: &str) -> Outcome {
    let waiting: Vec<i64> = with_run(&grant.agent, |run| {
        run.written += 1;
        let waiting = ids
            .iter()
            .copied()
            .filter(|id| !run.filed.contains(id))
            .collect();
        run.filed.extend(ids.iter().copied());
        waiting
    })
    .unwrap_or_default();
    let said = file_notes(daemon, &waiting, Some((entry, how)), None);
    let left = with_run(&grant.agent, |run| run.notes.len() - run.filed.len()).unwrap_or(0);
    let mut text = format!("{how} {entry}");
    if let Err(why) = said {
        text.push_str(&format!(" (its notes could not be marked filed: {why})"));
    }
    text.push_str(&match left {
        0 => ": every note of the batch is filed; end your turn.".to_owned(),
        n => format!(": {n} notes of the batch left to file or drop."),
    });
    Outcome::Done(text)
}

fn file_notes(
    daemon: &Daemon,
    ids: &[i64],
    entry: Option<(&str, &str)>,
    dropped: Option<&str>,
) -> Result<(), String> {
    if ids.is_empty() {
        return Ok(());
    }
    daemon
        .write_all(|store| Ok(((), store.file_memory_notes(ids, entry, dropped)?)))
        .map_err(|error| error.to_string())
}

fn drop_notes(daemon: &Daemon, grant: &Grant, asked: Asked) -> Outcome {
    let notes = match notes_named(grant, &asked.notes.unwrap_or_default()) {
        Ok(notes) => notes,
        Err(outcome) => return outcome,
    };
    let why = asked.why.unwrap_or_default();
    let why = why.trim();
    if why.is_empty() {
        return Outcome::Invalid(
            "drop: why says why the notes are not kept (a duplicate of a record, a plan, a \
             state)"
                .into(),
        );
    }
    let why = flottille_core::memory::cut(&crate::forge::masked(why), FIELD_MAX);
    let ids: Vec<i64> = with_run(&grant.agent, |run| {
        let waiting = notes
            .iter()
            .map(|note| note.id)
            .filter(|id| !run.filed.contains(id))
            .collect();
        run.filed.extend(notes.iter().map(|note| note.id));
        waiting
    })
    .unwrap_or_default();
    if let Err(error) = file_notes(daemon, &ids, None, Some(&why)) {
        return Outcome::Failed(error);
    }
    let left = with_run(&grant.agent, |run| run.notes.len() - run.filed.len()).unwrap_or(0);
    Outcome::Done(match left {
        0 => "dropped: every note of the batch is filed or dropped; end your turn.".to_owned(),
        n => format!("dropped: {n} notes of the batch left to file or drop."),
    })
}

/// The fields a type the writer defines holds, at most.
const TYPE_FIELDS_MAX: usize = 10;

/// A type's name or a field's: lower-case, one word or words joined by `_`.
fn is_word(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 40
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn define_type(daemon: &Daemon, grant: &Grant, asked: Asked) -> Outcome {
    if with_run(&grant.agent, |run| run.read_types) != Some(true) {
        return Outcome::Refused(
            "refused: read the types first ({\"action\": \"types\"}): use or widen one that \
             covers it under another name"
                .into(),
        );
    }
    let name = crate::forge::masked(asked.name.as_deref().unwrap_or_default());
    if !is_word(&name) {
        return Outcome::Invalid(
            "define_type: name is lower-case, one word or words joined by _".into(),
        );
    }
    let when = crate::forge::masked(asked.when.as_deref().unwrap_or_default().trim());
    if when.is_empty() || when.chars().count() > 500 {
        return Outcome::Invalid(
            "define_type: when says, in one or two sentences, what it is for and when to use it"
                .into(),
        );
    }
    let scopes = asked.scopes.unwrap_or_else(|| "project".to_owned());
    if !matches!(scopes.as_str(), "project" | "global" | "both") {
        return Outcome::Invalid("define_type: scopes is project, global or both".into());
    }
    let given = asked.fields.unwrap_or_default();
    if given.len() > TYPE_FIELDS_MAX {
        return Outcome::Invalid(format!(
            "define_type: a type has {TYPE_FIELDS_MAX} fields at most"
        ));
    }
    // `{"why": true}`: each field by its name, whether it is required.
    let mut fields = Vec::new();
    for (field, required) in given {
        let field = crate::forge::masked(&field);
        if !is_word(&field) {
            return Outcome::Invalid(format!(
                "define_type: a field is named in lower-case, one word or words joined by _, \
                 not {field}"
            ));
        }
        let Some(required) = required.as_bool() else {
            return Outcome::Invalid(
                "define_type: fields name each field, true when it is required".into(),
            );
        };
        fields.push(json!({"name": field, "required": required}));
    }
    // A type of the global scope is read in every project, as its entries are (D9).
    if scopes != "project" {
        // A name's words are joined by `_`: each is looked for as a word.
        let mut names = vec![name.replace('_', " ")];
        names.extend(
            fields
                .iter()
                .filter_map(|field| field["name"].as_str())
                .map(|field| field.replace('_', " ")),
        );
        let mut texts: Vec<&str> = names.iter().map(String::as_str).collect();
        texts.push(&when);
        if let Some(why) = crate::memory_clean::refused(daemon, &texts) {
            return Outcome::Refused(why);
        }
    }
    let types = daemon
        .read(|store| store.memory_types())
        .unwrap_or_default();
    if types.iter().any(|known| known["name"] == name.as_str()) {
        return Outcome::Refused(format!("refused: there is a type {name} already"));
    }
    let defined = types.iter().filter(|known| known["by"] == "writer").count();
    if defined >= WRITER_TYPES_MAX {
        return Outcome::Refused(format!(
            "refused: the memory writer has defined {WRITER_TYPES_MAX} types, the most it may: \
             use one of those"
        ));
    }
    let made = daemon.write(|store| {
        let event = store.define_memory_type(&name, &when, &scopes, &Value::Array(fields))?;
        Ok(((), Some(event)))
    });
    match made {
        Ok(()) => Outcome::Done(format!(
            "defined the type {name}: write the entry with it now"
        )),
        Err(error) => Outcome::Failed(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flottille_core::memory::Entry;

    fn entry(by: &str, corrected: bool) -> Entry {
        Entry {
            n: 7,
            id: "M-7".into(),
            project: Some("web".into()),
            bot: None,
            kind: "decision".into(),
            at: 0,
            written_at: 0,
            updated_at: 0,
            by: json!(by),
            noted_by: json!([]),
            title: "A fixed backoff".into(),
            body: String::new(),
            fields: json!({}),
            files: json!({}),
            commits: json!({}),
            state: "current".into(),
            corrected,
            outside: Vec::new(),
            filled: false,
            pinned: false,
            sources: Vec::new(),
            links: Vec::new(),
        }
    }

    #[test]
    fn the_writers_guide_says_global_or_project() {
        for said in [
            "## Global or project",
            "anything that names or depends on this project",
            "only what is about the user and would hold in any project",
            "When in doubt, it is of the project.",
            "in general words",
        ] {
            assert!(INSTRUCTIONS.contains(said), "{said}");
        }
        assert!(!INSTRUCTIONS.contains("for now"));
    }

    #[test]
    fn a_quote_is_long_enough_in_words_or_in_a_script_without_spaces() {
        assert!(long_enough("never squash my commits"));
        assert!(!long_enough("yes, go on".split_once(',').unwrap().0));
        assert!(!long_enough("go on"));
        // Chinese, Japanese and Thai are written without spaces between words.
        assert!(long_enough("推送之前一定要先变基"));
        assert!(long_enough("プッシュの前にリベース"));
        assert!(long_enough("รีเบสก่อนพุชเสมอ"));
        assert!(!long_enough("好的"));
    }

    #[test]
    fn the_writer_neither_updates_nor_replaces_an_entry_the_user_wrote_or_corrected() {
        for change in [Change::Update, Change::Replace] {
            assert_eq!(refused_change(&entry("writer", false), change), None);
            let written = refused_change(&entry("user", false), change).unwrap();
            assert!(written.contains("written by the user"), "{written}");
            let corrected = refused_change(&entry("writer", true), change).unwrap();
            assert!(corrected.contains("corrected by the user"), "{corrected}");
            let recorded = refused_change(&entry("flottille", false), change).unwrap();
            assert!(recorded.contains("recorded by Flottille"), "{recorded}");
        }
    }
}
