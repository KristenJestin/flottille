//! Signals (`docs/design.md`, "Routines"): a program of the user's says one fact, `flottille signal
//! trainer exercise-ended`, and the routines whose event it is hear it, on every machine of the
//! user's. The program declares nothing and knows nobody: Flottille says who follows it and holds
//! what comes too often, and what was said is given to the agent as data, never as the user's
//! words, never as a leave.
//!
//! The sources heard are kept, bounded, with the last data of each signal: a routine is made by
//! choosing among them. A program may describe itself with a file it ships
//! (`$XDG_DATA_HOME/flottille/signals/<source>.json`), read as data too; nothing depends on it.

use std::collections::{BTreeMap, VecDeque};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::sync::Arc;
use std::time::Duration;

use flottille_core::paths::Paths;
use flottille_core::routine::Routine;
use flottille_core::secrets;
use flottille_core::store::{earlier, now_ms};
use flottille_link::{
    FOLLOW_NAME_LIMIT, FollowList, LightFollow, LinkError, MOST_FOLLOWS, MachineMessage, Message,
    PublicKey, SIGNAL_DATA_LIMIT, Signal, json_line, names_a_signal,
};
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::across::{self, Refused};
use crate::daemon::Daemon;
use crate::link::Remote;
use crate::projects::Failure;
use crate::routines::{self, events};

/// The signals of one source heard in a minute, and those of every source together: past them, they
/// are counted, and told by the next that is heard or when the minute ends.
const A_MINUTE: u64 = 60;
const A_MINUTE_ALL: u64 = 300;
const MINUTE_MS: u64 = 60_000;
/// How long another machine that follows is waited for: past it, the signal is kept for it.
const THERE_WITHIN: Duration = Duration::from_secs(3);
/// The ids of the signals of other machines remembered: one sent again is heard once.
const HEARD_IDS: usize = 500;
/// The largest file a program describes itself with, in bytes, and the longest sentence of it.
const ABOUT_BYTES: u64 = 64 * 1024;
const SENTENCE_CHARS: usize = 300;
/// The most signals a description names, and the most fields of each.
const DESCRIBED: usize = 20;

/// What came lately, to bound it: in memory alone, so that a program that says too much writes
/// nothing.
struct Lately {
    /// Each source's minute: when it began, and how many came.
    minutes: BTreeMap<String, (u64, u64)>,
    /// The signals past the bound, by their source and name.
    over: BTreeMap<(String, String), Over>,
    /// The signals of other machines being heard or just heard, the oldest first.
    ids: VecDeque<String>,
}

/// The signals of one kind past the bound: told when the next one is heard, or when the minute
/// ends (`check`).
struct Over {
    count: u64,
    /// When the minute they came in ends.
    until: u64,
    last: Signal,
    /// The other machine the last was said on.
    from: Option<String>,
}

impl Over {
    /// The last of them, which says how many came before it, and where it was said.
    fn told(mut self) -> (Signal, Option<String>) {
        self.last.earlier = self.count - 1;
        (self.last, self.from)
    }
}

static LATELY: crate::locks::Lock<Lately> = crate::locks::Lock::named(
    "LATELY",
    Lately {
        minutes: BTreeMap::new(),
        over: BTreeMap::new(),
        ids: VecDeque::new(),
    },
);

impl Lately {
    /// Whether one more signal of `source` is heard now; it is counted when it is.
    fn has_room(&mut self, source: &str, now: u64) -> bool {
        self.minutes
            .retain(|_, (since, _)| now.saturating_sub(*since) < MINUTE_MS);
        let all: u64 = self.minutes.values().map(|(_, came)| came).sum();
        let of_it = self.minutes.get(source).map_or(0, |(_, came)| *came);
        if of_it >= A_MINUTE || all >= A_MINUTE_ALL {
            return false;
        }
        self.minutes.entry(source.to_owned()).or_insert((now, 0)).1 += 1;
        true
    }

    /// Whether the signal is heard now, saying how many before it were not; else it is counted,
    /// and the last of them kept.
    fn admits(&mut self, signal: &mut Signal, from: Option<&str>, now: u64) -> bool {
        let key = (signal.source.clone(), signal.name.clone());
        if self.has_room(&signal.source, now) {
            signal.earlier += self.over.remove(&key).map_or(0, |over| over.count);
            return true;
        }
        let count = signal.earlier + 1;
        let kinds = self.over.len();
        let since = self.minutes.get(&signal.source).map_or(now, |(at, _)| *at);
        match self.over.get_mut(&key) {
            Some(over) => {
                over.count += count;
                over.last = signal.clone();
                over.from = from.map(str::to_owned);
            }
            None if kinds < A_MINUTE_ALL as usize => {
                let over = Over {
                    count,
                    until: since + MINUTE_MS,
                    last: signal.clone(),
                    from: from.map(str::to_owned),
                };
                self.over.insert(key, over);
            }
            None => {}
        }
        false
    }

    /// The last signal of each kind past the bound whose minute ended, which says how many it
    /// stands for, and where it was said.
    fn ended(&mut self, now: u64) -> Vec<(Signal, Option<String>)> {
        let over: Vec<(String, String)> = self
            .over
            .iter()
            .filter(|(_, over)| over.until <= now)
            .map(|(key, _)| key.clone())
            .collect();
        let mut ended = Vec::new();
        for key in over {
            if self.has_room(&key.0, now)
                && let Some(over) = self.over.remove(&key)
            {
                ended.push(over.told());
            }
        }
        ended
    }
}

/// From the sweep: what a program said past the bound is told once its minute ends.
pub fn check(daemon: &Arc<Daemon>) {
    let ended = LATELY.lock().unwrap().ended(now_ms());
    for (signal, from) in ended {
        let daemon = daemon.clone();
        tokio::spawn(async move {
            let told = match from {
                Some(from) => hear(&daemon, &signal, Some(&from)).map(|_| ()),
                None => pass_on(&daemon, signal).await.map(|_| ()),
            };
            if let Err(error) = told {
                eprintln!("flottille daemon: a signal could not be kept: {error}");
            }
        });
    }
}

/// The daemon stops: what a program said past the bound is held in the store before its minute
/// ends, here and for the other machines that follow it, which are told it once they are linked.
pub async fn stopping(daemon: &Arc<Daemon>) {
    let left = std::mem::take(&mut LATELY.lock().unwrap().over);
    for (mut signal, from) in left.into_values().map(Over::told) {
        if from.is_none() {
            described_and_masked(daemon, &mut signal).await;
        }
        if let Err(error) = hear(daemon, &signal, from.as_deref()) {
            eprintln!("flottille daemon: a signal could not be kept: {error}");
        }
        if from.is_none() {
            for (machine, name, list) in crate::link::follows_elsewhere(daemon) {
                keep_for(daemon, &machine, &name, &list, &signal);
            }
        }
    }
}

/// Whether the signal `id` of another machine was heard already, or is being heard.
fn heard_already(daemon: &Daemon, id: &str) -> bool {
    {
        let mut lately = LATELY.lock().unwrap();
        if lately.ids.iter().any(|heard| heard == id) {
            return true;
        }
        lately.ids.push_back(id.to_owned());
        if lately.ids.len() > HEARD_IDS {
            lately.ids.pop_front();
        }
    }
    daemon
        .read(|store| store.signal_id_heard(id))
        .unwrap_or(false)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Say {
    source: String,
    name: String,
    #[serde(default)]
    data: Value,
}

/// The name of a source or of a signal as it is kept: trimmed, without its capitals.
pub fn word(text: &str) -> String {
    text.trim().to_lowercase()
}

/// Answers a `signal.*` request.
pub async fn call(daemon: Arc<Daemon>, method: &str, params: Value) -> Result<Value, Failure> {
    match method {
        "signal.say" => say(&daemon, serde_json::from_value(params)?).await,
        "signal.list" => {
            let listing = daemon.clone();
            crate::timings::spawn_blocking(move || list(&listing))
                .await
                .map_err(|_| Failure::new("unavailable", "Flottille is stopping"))?
        }
        method => Err(Failure::new(
            "unknown-method",
            format!("unknown method `{method}`"),
        )),
    }
}

/// A program of this machine says a signal: heard here, then on every other machine of the user's.
async fn say(daemon: &Arc<Daemon>, asked: Say) -> Result<Value, Failure> {
    let unavailable = |why: String| Failure::new("unavailable", why);
    let mut signal = Signal {
        id: flottille_core::agent::new_id().map_err(|error| unavailable(error.to_string()))?,
        source: word(&asked.source),
        name: word(&asked.name),
        data: asked.data,
        at: now_ms(),
        earlier: 0,
        about: None,
    };
    signal
        .check()
        .map_err(|why| Failure::new("invalid-params", why))?;
    let answer = |followed: Vec<Value>, counted: bool, signal: &Signal| {
        json!({"signal": {"source": signal.source, "name": signal.name},
            "followed": followed, "counted": counted})
    };
    let said = signal.clone();
    if !LATELY.lock().unwrap().admits(&mut signal, None, now_ms()) {
        return Ok(answer(Vec::new(), true, &said));
    }
    let followed = pass_on(daemon, signal)
        .await
        .map_err(|error| unavailable(error.to_string()))?;
    Ok(answer(followed, false, &said))
}

/// Gives the signal of a program of this machine what the program says of itself, and masks both,
/// before anything of it is kept or leaves.
async fn described_and_masked(daemon: &Daemon, signal: &mut Signal) {
    let (paths, source) = (daemon.paths.clone(), signal.source.clone());
    let about = crate::timings::spawn_blocking(move || described(&paths, &source))
        .await
        .ok()
        .flatten();
    let known = secrets::Secrets::new(&std::env::vars_os().collect(), &[]);
    signal.data = masked(&signal.data, &known);
    signal.about = about.map(|about| masked(&about, &known));
}

/// A signal of a program of this machine, heard here and on the user's other machines.
async fn pass_on(daemon: &Arc<Daemon>, mut signal: Signal) -> flottille_core::Result<Vec<Value>> {
    described_and_masked(daemon, &mut signal).await;
    let mut followed = hear(daemon, &signal, None)?;
    followed.extend(elsewhere(daemon, &signal).await);
    Ok(followed)
}

/// A signal said on the machine of `peer`, heard here by the same code as one said here.
pub(crate) async fn serve(
    remote: &Arc<Remote>,
    peer: &PublicKey,
    mut signal: Signal,
) -> Result<Value, Refused> {
    let name = remote
        .name_of(peer)
        .ok_or_else(|| Refused::Never("this machine is no member's".to_owned()))?;
    if remote.role_of(peer) == Some(flottille_link::Role::Viewer) {
        return Err(Refused::Never(format!(
            "{name} is a viewer: it changes nothing here"
        )));
    }
    signal.source = word(&signal.source);
    signal.name = word(&signal.name);
    signal.about = signal.about.as_ref().and_then(tidied);
    signal.check()?;
    let daemon = remote
        .daemon()
        .ok_or_else(|| Refused::Now("the daemon is stopping".to_owned()))?;
    if heard_already(&daemon, &signal.id) {
        return Ok(json!({"followed": []}));
    }
    let id = signal.id.clone();
    let followed = match LATELY
        .lock()
        .unwrap()
        .admits(&mut signal, Some(&name), now_ms())
    {
        true => None,
        // Told once its minute ends.
        false => Some(Vec::new()),
    };
    let followed = match followed {
        Some(none) => none,
        None => hear(&daemon, &signal, Some(&name)).map_err(|error| {
            LATELY.lock().unwrap().ids.retain(|heard| *heard != id);
            Refused::Now(error.to_string())
        })?,
    };
    // Remembered once it is held here: a daemon that stops in between hears it again.
    let _ = daemon.read(|store| store.keep_signal_id(&id));
    Ok(json!({"followed": followed}))
}

/// Whether a routine of the event `event` follows this signal.
fn follows(event: &Value, source: &str, name: &str) -> bool {
    event["kind"] == events::SIGNAL
        && event["source"] == source
        && event["name"]
            .as_array()
            .is_none_or(|names| names.iter().any(|followed| followed == name))
}

/// Keeps the signal, said on the machine `from` when another, and gives it to each routine here
/// that follows it: who they are, and whether each comes now or is held.
fn hear(
    daemon: &Arc<Daemon>,
    signal: &Signal,
    from: Option<&str>,
) -> flottille_core::Result<Vec<Value>> {
    let known = secrets::Secrets::new(&std::env::vars_os().collect(), &[]);
    let data = known.mask(&json_line(&signal.data));
    let about = signal.about.as_ref().map(|about| masked(about, &known));
    daemon.write(|store| {
        store
            .hear_signal(
                &signal.source,
                &signal.name,
                &data,
                signal.earlier + 1,
                about.as_ref(),
                from,
                signal.at,
            )
            .map(|()| ((), None))
    })?;
    let mut followed = Vec::new();
    for routine in daemon.read(|store| store.routines(None))? {
        let Some(event) = &routine.event else {
            continue;
        };
        if !follows(event, &signal.source, &signal.name) {
            continue;
        }
        let bot = routine
            .bot
            .as_deref()
            .filter(|_| routine.wakes_bot)
            .and_then(|bot| crate::bot_sessions::bot_named(daemon, bot));
        let answer = |state: &str, until: Option<u64>| {
            json!({"routine": routine.name, "bot": bot, "machine": null, "state": state,
                "until": until})
        };
        if routine.paused {
            followed.push(answer("paused", None));
            continue;
        }
        if signal.earlier > 0 {
            events::arrive(daemon, &routine, &earlier(signal.earlier));
        }
        events::arrive(daemon, &routine, &said(&routine, signal, from, &data));
        // Taken since: it came.
        let until = daemon
            .read(|store| store.routine_held_at(&routine.id))?
            .filter(|at| *at > now_ms() + events::GATHER_MS);
        // One that cannot take it now says no hour: it does once it can.
        let state = match until.is_some() || events::busy(daemon, &routine) {
            true => "held",
            false => "woken",
        };
        followed.push(answer(state, until));
    }
    if !followed.is_empty() {
        // Those said together are told together: they come once the first has waited a moment.
        let daemon = Arc::downgrade(daemon);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(events::GATHER_MS + 50)).await;
            if let Some(daemon) = daemon.upgrade() {
                events::fire_held(&daemon);
            }
        });
    }
    Ok(followed)
}

/// The start of the line that says a signal, before when it was said.
fn line_start(source: &str, name: &str) -> String {
    format!("{source} {name} (")
}

/// The signal as its routine tells it, on one line: when, in the routine's zone, and where.
fn said(routine: &Routine, signal: &Signal, from: Option<&str>, data: &str) -> String {
    let when = i64::try_from(signal.at)
        .ok()
        .and_then(|at| Timestamp::from_millisecond(at).ok())
        .map(|at| {
            at.to_zoned(routines::zone_of(routine))
                .strftime("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default();
    let place = from.map(|from| format!(", on {from}")).unwrap_or_default();
    let data = match signal.data.is_null() {
        true => String::new(),
        false => format!(": {data}"),
    };
    format!(
        "{}{when}{place}){data}",
        line_start(&signal.source, &signal.name)
    )
}

// The other machines.

/// What this machine's routines follow, as the others keep it.
pub(crate) fn followed_here(daemon: &Daemon) -> FollowList {
    let shown = |text: &str| -> String {
        text.chars()
            .filter(|c| !c.is_control() && !flottille_link::hidden(*c))
            .take(FOLLOW_NAME_LIMIT)
            .collect()
    };
    let follows = daemon
        .read(|store| store.routines(None))
        .unwrap_or_default()
        .iter()
        .filter(|routine| !routine.paused)
        .filter_map(|routine| {
            let event = routine.event.as_ref()?;
            (event["kind"] == events::SIGNAL).then(|| LightFollow {
                source: event["source"].as_str().unwrap_or_default().to_owned(),
                names: event["name"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|name| name.as_str().map(str::to_owned))
                    .collect(),
                routine: shown(&routine.name),
                bot: routine
                    .bot
                    .as_deref()
                    .filter(|_| routine.wakes_bot)
                    .and_then(|bot| crate::bot_sessions::bot_named(daemon, bot))
                    .map(|name| shown(&name)),
            })
        })
        .take(MOST_FOLLOWS)
        .collect();
    FollowList { follows }
}

/// Sends the signal to each other machine of the user's: who it woke there, or who it waits for
/// while their machine is off.
async fn elsewhere(daemon: &Arc<Daemon>, signal: &Signal) -> Vec<Value> {
    let Ok(remote) = crate::link::remote_of(daemon) else {
        return Vec::new();
    };
    let machines = crate::link::follows_elsewhere(daemon);
    let sendings = machines.into_iter().map(|(machine, name, list)| {
        let remote = remote.clone();
        async move { there(daemon, &remote, &machine, &name, &list, signal).await }
    });
    futures::future::join_all(sendings)
        .await
        .into_iter()
        .flatten()
        .collect()
}

async fn there(
    daemon: &Arc<Daemon>,
    remote: &Arc<Remote>,
    machine: &str,
    name: &str,
    list: &FollowList,
    signal: &Signal,
) -> Vec<Value> {
    let on_it = |mut followed: Value| {
        followed["machine"] = json!(name);
        followed
    };
    // One that waits already goes first: this one goes after it.
    if !across::signals_wait(daemon, machine)
        && let Ok((link, _)) = remote.link_to(name)
    {
        let message = Message::Machine(MachineMessage::Signal(Box::new(signal.clone())));
        match tokio::time::timeout(THERE_WITHIN, remote.send(&link, &message)).await {
            Ok(Ok(answer)) if answer["later"].is_null() => {
                return answer["followed"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .cloned()
                    .map(on_it)
                    .collect();
            }
            Ok(Err(LinkError::Declined { reason, .. })) => {
                eprintln!("flottille daemon: {name} did not take a signal: {reason}");
                return Vec::new();
            }
            _ => {}
        }
    }
    keep_for(daemon, machine, name, list, signal)
}

/// Keeps the signal for the machine `machine`, named `name`, when a routine of its `list` follows
/// it: who it waits for there.
fn keep_for(
    daemon: &Arc<Daemon>,
    machine: &str,
    name: &str,
    list: &FollowList,
    signal: &Signal,
) -> Vec<Value> {
    let followers: Vec<&LightFollow> = list
        .follows
        .iter()
        .filter(|follow| {
            follow.source == signal.source
                && (follow.names.is_empty() || follow.names.contains(&signal.name))
        })
        .collect();
    if followers.is_empty() {
        return Vec::new();
    }
    let state = match across::keep_signal(daemon, machine, name, signal) {
        Ok(()) => "waits",
        Err(why) => {
            eprintln!("flottille daemon: a signal is not kept for {name}: {why}");
            "lost"
        }
    };
    followers
        .into_iter()
        .map(|follow| {
            json!({"routine": follow.routine, "bot": follow.bot, "machine": name,
                "state": state, "until": null})
        })
        .collect()
}

// What a program says of itself.

/// The folder programs put the file that describes them in, one a source.
fn folder(paths: &Paths) -> std::path::PathBuf {
    paths.data.join("signals")
}

/// What the program `source` of this machine says of itself, if it does: a file that cannot be
/// read is none. It reads a file: called on a blocking thread.
fn described(paths: &Paths, source: &str) -> Option<Value> {
    let path = folder(paths).join(format!("{source}.json"));
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        // A pipe there would hold the daemon for ever.
        .custom_flags(libc::O_NONBLOCK)
        .open(&path)
        .ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > ABOUT_BYTES {
        return None;
    }
    let mut text = String::new();
    file.by_ref()
        .take(ABOUT_BYTES)
        .read_to_string(&mut text)
        .ok()?;
    tidied(&serde_json::from_str(&text).ok()?)
}

/// One sentence of a description: on one line, with no invisible character, cut.
fn sentence(value: &Value) -> Option<String> {
    let text: String = value
        .as_str()?
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control() && !flottille_link::hidden(*c))
        .take(SENTENCE_CHARS)
        .collect();
    (!text.is_empty()).then_some(text)
}

/// A description, whatever its file holds: `about`, `read_more`, and for each of its `signals` its
/// `about` and its `fields`, each a sentence; nothing else. `None` when it says nothing.
fn tidied(given: &Value) -> Option<Value> {
    let mut signals = Map::new();
    for (name, signal) in given["signals"].as_object().into_iter().flatten() {
        let name = word(name);
        if !names_a_signal(&name) || signals.len() >= DESCRIBED {
            continue;
        }
        let fields: Map<String, Value> = signal["fields"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(field, about)| Some((sentence(&json!(field))?, json!(sentence(about)?))))
            .take(DESCRIBED)
            .collect();
        signals.insert(
            name,
            json!({"about": sentence(&signal["about"]), "fields": fields}),
        );
    }
    let mut tidied = json!({"about": sentence(&given["about"]),
        "read_more": sentence(&given["read_more"]), "signals": signals});
    let long = |value: &Value| value.to_string().chars().count() > SIGNAL_DATA_LIMIT;
    if long(&tidied) {
        for (_, signal) in tidied["signals"].as_object_mut().into_iter().flatten() {
            signal["fields"] = json!({});
        }
    }
    let says = tidied["about"].is_string()
        || tidied["read_more"].is_string()
        || tidied["signals"].as_object().is_some_and(|s| !s.is_empty());
    (says && !long(&tidied)).then_some(tidied)
}

/// `value` with each of its texts masked.
fn masked(value: &Value, known: &secrets::Secrets) -> Value {
    match value {
        Value::String(text) => json!(known.mask(text)),
        Value::Array(items) => items.iter().map(|item| masked(item, known)).collect(),
        Value::Object(fields) => fields
            .iter()
            .map(|(key, value)| (known.mask(key), masked(value, known)))
            .collect::<Map<_, _>>()
            .into(),
        other => other.clone(),
    }
}

/// What the source of the routine's event says of itself and of the signals `trigger` tells, in
/// lines; `None` for any other event and for a program that says nothing.
pub(crate) fn about(daemon: &Daemon, routine: &Routine, trigger: &str) -> Option<String> {
    let event = routine.event.as_ref()?;
    if event["kind"] != events::SIGNAL {
        return None;
    }
    let source = event["source"].as_str()?;
    let about = daemon
        .read(|store| store.signal_source_about(source))
        .ok()??;
    let mut lines = Vec::new();
    if let Some(said) = about["about"].as_str() {
        lines.push(format!("What {source} says it is: {said}"));
    }
    if let Some(more) = about["read_more"].as_str() {
        lines.push(format!("To read more of it: {more}"));
    }
    for (name, signal) in about["signals"].as_object().into_iter().flatten() {
        let start = line_start(source, name);
        if !trigger.lines().any(|line| line.starts_with(&start)) {
            continue;
        }
        let mut parts: Vec<String> = signal["about"]
            .as_str()
            .map(str::to_owned)
            .into_iter()
            .collect();
        parts.extend(
            signal["fields"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(field, about)| format!("{field}: {}", about.as_str().unwrap_or_default())),
        );
        if !parts.is_empty() {
            lines.push(format!("What it says {name} is: {}", parts.join("; ")));
        }
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// `signal.list`: the sources heard, the last first, each with its signals and their last data,
/// then the programs of this machine that describe themselves and said nothing yet. It reads the
/// folder of the descriptions: called on a blocking thread.
pub(crate) fn list(daemon: &Daemon) -> Result<Value, Failure> {
    let mut sources: Vec<Value> = Vec::new();
    let of = |about: &Option<Value>, signals: Vec<Value>| -> Vec<Value> {
        let described = about
            .as_ref()
            .map_or(&Value::Null, |about| &about["signals"]);
        let mut signals = signals;
        for signal in &mut signals {
            let name = signal["name"].as_str().unwrap_or_default().to_owned();
            signal["about"] = described[&name]["about"].clone();
            signal["fields"] = described[&name]["fields"].clone();
        }
        for (name, signal) in described.as_object().into_iter().flatten() {
            if !signals.iter().any(|heard| heard["name"] == name.as_str()) {
                signals.push(json!({"name": name, "about": signal["about"],
                    "fields": signal["fields"], "data": null, "count": 0, "at": null}));
            }
        }
        signals
    };
    for heard in daemon.read(|store| store.signals_heard())? {
        let about = &heard.about;
        sources.push(json!({
            "source": heard.source,
            "about": about.as_ref().map(|about| &about["about"]),
            "read_more": about.as_ref().map(|about| &about["read_more"]),
            "machine": heard.machine,
            "at": heard.at,
            "signals": of(about, heard.signals),
        }));
    }
    let known = secrets::Secrets::new(&std::env::vars_os().collect(), &[]);
    let mut silent: Vec<String> = std::fs::read_dir(folder(&daemon.paths))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            Some(name.strip_suffix(".json")?.to_owned())
        })
        .filter(|source| names_a_signal(source) && *source == word(source))
        .filter(|source| {
            !sources
                .iter()
                .any(|heard| heard["source"] == source.as_str())
        })
        .collect();
    silent.sort();
    for source in silent.into_iter().take(DESCRIBED) {
        if let Some(about) = described(&daemon.paths, &source) {
            let about = masked(&about, &known);
            sources.push(json!({"source": source, "about": about["about"],
                "read_more": about["read_more"], "machine": null, "at": null,
                "signals": of(&Some(about), Vec::new())}));
        }
    }
    Ok(json!({"sources": sources}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_description_is_sentences_and_nothing_else() {
        let tidy = tidied(&json!({"about": "A training\n app", "run": "rm -rf /",
            "signals": {"Exercise-ended": {"about": "It ended", "fields": {"score": "out of 100",
                "odd": 7}}, "../x": {"about": "no"}}}))
        .unwrap();
        assert_eq!(
            tidy,
            json!({"about": "A training app", "read_more": null,
                "signals": {"exercise-ended": {"about": "It ended",
                    "fields": {"score": "out of 100"}}}})
        );
        for nothing in [json!(null), json!([]), json!({"about": 7}), json!("x")] {
            assert!(tidied(&nothing).is_none(), "{nothing}");
        }
    }

    fn signal(name: &str, data: u64) -> Signal {
        Signal {
            id: format!("{name}-{data}"),
            source: "trainer".into(),
            name: name.into(),
            data: json!(data),
            at: 0,
            earlier: 0,
            about: None,
        }
    }

    fn lately() -> Lately {
        Lately {
            minutes: BTreeMap::new(),
            over: BTreeMap::new(),
            ids: VecDeque::new(),
        }
    }

    #[test]
    fn seventy_one_signals_are_counted_seventy_one_times() {
        let mut lately = lately();
        let mut told = 0;
        for n in 0..70 {
            let mut one = signal("ended", n);
            if lately.admits(&mut one, None, 0) {
                told += one.earlier + 1;
            }
        }
        assert_eq!(told, A_MINUTE);
        let mut next = signal("ended", 70);
        assert!(lately.admits(&mut next, None, MINUTE_MS));
        assert_eq!(told + next.earlier + 1, 71);
        assert!(lately.ended(3 * MINUTE_MS).is_empty(), "told already");
    }

    #[test]
    fn the_end_of_a_burst_is_told_when_its_minute_ends() {
        let mut lately = lately();
        for n in 0..70 {
            lately.admits(&mut signal("ended", n), Some("server"), 0);
        }
        assert!(lately.ended(MINUTE_MS - 1).is_empty());
        let ended = lately.ended(MINUTE_MS);
        assert_eq!(ended.len(), 1);
        let (last, from) = &ended[0];
        assert_eq!((last.earlier, &last.data), (9, &json!(69)));
        assert_eq!(from.as_deref(), Some("server"));
        assert!(lately.ended(3 * MINUTE_MS).is_empty());
    }
}
