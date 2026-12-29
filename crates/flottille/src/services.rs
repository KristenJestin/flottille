//! The services of the machine (`docs/projects.md`, "Services"): defined once in
//! `services.toml`, each run once for every project and workspace by the daemon, on demand only,
//! as a run of no agent and no project (`runs.rs`), so that its output is kept, masked and read
//! as a run's is, and it stops with the daemon. The `service.*` methods, the agents' `services`
//! tool, and what starts the services a task needs before it runs.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use flottille_core::project::{Ready, TaskUrl};
use flottille_core::run::{Readiness, RunState};
use flottille_core::service::{self, Service};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::mcp::{Grant, Outcome};
use crate::place::{Place, Resolved};
use crate::projects::Failure;
use crate::runs;

type Answer = Result<Value, Failure>;

/// How long what needs a service waits for it to be ready before it is refused.
pub const READY_LIMIT: Duration = Duration::from_secs(120);
/// The lines of a service's output `show` gives.
const SHOWN_LINES: usize = 20;
/// The lines of output `service.output` gives by default and at most.
const TAIL_LINES: usize = 200;
const TAIL_LINES_MAX: usize = 1000;
/// How often a service a running task needs is tried at its address, when it runs outside
/// Flottille; one Flottille runs is known to end at once.
const FOLLOW_EVERY: Duration = Duration::from_secs(15);

/// [`FOLLOW_EVERY`], or, in a test build, `FLOTTILLE_TEST_FOLLOW_MS`: a test sees the follower
/// turn many times without waiting minutes for it.
fn follow_every() -> Duration {
    if cfg!(debug_assertions)
        && let Some(ms) = std::env::var("FLOTTILLE_TEST_FOLLOW_MS")
            .ok()
            .and_then(|ms| ms.parse().ok())
    {
        return Duration::from_millis(ms);
    }
    FOLLOW_EVERY
}

/// What the daemon knows of its services besides their file.
#[derive(Default)]
pub struct Live {
    known: Mutex<HashMap<String, Known>>,
    /// One start at a time for each service: a second waits, then finds it running.
    starting: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// One write of the file at a time.
    writing: Mutex<()>,
    /// The services followed while a run going on needs them (`follow_needs`).
    following: Mutex<HashSet<String>>,
}

#[derive(Clone, Default)]
struct Known {
    /// Its run, going on or the last one.
    run: Option<String>,
    /// It answered its probe before Flottille started it.
    outside: bool,
    /// Why its last start failed before it ran.
    failed: Option<String>,
    /// The digest of what its last start ran (`digest_of`).
    started: Option<String>,
}

impl Live {
    /// The runs of the services Flottille started, going on or ended.
    pub(crate) fn runs(&self) -> HashSet<String> {
        self.known
            .lock()
            .unwrap()
            .values()
            .filter_map(|known| known.run.clone())
            .collect()
    }

    fn lock_of(&self, name: &str) -> Arc<tokio::sync::Mutex<()>> {
        self.starting
            .lock()
            .unwrap()
            .entry(name.to_owned())
            .or_default()
            .clone()
    }

    fn known(&self, name: &str) -> Known {
        self.known
            .lock()
            .unwrap()
            .get(name)
            .cloned()
            .unwrap_or_default()
    }

    fn set(&self, name: &str, known: Known) {
        self.known.lock().unwrap().insert(name.to_owned(), known);
    }
}

/// How a service is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Stopped,
    Starting,
    Ready,
    /// It runs and says no ready.
    Running,
    /// It answered before Flottille started it: someone else runs it.
    Outside,
    Failed,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Stopped => "stopped",
            State::Starting => "starting",
            State::Ready => "ready",
            State::Running => "running",
            State::Outside => "outside",
            State::Failed => "failed",
        }
    }

    fn runs(self) -> bool {
        matches!(
            self,
            State::Starting | State::Ready | State::Running | State::Outside
        )
    }
}

/// A service as it is now: its state, why when it failed, its run and its address.
struct Now {
    state: State,
    why: Option<String>,
    run: Option<String>,
    url: Option<String>,
}

// The file.

fn file(daemon: &Daemon) -> std::path::PathBuf {
    daemon.paths.config.join(service::FILE)
}

/// The services of the file, none when there is no file.
pub fn load(daemon: &Daemon) -> Result<BTreeMap<String, Service>, Failure> {
    match std::fs::read_to_string(file(daemon)) {
        Ok(text) => service::parse(&text).map_err(|why| Failure::new("invalid-config", why)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(error) => Err(Failure::new(
            "unavailable",
            format!("{}: cannot be read: {error}", service::FILE),
        )),
    }
}

fn find<'a>(services: &'a BTreeMap<String, Service>, name: &str) -> Result<&'a Service, Failure> {
    services.get(name).ok_or_else(|| {
        Failure::new(
            "not-found",
            format!(
                "there is no service {name} in {}: the services are {}",
                service::FILE,
                listed(services.keys())
            ),
        )
    })
}

fn listed<'a>(names: impl Iterator<Item = &'a String>) -> String {
    let names: Vec<&str> = names.map(String::as_str).collect();
    match names.is_empty() {
        true => "none".into(),
        false => names.join(", "),
    }
}

/// Rewrites the file where it stands, keeping what the user wrote around the entry: refused,
/// nothing written, when the file would no longer be one the daemon can use.
fn rewrite(
    daemon: &Daemon,
    change: impl FnOnce(&BTreeMap<String, Service>, &mut toml_edit::DocumentMut) -> Result<(), Failure>,
) -> Result<BTreeMap<String, Service>, Failure> {
    let _writing = daemon.services.writing.lock().unwrap();
    let path = file(daemon);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(Failure::new("unavailable", error.to_string())),
    };
    let services = service::parse(&text).map_err(|why| Failure::new("invalid-config", why))?;
    let mut document: toml_edit::DocumentMut = text
        .parse()
        .map_err(|error| Failure::new("invalid-config", format!("{}: {error}", service::FILE)))?;
    change(&services, &mut document)?;
    let written = document.to_string();
    let services = service::parse(&written).map_err(Failure::refused)?;
    std::fs::create_dir_all(&daemon.paths.config)
        .map_err(|error| Failure::new("unavailable", error.to_string()))?;
    let writing = daemon.paths.config.join(format!(".{}.tmp", service::FILE));
    std::fs::write(&writing, &written)
        .and_then(|()| std::fs::rename(&writing, &path))
        .map_err(|error| Failure::new("unavailable", error.to_string()))?;
    Ok(services)
}

/// Writes the service under `[services.<name>]`, in place of what was there.
fn write(
    document: &mut toml_edit::DocumentMut,
    name: &str,
    service: &Service,
) -> Result<(), Failure> {
    for line in std::iter::once(service.line.as_str()).chain(service.other_lines()) {
        flottille_core::command::split_line(line).map_err(Failure::refused)?;
    }
    let not_a_table = |key: String| {
        Failure::new(
            "invalid-config",
            format!("{}: {key}: must be a table", service::FILE),
        )
    };
    let services = document.entry("services").or_insert_with(|| {
        let mut services = toml_edit::Table::new();
        services.set_implicit(true);
        toml_edit::Item::Table(services)
    });
    let services = services
        .as_table_like_mut()
        .ok_or_else(|| not_a_table("services".into()))?;
    if services.get(name).is_none() {
        services.insert(name, toml_edit::Item::Table(toml_edit::Table::new()));
    }
    let entry = services
        .get_mut(name)
        .and_then(toml_edit::Item::as_table_like_mut)
        .ok_or_else(|| not_a_table(format!("services.{name}")))?;
    match &service.folder {
        Some(folder) => entry.insert("folder", toml_edit::value(folder)),
        None => entry.remove("folder"),
    };
    entry.insert("line", toml_edit::value(&service.line));
    if service.needs.is_empty() {
        entry.remove("needs");
    } else {
        entry.insert(
            "needs",
            toml_edit::value(service.needs.iter().collect::<toml_edit::Array>()),
        );
    }
    let inline = |key: &str, text: &str| {
        let mut table = toml_edit::InlineTable::new();
        table.insert(key, text.into());
        toml_edit::value(table)
    };
    match service.ready.as_deref() {
        Some(Ready::Line(text)) => entry.insert("ready", inline("line", text)),
        Some(Ready::Url(url)) => entry.insert("ready", inline("url", url)),
        Some(Ready::Command(line)) => entry.insert("ready", inline("command", line)),
        None => entry.remove("ready"),
    };
    match service.url.as_deref() {
        Some(TaskUrl::Address(url)) => entry.insert("url", toml_edit::value(url)),
        Some(TaskUrl::Command { command }) => entry.insert("url", inline("command", command)),
        None => entry.remove("url"),
    };
    if service.ask_before_running {
        entry.insert("ask_before_running", toml_edit::value(true));
    } else {
        entry.remove("ask_before_running");
    }
    Ok(())
}

/// What an add or an edit gives: each key left out is unchanged (an add starts from nothing);
/// `null` removes `folder`, `ready` and `url`.
#[derive(Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Keys {
    #[serde(default, deserialize_with = "present")]
    folder: Option<Option<String>>,
    line: Option<String>,
    needs: Option<Vec<String>>,
    #[serde(default, deserialize_with = "present")]
    ready: Option<Option<Box<Ready>>>,
    #[serde(default, deserialize_with = "present")]
    url: Option<Option<Box<TaskUrl>>>,
    ask_before_running: Option<bool>,
}

/// A field given, `null` (and `""`, which the window sends for none) included.
fn present<'de, D: Deserializer<'de>, T: serde::de::DeserializeOwned>(
    deserializer: D,
) -> Result<Option<Option<T>>, D::Error> {
    match Value::deserialize(deserializer)? {
        Value::Null => Ok(Some(None)),
        Value::String(text) if text.is_empty() => Ok(Some(None)),
        value => serde_json::from_value(value)
            .map(|value| Some(Some(value)))
            .map_err(serde::de::Error::custom),
    }
}

impl Keys {
    /// The service as these keys leave `was`; an add needs a line.
    fn applied(&self, was: Option<&Service>) -> Result<Service, String> {
        let mut service = match was {
            Some(was) => was.clone(),
            None => Service {
                folder: None,
                line: self.line.clone().ok_or("an add needs a line")?,
                needs: Vec::new(),
                ready: None,
                url: None,
                ask_before_running: false,
            },
        };
        if let Some(folder) = &self.folder {
            service.folder = folder.clone().filter(|f| !f.trim().is_empty());
        }
        if let Some(line) = &self.line {
            service.line = line.trim().to_owned();
        }
        if let Some(needs) = &self.needs {
            service.needs = needs.clone();
        }
        if let Some(ready) = &self.ready {
            service.ready = ready.clone();
        }
        if let Some(url) = &self.url {
            service.url = url.clone();
        }
        if let Some(ask) = self.ask_before_running {
            service.ask_before_running = ask;
        }
        Ok(service)
    }
}

/// Adds the service (`edit` false) or changes it, and says so (`service.changed`): `by` the agent
/// that wrote it, `None` for the user.
fn put(
    daemon: &Daemon,
    name: &str,
    keys: &Keys,
    edit: bool,
    by: Option<&str>,
) -> Result<Service, Failure> {
    // An agent's row is written before the file, so that its lines are never read as the user's,
    // and put back when the file is not written; the user's is cleared once the file is.
    let was = match by {
        Some(_) => {
            let was = daemon
                .read(|store| store.service_writer(name))
                .map_err(|error| Failure::new("unavailable", error.to_string()))?;
            written_by(daemon, name, by)?;
            Some(was)
        }
        None => None,
    };
    let rewritten = rewrite(daemon, |services, document| {
        let was = services.get(name);
        match (edit, was) {
            (false, Some(_)) => {
                return Err(Failure::refused(format!(
                    "there is already a service {name}: edit it, or remove it first"
                )));
            }
            (true, None) => {
                find(services, name)?;
            }
            _ => {}
        }
        let service = keys.applied(was).map_err(Failure::refused)?;
        write(document, name, &service)
    });
    let services = match (rewritten, was) {
        (Ok(services), _) => services,
        (Err(failure), Some(was)) => {
            let _ = written_by(daemon, name, was.as_deref());
            return Err(failure);
        }
        (Err(failure), None) => return Err(failure),
    };
    if by.is_none() {
        written_by(daemon, name, None)?;
    }
    let change = if edit { "edited" } else { "added" };
    let _ = daemon.emit(
        "service.changed",
        json!({"service": name, "change": change}),
    );
    Ok(services[name].clone())
}

/// Removes the service: refused while another service or a project's task needs it.
fn remove(daemon: &Daemon, name: &str) -> Result<(), Failure> {
    let needed_by = needed_by_said(daemon, name);
    if !needed_by.is_empty() {
        return Err(Failure::refused(format!(
            "{} need the service {name}: change them first",
            needed_by.join(", ")
        )));
    }
    rewrite(daemon, |services, document| {
        find(services, name)?;
        if let Some((other, _)) = services
            .iter()
            .find(|(_, service)| service.needs.iter().any(|need| need == name))
        {
            return Err(Failure::refused(format!(
                "the service {other} needs {name}: change it first"
            )));
        }
        if let Some(table) = document
            .get_mut("services")
            .and_then(toml_edit::Item::as_table_like_mut)
        {
            table.remove(name);
        }
        Ok(())
    })?;
    written_by(daemon, name, None)?;
    let _ = daemon.emit(
        "service.changed",
        json!({"service": name, "change": "removed"}),
    );
    Ok(())
}

fn written_by(daemon: &Daemon, name: &str, by: Option<&str>) -> Result<(), Failure> {
    daemon
        .write(|store| {
            store
                .set_service_writer(name, by)
                .map(|()| ((), None::<flottille_core::protocol::Event>))
        })
        .map_err(|error| Failure::new("unavailable", error.to_string()))
}

/// Whether an agent wrote the service last: its lines are judged again when another agent's call
/// starts it. One that cannot be read is taken as an agent's.
pub fn by_an_agent(daemon: &Daemon, name: &str) -> bool {
    !matches!(daemon.read(|store| store.service_writer(name)), Ok(None))
}

/// By service, the projects whose tasks need it, directly or through what another service
/// needs, each with those tasks. The projects' files are read once for all the services.
type Needed = BTreeMap<String, Vec<(String, Vec<String>)>>;

fn needed(daemon: &Daemon, services: &BTreeMap<String, Service>) -> Needed {
    let loaded = daemon
        .projects
        .lock()
        .unwrap()
        .registry()
        .load_all()
        .unwrap_or_default();
    let mut needed = Needed::new();
    for project in &loaded.projects {
        let mut by_service: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (task, settings) in &project.tasks {
            for service in service::in_order(services, &settings.needs) {
                by_service.entry(service).or_default().push(task.clone());
            }
        }
        for (service, tasks) in by_service {
            needed
                .entry(service)
                .or_default()
                .push((project.name.clone(), tasks));
        }
    }
    needed
}

/// The projects whose tasks need the service, each with those tasks: `app (api, web)` in words.
fn needed_by(daemon: &Daemon, name: &str) -> Vec<(String, Vec<String>)> {
    let services = load(daemon).unwrap_or_default();
    needed(daemon, &services).remove(name).unwrap_or_default()
}

/// [`needed_by`] in words: `app (api, web)`.
fn needed_by_said(daemon: &Daemon, name: &str) -> Vec<String> {
    needed_by(daemon, name)
        .into_iter()
        .map(|(project, tasks)| format!("{project} ({})", tasks.join(", ")))
        .collect()
}

// How a service is.

fn now(daemon: &Daemon, name: &str) -> Now {
    let known = daemon.services.known(name);
    if let Some(id) = &known.run
        && let Some(view) = runs::view(daemon, id)
    {
        let run = view.run;
        let url = run.url.clone();
        let (state, why) = match (run.state, run.ready) {
            (RunState::Running, Some(Readiness::Starting)) => (State::Starting, None),
            (RunState::Running, Some(Readiness::Ready)) => (State::Ready, None),
            (RunState::Running, _) => (State::Running, None),
            (RunState::Exited, ready) => {
                let how = match (run.exit_code, run.signal) {
                    (Some(code), _) => format!("it exited with code {code}"),
                    (None, Some(signal)) => format!("it was killed by signal {signal}"),
                    _ => "it ended".to_owned(),
                };
                let before = if ready == Some(Readiness::Missed) {
                    " before it was ready"
                } else {
                    ""
                };
                let why = match last_line(&view.output) {
                    Some(line) => format!("{how}{before}: {line}"),
                    None => format!("{how}{before}"),
                };
                (State::Failed, Some(why))
            }
            (RunState::Stopped | RunState::Interrupted, _) => (State::Stopped, None),
        };
        if state.runs() || !known.outside {
            return Now {
                state,
                why,
                run: Some(run.id),
                url,
            };
        }
    }
    if known.outside {
        return Now {
            state: State::Outside,
            why: None,
            run: None,
            url: None,
        };
    }
    if let Some(why) = known.failed {
        return Now {
            state: State::Failed,
            why: Some(why),
            run: None,
            url: None,
        };
    }
    Now {
        state: State::Stopped,
        why: None,
        run: known.run,
        url: None,
    }
}

fn last_line(output: &str) -> Option<String> {
    output
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| line.chars().take(300).collect())
}

/// A service as the protocol shows it.
/// `needed` is [`needed`]'s, read once for every service shown.
fn to_json(
    daemon: &Daemon,
    services: &BTreeMap<String, Service>,
    needed: &Needed,
    name: &str,
) -> Value {
    let service = &services[name];
    let now = now(daemon, name);
    let home = flottille_core::place::home();
    let folder = service.folder_in(home.as_deref()).ok();
    let address = now.url.clone().or_else(|| match service.url.as_deref() {
        Some(TaskUrl::Address(url)) => Some(url.clone()),
        _ => None,
    });
    let stopped: Vec<&String> = service
        .needs
        .iter()
        .filter(|need| !now_of(daemon, need).runs())
        .collect();
    let going = runs::needing(daemon, name);
    json!({
        "name": name,
        "folder": folder,
        "line": service.line,
        "needs": service.needs,
        "ready": service.ready,
        "url": service.url,
        "ask_before_running": service.ask_before_running,
        "state": now.state.as_str(),
        "why": now.why,
        "run": now.run,
        "address": address,
        "needs_stopped": stopped,
        "needed_by": needed
            .get(name)
            .into_iter()
            .flatten()
            .map(|(project, tasks)| {
                // Those of its tasks that run now.
                let running: Vec<&String> = tasks
                    .iter()
                    .filter(|task| {
                        going
                            .iter()
                            .any(|run| &run.project == project && &run.name == *task)
                    })
                    .collect();
                json!({"project": project, "tasks": tasks, "running": running})
            })
            .collect::<Vec<_>>(),
        "needed_now": needed_now(daemon, name)
            .into_iter()
            .map(|(said, _)| said)
            .collect::<Vec<_>>(),
    })
}

fn now_of(daemon: &Daemon, name: &str) -> State {
    now(daemon, name).state
}

/// What a call may start before what it names, which Flottille does not run now: the services a
/// task needs (`run`) or a service needs (`services start`), in the order they start. One seen
/// running outside Flottille is among them: it is started if it no longer answers.
pub fn started_first(daemon: &Daemon, place: &Place, tool: &str, args: &Value) -> Vec<String> {
    let Ok(services) = load(daemon) else {
        return Vec::new();
    };
    let (needs, own) = match tool {
        "run" => return first_of(daemon, &services, &runs::needs_of(daemon, place, args)),
        "services" if args["action"] == "start" => match args["name"].as_str() {
            Some(name) if services.contains_key(name) => (vec![name.to_owned()], Some(name)),
            _ => return Vec::new(),
        },
        _ => return Vec::new(),
    };
    let mut first = first_of(daemon, &services, &needs);
    first.retain(|name| Some(name.as_str()) != own);
    first
}

/// The services a task that `needs` them starts first, as [`started_first`] says those of a call.
pub fn needed_first(daemon: &Daemon, needs: &[String]) -> Vec<String> {
    load(daemon).map_or_else(
        |_| Vec::new(),
        |services| first_of(daemon, &services, needs),
    )
}

fn first_of(
    daemon: &Daemon,
    services: &BTreeMap<String, Service>,
    needs: &[String],
) -> Vec<String> {
    service::in_order(services, needs)
        .into_iter()
        .filter(|name| !flottille_runs(daemon, name))
        .collect()
}

/// Whether Flottille runs the service now: what it started and has not ended.
fn flottille_runs(daemon: &Daemon, name: &str) -> bool {
    let known = daemon.services.known(name);
    known.run.is_some_and(|id| runs::is_going(daemon, &id))
}

/// Probes again each service seen running outside Flottille whose `ready` is an address: one that
/// no longer answers is shown as it is, stopped. Only a connection is tried: a `ready` or `url`
/// command is a line the gate has not judged for this read, and is left to the next start. A
/// service being started is left to its start.
async fn probed(daemon: &Arc<Daemon>, services: &BTreeMap<String, Service>) {
    for (name, service) in services {
        tried_again(daemon, name, service, false).await;
    }
}

/// [`probed`], of one service. With `back`, for what follows it while a run needs it, one that
/// Flottille does not run and that answers again is seen running outside Flottille again.
async fn tried_again(daemon: &Daemon, name: &str, service: &Service, back: bool) {
    let Some(address) = runs::service_address(service) else {
        return;
    };
    let lock = daemon.services.lock_of(name);
    let Ok(_starting) = lock.try_lock() else {
        return;
    };
    let known = daemon.services.known(name);
    if !(known.outside || back)
        || known
            .run
            .as_ref()
            .is_some_and(|id| runs::is_going(daemon, id))
    {
        return;
    }
    let answers = crate::ready::answers(&address).await;
    if answers != known.outside {
        daemon.services.set(
            name,
            Known {
                outside: answers,
                ..known
            },
        );
    }
}

// What a running task needs.

/// The services `needs` names, those they need included, in the order they start; the names
/// alone when the file cannot be read.
pub fn reached(daemon: &Daemon, needs: &[String]) -> Vec<String> {
    if needs.is_empty() {
        return Vec::new();
    }
    match load(daemon) {
        Ok(services) => service::in_order(&services, needs),
        Err(_) => needs.to_vec(),
    }
}

/// A run that needs these services started: each is followed while a run going on needs it,
/// one follower by service.
pub fn follow_needs(daemon: &Arc<Daemon>, needs: &[String]) {
    for name in needs {
        if daemon
            .services
            .following
            .lock()
            .unwrap()
            .insert(name.clone())
        {
            tokio::spawn(follow_need(daemon.clone(), name.clone()));
        }
    }
}

/// Follows a service while a run going on needs it, and says to each such run when it stops and
/// when it runs again. The end of a run of Flottille's is known at once; a service running
/// outside Flottille, or that does not run, is tried every 15 s at its address (a connection, 5 s
/// at most): one that answers again runs outside Flottille, as the user started it by hand. Never
/// by its `ready` command, which no gate judged for this. What the daemon's stop interrupts is said to
/// nobody: what needs it stops with it.
async fn follow_need(daemon: Arc<Daemon>, name: String) {
    loop {
        let needing = {
            let mut following = daemon.services.following.lock().unwrap();
            let needing = runs::needing(&daemon, &name);
            if needing.is_empty() {
                following.remove(&name);
                return;
            }
            needing
        };
        let known = daemon.services.known(&name);
        let how = match now_of(&daemon, &name) {
            state if state.runs() => None,
            _ => match known.run.as_deref().and_then(|id| runs::view(&daemon, id)) {
                Some(view) if view.run.state == RunState::Interrupted => {
                    daemon.services.following.lock().unwrap().remove(&name);
                    return;
                }
                Some(view) if view.run.state == RunState::Stopped => {
                    Some("was stopped by the user")
                }
                _ => Some("stopped"),
            },
        };
        for run in &needing {
            runs::need_changed(&daemon, &run.id, &name, how);
        }
        match known.run.filter(|id| runs::is_going(&daemon, id)) {
            Some(id) => {
                tokio::select! {
                    () = runs::wait_for_end(&daemon, &id) => {}
                    () = tokio::time::sleep(follow_every()) => {}
                }
            }
            None => {
                tokio::time::sleep(follow_every()).await;
                if let Ok(services) = load(&daemon)
                    && let Some(service) = services.get(&name)
                {
                    tried_again(&daemon, &name, service, true).await;
                }
            }
        }
    }
}

/// What runs now and needs the service, in words, with the agents of those runs: each run of a
/// task whose needs reach it (`palbank's dev-api`), and each other service that runs and needs
/// it, directly or through another (`the service file`).
pub fn needed_now(daemon: &Daemon, name: &str) -> Vec<(String, Option<String>)> {
    let mut found: Vec<(String, Option<String>)> = Vec::new();
    for run in runs::needing(daemon, name) {
        let said = format!("{}'s {}", run.project, run.name);
        if !found.iter().any(|(each, _)| *each == said) {
            found.push((said, run.agent));
        }
    }
    if let Ok(services) = load(daemon) {
        for (other, service) in &services {
            if other != name
                && service::in_order(&services, &service.needs).contains(&name.to_owned())
                && now_of(daemon, other).runs()
            {
                found.push((format!("the service {other}"), None));
            }
        }
    }
    found
}

/// [`needed_now`] in one sentence: `palbank's dev-api needs it and is running: it goes on without
/// it.`; `None` when nothing running needs it.
pub fn needed_now_said(daemon: &Daemon, name: &str) -> Option<String> {
    let names: Vec<String> = needed_now(daemon, name)
        .into_iter()
        .map(|(said, _)| said)
        .collect();
    match names.as_slice() {
        [] => None,
        [one] => Some(format!(
            "{one} needs it and is running: it goes on without it."
        )),
        [first @ .., last] => Some(format!(
            "{} and {last} need it and are running: they go on without it.",
            first.join(", ")
        )),
    }
}

// Starting and stopping.

/// Starts each service `needs` names that does not run, those it needs first, and waits for
/// each that says when it is ready: the names of those it started. `Err` names the service that
/// failed and why. For an agent's call, `judged` holds what the gate judged it to start
/// (`started_first`): any other service it would start stopped since, and is refused.
pub async fn start_needed(
    daemon: &Arc<Daemon>,
    needs: &[String],
    judged: Option<&[String]>,
) -> Result<Vec<String>, String> {
    if needs.is_empty() {
        return Ok(Vec::new());
    }
    let services = load(daemon).map_err(|failure| failure.message)?;
    start_among(daemon, &services, needs, judged).await
}

/// [`start_needed`] with nobody asked now (a setup step, a run started again): the services as they
/// are are compared with what was `held`, and one that would start and is not of it starts nothing;
/// `again` says what starts it as it is now.
pub async fn start_held(
    daemon: &Arc<Daemon>,
    needs: &[String],
    held: &[String],
    again: &str,
) -> Result<Vec<String>, String> {
    if needs.is_empty() {
        return Ok(Vec::new());
    }
    let services = load(daemon).map_err(|failure| failure.message)?;
    let now = pin(daemon, &services, &Value::Null, needs);
    let why: Vec<String> = unread(held, &now)
        .map(|each| {
            let name = named_by(each);
            match held.iter().find(|held| named_by(held) == name) {
                Some(held) if held.strip_suffix(UP) == Some(each.as_str()) => {
                    format!("the service {name} ran when this was allowed, and stopped since")
                }
                Some(_) => format!("the service {name} changed since this was allowed"),
                None => format!("the service {name} was not read when this was allowed"),
            }
        })
        .collect();
    if !why.is_empty() {
        return Err(format!("{}: nothing was started; {again}", why.join(", ")));
    }
    let judged: Vec<String> = now
        .iter()
        .map(|each| each.strip_suffix(UP).unwrap_or(each))
        .filter(|each| held.iter().any(|held| held == each))
        .map(|each| named_by(each).to_owned())
        .collect();
    start_among(daemon, &services, needs, Some(&judged)).await
}

async fn start_among(
    daemon: &Arc<Daemon>,
    services: &BTreeMap<String, Service>,
    needs: &[String],
    judged: Option<&[String]>,
) -> Result<Vec<String>, String> {
    if let Some(unknown) = needs.iter().find(|need| !services.contains_key(*need)) {
        return Err(format!(
            "it needs the service {unknown}, which {} does not hold",
            service::FILE
        ));
    }
    let mut started = Vec::new();
    for name in service::in_order(services, needs) {
        if start_one(daemon, services, &name, true, judged).await? {
            started.push(name);
        }
    }
    Ok(started)
}

/// Starts the service, what it needs first and waited for: the names of those it started.
/// `judged`, for an agent's call, as `start_needed`'s; the service itself is always judged.
pub async fn start(
    daemon: &Arc<Daemon>,
    name: &str,
    judged: Option<&[String]>,
) -> Result<Vec<String>, Failure> {
    let services = load(daemon)?;
    find(&services, name)?;
    let mut started = Vec::new();
    for each in service::in_order(&services, &[name.to_owned()]) {
        let own = each == name;
        let judged = judged.filter(|_| !own);
        if start_one(daemon, &services, &each, !own, judged)
            .await
            .map_err(Failure::refused)?
        {
            started.push(each);
        }
    }
    Ok(started)
}

/// Starts one service unless it runs, or answers already (outside Flottille), then waits for it
/// to be ready when `wait`: whether it was started. One start at a time for each service, so that
/// two that need it at once share one instance.
async fn start_one(
    daemon: &Arc<Daemon>,
    services: &BTreeMap<String, Service>,
    name: &str,
    wait: bool,
    judged: Option<&[String]>,
) -> Result<bool, String> {
    let failed = |why: String| format!("the service {name} failed: {why}");
    let lock = daemon.services.lock_of(name);
    let starting = lock.lock().await;
    let known = daemon.services.known(name);
    let going = known.run.as_ref().filter(|id| runs::is_going(daemon, id));
    let (started, run) = match going {
        Some(id) => (false, Some(id.clone())),
        // Its lines, its probe's included, were not judged for this call: it ran then.
        None if judged.is_some_and(|judged| !judged.iter().any(|each| each == name)) => {
            return Err(format!(
                "the service {name} stopped since the call was judged: call again"
            ));
        }
        None => {
            let service = &services[name];
            let home = flottille_core::place::home();
            let prepared = match service.folder_in(home.as_deref()) {
                Ok(folder) => runs::service_start(daemon, service, folder).await,
                Err(why) => Err(why),
            };
            let prepared = match prepared {
                Ok(prepared) => prepared,
                Err(why) => {
                    daemon.services.set(
                        name,
                        Known {
                            failed: Some(why.clone()),
                            ..known
                        },
                    );
                    return Err(failed(why));
                }
            };
            if prepared.has_ready() && prepared.answers(daemon, name).await {
                daemon.services.set(
                    name,
                    Known {
                        outside: true,
                        failed: None,
                        ..known
                    },
                );
                let _ = daemon.emit(
                    "service.changed",
                    json!({"service": name, "change": "outside"}),
                );
                return Ok(false);
            }
            let (line, folder) = (prepared.line.clone(), prepared.folder.clone());
            let has_ready = prepared.has_ready();
            match runs::start_service(daemon, name, prepared).await {
                Ok(id) => {
                    daemon.services.set(
                        name,
                        Known {
                            run: Some(id.clone()),
                            outside: false,
                            failed: None,
                            started: Some(digest_of(service)),
                        },
                    );
                    let _ = daemon.emit(
                        "service.started",
                        json!({"service": name, "run": id, "line": line, "folder": folder,
                            "ready": has_ready.then_some("starting")}),
                    );
                    tokio::spawn(follow(daemon.clone(), name.to_owned(), id.clone()));
                    (true, Some(id))
                }
                Err(why) => {
                    daemon.services.set(
                        name,
                        Known {
                            failed: Some(why.clone()),
                            ..known
                        },
                    );
                    return Err(failed(why));
                }
            }
        }
    };
    drop(starting);
    let (Some(id), true) = (run, wait) else {
        return Ok(started);
    };
    match tokio::time::timeout(READY_LIMIT, runs::wait_ready(daemon, &id)).await {
        Ok(true) => Ok(started),
        Ok(false) => Err(failed(
            now(daemon, name)
                .why
                .unwrap_or_else(|| "it ended before it was ready".into()),
        )),
        Err(_) => Err(format!(
            "the service {name} was not ready within {} s",
            READY_LIMIT.as_secs()
        )),
    }
}

/// Follows a service's run to its end, which it says (its ready is said by the run itself).
async fn follow(daemon: Arc<Daemon>, name: String, id: String) {
    runs::wait_for_end(&daemon, &id).await;
    let now = now(&daemon, &name);
    let _ = daemon.emit(
        "service.ended",
        json!({"service": name, "run": id, "state": now.state.as_str(), "why": now.why}),
    );
}

/// Stops the service: its run's whole process group, as a run is stopped. What it needs and
/// what needs it go on.
pub async fn stop(daemon: &Daemon, name: &str) -> Result<(), Failure> {
    let services = load(daemon)?;
    find(&services, name)?;
    let known = daemon.services.known(name);
    match known.run.as_ref().filter(|id| runs::is_going(daemon, id)) {
        Some(id) => {
            runs::stop_by_user(daemon, id).await;
            Ok(())
        }
        None if known.outside => {
            // What ran outside may have stopped since: its next start probes it again.
            daemon.services.set(
                name,
                Known {
                    outside: false,
                    ..known
                },
            );
            Err(Failure::refused(format!(
                "the service {name} runs outside Flottille, which did not start it and does not \
                 stop it"
            )))
        }
        None => Err(Failure::refused(format!(
            "the service {name} is not running"
        ))),
    }
}

// The protocol (`docs/protocol.md`, "The service methods").

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    name: String,
}

/// The name (and the action, for the tool) of a call, and the keys it gives.
fn split(
    args: Value,
    names: &[&str],
) -> Result<(BTreeMap<String, Value>, Keys), serde_json::Error> {
    let mut args = match args {
        Value::Object(args) => args,
        other => {
            return Err(serde::de::Error::custom(format!(
                "expected an object, not {other}"
            )));
        }
    };
    let taken = names
        .iter()
        .filter_map(|name| args.remove(*name).map(|value| ((*name).to_owned(), value)))
        .collect();
    Ok((taken, serde_json::from_value(Value::Object(args))?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StopAsked {
    name: String,
    /// Stops it even when something running needs it.
    #[serde(default)]
    force: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OutputAsked {
    name: String,
    tail: Option<usize>,
}

pub async fn call(daemon: Arc<Daemon>, method: &str, params: Value) -> Answer {
    let params = if params.is_null() { json!({}) } else { params };
    match method {
        "service.list" => {
            let services = load(&daemon)?;
            probed(&daemon, &services).await;
            let needed = needed(&daemon, &services);
            let listed: Vec<Value> = services
                .keys()
                .map(|name| to_json(&daemon, &services, &needed, name))
                .collect();
            Ok(json!({"services": listed}))
        }
        "service.show" => {
            let Named { name } = serde_json::from_value(params)?;
            let services = load(&daemon)?;
            find(&services, &name)?;
            probed(&daemon, &services).await;
            Ok(to_json(
                &daemon,
                &services,
                &needed(&daemon, &services),
                &name,
            ))
        }
        "service.add" | "service.edit" => {
            let (taken, keys) = split(params, &["name"])?;
            let Some(name) = taken.get("name").and_then(Value::as_str) else {
                return Err(Failure::new("invalid-params", "missing field `name`"));
            };
            put(&daemon, name, &keys, method == "service.edit", None)?;
            let services = load(&daemon)?;
            Ok(to_json(
                &daemon,
                &services,
                &needed(&daemon, &services),
                name,
            ))
        }
        "service.remove" => {
            let Named { name } = serde_json::from_value(params)?;
            remove(&daemon, &name)?;
            Ok(json!({"removed": name}))
        }
        "service.start" => {
            let Named { name } = serde_json::from_value(params)?;
            let started = start(&daemon, &name, None).await?;
            let services = load(&daemon)?;
            let shown = to_json(&daemon, &services, &needed(&daemon, &services), &name);
            Ok(json!({"service": shown, "started": started}))
        }
        "service.stop" => {
            let StopAsked { name, force } = serde_json::from_value(params)?;
            // What runs and needs it is said first: the user stops it knowing.
            if !force
                && flottille_runs(&daemon, &name)
                && let Some(said) = needed_now_said(&daemon, &name)
            {
                let needed_by: Vec<String> = needed_now(&daemon, &name)
                    .into_iter()
                    .map(|(said, _)| said)
                    .collect();
                return Err(Failure::new("needed", format!("Stop {name}? {said}"))
                    .with_data(json!({ "needed_by": needed_by })));
            }
            stop(&daemon, &name).await?;
            let services = load(&daemon)?;
            let shown = to_json(&daemon, &services, &needed(&daemon, &services), &name);
            Ok(json!({"service": shown}))
        }
        "service.output" => {
            let asked: OutputAsked = serde_json::from_value(params)?;
            let tail = asked.tail.unwrap_or(TAIL_LINES);
            if !(1..=TAIL_LINES_MAX).contains(&tail) {
                return Err(Failure::refused(format!(
                    "tail must be 1 to {TAIL_LINES_MAX} lines"
                )));
            }
            let services = load(&daemon)?;
            find(&services, &asked.name)?;
            let run = daemon.services.known(&asked.name).run;
            let view = run.as_deref().and_then(|id| runs::view(&daemon, id));
            let output = view.as_ref().map_or("", |view| view.output.as_str());
            let lines: Vec<&str> = output.lines().collect();
            let from = lines.len().saturating_sub(tail);
            Ok(json!({"service": asked.name, "run": run,
                "output": lines[from..].join("\n"),
                "earlier": from > 0 || view.is_some_and(|view| view.cut)}))
        }
        method => Err(Failure::new(
            "unknown-method",
            format!("unknown method `{method}`"),
        )),
    }
}

// The agents' tool (`docs/tools.md`, "Services").

struct ToolCall {
    action: String,
    name: Option<String>,
    keys: Keys,
}

fn tool_call(args: &Value) -> Result<ToolCall, Outcome> {
    let refused = |error: serde_json::Error| {
        Outcome::Refused(format!(
            "refused: the arguments of services do not fit: {error}"
        ))
    };
    let (taken, keys) = split(args.clone(), &["action", "name"]).map_err(refused)?;
    let text = |key: &str| taken.get(key).and_then(Value::as_str).map(str::to_owned);
    Ok(ToolCall {
        action: text("action").ok_or_else(|| {
            Outcome::Refused(format!(
                "refused: services needs action: one of {}",
                actions()
            ))
        })?,
        name: text("name"),
        keys,
    })
}

const ACTIONS: [&str; 7] = ["list", "show", "start", "stop", "add", "edit", "remove"];

/// The actions, in words.
fn actions() -> String {
    format!("{} and {}", ACTIONS[..6].join(", "), ACTIONS[6])
}

/// Whether a call stops a service: held for the user every time, in every mode.
pub fn stops(tool: &str, args: &Value) -> bool {
    tool == "services" && args["action"] == "stop"
}

/// Whether a call writes the file: judged as a task's write is.
pub fn writes(tool: &str, args: &Value) -> bool {
    tool == "services" && matches!(args["action"].as_str(), Some("add" | "edit" | "remove"))
}

/// The service a call starts or leaves written, resolved in the place: its folder, the words of
/// its line and the service as a task, for the gate, which judges it as a run of its line in its
/// folder. `None` for any other call, and one that does not fit (the tool refuses it).
pub fn reaches(
    daemon: &Daemon,
    place: &Place,
    args: &Value,
) -> Option<(Resolved, Vec<String>, String, flottille_core::project::Task)> {
    let call = tool_call(args).ok()?;
    let name = call.name?;
    let services = load(daemon).ok()?;
    let service = match call.action.as_str() {
        "start" => services.get(&name)?.clone(),
        "add" => call.keys.applied(None).ok()?,
        "edit" => call.keys.applied(Some(services.get(&name)?)).ok()?,
        _ => return None,
    };
    let folder = service.folder_in(place.home.as_deref()).ok()?;
    let words = flottille_core::command::split_line(&service.line).ok()?;
    Some((place.resolve(&folder, "."), words, name, service.as_task()))
}

/// A call checked before the gate is asked: what it changes, in words (nothing for a read or a
/// start), or the tool's refusal. A child writes nothing of the machine's.
pub fn says(
    daemon: &Daemon,
    place: &Place,
    root: bool,
    args: &Value,
) -> Result<Vec<String>, Outcome> {
    let call = tool_call(args)?;
    let action = call.action.as_str();
    if !ACTIONS.contains(&action) {
        return Err(Outcome::Refused(format!(
            "refused: services has no action {action:?}: its actions are {}",
            actions()
        )));
    }
    if writes("services", args) && !root {
        return Err(Outcome::Refused(
            "refused: a helper reads the services of the machine and starts them; the agent the \
             user talks to changes them: ask your parent (ask)"
                .into(),
        ));
    }
    if action == "list" {
        return Ok(Vec::new());
    }
    let Some(name) = call.name.as_deref() else {
        return Err(Outcome::Refused(format!(
            "refused: {action} needs name: {{\"action\": \"{action}\", \"name\": \"mongo\"}}"
        )));
    };
    let services = load(daemon)
        .map_err(|failure| Outcome::Refused(format!("refused: {}", failure.message)))?;
    let unknown = || {
        Outcome::Refused(format!(
            "refused: there is no service {name}: the services are {}",
            listed(services.keys())
        ))
    };
    let check = |service: &Service| {
        let mut all = services.clone();
        all.insert(name.to_owned(), service.clone());
        service::check(&all).map_err(|why| Outcome::Refused(format!("refused: {why}")))?;
        for line in std::iter::once(service.line.as_str()).chain(service.other_lines()) {
            flottille_core::command::split_line(line).map_err(Outcome::Refused)?;
        }
        Ok::<(), Outcome>(())
    };
    match action {
        "add" => {
            if services.contains_key(name) {
                return Err(Outcome::Refused(format!(
                    "refused: there is already a service {name}: edit it"
                )));
            }
            let service = call
                .keys
                .applied(None)
                .map_err(|why| Outcome::Refused(format!("refused: {why}")))?;
            check(&service)?;
            Ok(vec![format!(
                "Add the service {name}, shared by every project: {}",
                said(&service)
            )])
        }
        "edit" => {
            let was = services.get(name).ok_or_else(unknown)?;
            let service = call
                .keys
                .applied(Some(was))
                .map_err(|why| Outcome::Refused(format!("refused: {why}")))?;
            check(&service)?;
            if service == *was {
                return Err(Outcome::Refused(format!(
                    "refused: this edit changes nothing of the service {name}"
                )));
            }
            Ok(vec![
                format!("Change the service {name} to: {}", said(&service)),
                format!("It was: {}", said(was)),
            ])
        }
        "remove" => {
            let was = services.get(name).ok_or_else(unknown)?;
            Ok(vec![format!("Remove the service {name}: {}", said(was))])
        }
        "stop" => {
            services.get(name).ok_or_else(unknown)?;
            // Only what Flottille runs can be stopped: the user is not asked to approve a refusal.
            match now_of(daemon, name) {
                State::Outside => {
                    return Err(Outcome::Refused(format!(
                        "refused: the service {name} runs outside Flottille, which did not start \
                         it and does not stop it"
                    )));
                }
                state if !state.runs() => {
                    return Err(Outcome::Refused(format!(
                        "refused: the service {name} is not running"
                    )));
                }
                _ => {}
            }
            let needed = needed_by_said(daemon, name);
            let by = match needed.is_empty() {
                true => "no project's task needs it".to_owned(),
                false => format!("the tasks that need it: {}", needed.join("; ")),
            };
            let mut says = vec![format!(
                "Stop the service {name}, shared by every project ({by})"
            )];
            says.extend(needed_now_said(daemon, name));
            Ok(says)
        }
        _ => {
            services.get(name).ok_or_else(unknown)?;
            Ok(said_first(
                daemon,
                &services,
                started_first(daemon, place, "services", args),
            ))
        }
    }
}

/// What a call starts before what it names, in words for the user who approves it.
pub fn starts_said(daemon: &Daemon, place: &Place, tool: &str, args: &Value) -> Vec<String> {
    let first = started_first(daemon, place, tool, args);
    match load(daemon) {
        Ok(services) => said_first(daemon, &services, first),
        Err(_) => Vec::new(),
    }
}

/// What a task that `needs` these services starts first, in words, as [`starts_said`].
pub fn needs_said(daemon: &Daemon, needs: &[String]) -> Vec<String> {
    match load(daemon) {
        Ok(services) => said_first(daemon, &services, first_of(daemon, &services, needs)),
        Err(_) => Vec::new(),
    }
}

/// What a call of `run` or `services start` runs that it names rather than writes, as it is now: its
/// line, where it runs and what it needs, in words, and their `pin`. `None` for a call that writes
/// its line, or that does not fit (the tool refuses it); an error when its folder does not answer.
///
/// Its folder is resolved off the runtime's thread, then all of it is read again and decided with
/// no wait left: one that names another folder by then is resolved in its turn.
pub async fn named(
    daemon: &Daemon,
    place: &Place,
    tool: &str,
    args: &Value,
) -> Result<Option<(String, Vec<String>)>, String> {
    let mut seen: Option<(std::path::PathBuf, crate::place::Resolved)> = None;
    loop {
        let known = |base: &std::path::Path| {
            let (at, folder) = seen.as_ref()?;
            (at == base).then(|| folder.clone())
        };
        let base = match named_in(daemon, place, tool, args, known) {
            Ok(named) => return Ok(named),
            Err(base) => base,
        };
        let (of, at) = (place.clone(), base.clone());
        let resolved = move || of.resolve(&at, ".");
        let resolved = crate::git::held::read_in(&base, crate::git::Class::Read, resolved).await?;
        seen = Some((base, resolved));
    }
}

/// [`named`], its folder as `resolved` knows it: the folder to resolve when it does not.
fn named_in(
    daemon: &Daemon,
    place: &Place,
    tool: &str,
    args: &Value,
    resolved: impl FnOnce(&std::path::Path) -> Option<crate::place::Resolved>,
) -> Result<Option<(String, Vec<String>)>, std::path::PathBuf> {
    match tool {
        "run" => {
            let task = runs::named(daemon, place, args, resolved)?;
            Ok(task.map(|task| task_said(daemon, place, &task)))
        }
        "services" if args["action"] == "start" => {
            let services = load(daemon).unwrap_or_default();
            let fits = || {
                let name = args["name"].as_str()?;
                let service = services.get(name)?.clone();
                let folder = service.folder_in(place.home.as_deref()).ok()?;
                let words = flottille_core::command::split_line(&service.line).ok()?;
                Some((name, service, folder, words))
            };
            let Some((name, service, folder, words)) = fits() else {
                return Ok(None);
            };
            let folder = resolved(&folder).ok_or(folder)?;
            let what = format!("It starts the service {name}");
            let beside = Value::Null;
            Ok(Some(held_to(
                daemon, place, &services, &what, &words, &folder, service, &beside,
            )))
        }
        _ => Ok(None),
    }
}

/// What the task `task` runs as it was taken, in words, and its `pin` with the services as they are
/// now.
pub fn task_said(daemon: &Daemon, place: &Place, task: &runs::NamedTask) -> (String, Vec<String>) {
    let services = load(daemon).unwrap_or_default();
    // Another `PATH` is another program: its variables are those of its place.
    let beside = json!([place.variables, task.restarts]);
    let what = format!("It runs the task {}", task.name);
    let service = task.service.clone();
    held_to(
        daemon,
        place,
        &services,
        &what,
        &task.words,
        &task.folder,
        service,
        &beside,
    )
}

#[allow(clippy::too_many_arguments)]
fn held_to(
    daemon: &Daemon,
    place: &Place,
    services: &BTreeMap<String, Service>,
    what: &str,
    words: &[String],
    folder: &crate::place::Resolved,
    mut service: Service,
    beside: &Value,
) -> (String, Vec<String>) {
    let held = json!([
        words,
        folder.path.to_string_lossy(),
        service.ready,
        service.url,
        beside
    ]);
    let pin = pin(daemon, services, &held, &service.needs);
    service.folder = Some(match (folder.shown.as_str(), &place.workspace) {
        (".", Some(workspace)) => format!("the workspace {workspace}"),
        (".", None) => "the project folder".to_owned(),
        (shown, _) => shown.to_owned(),
    });
    let mut said = format!("{what}: {}", said(&service));
    if let Some(restarts) = beside[1].as_array().filter(|names| !names.is_empty()) {
        let names: Vec<&str> = restarts.iter().filter_map(Value::as_str).collect();
        said.push_str(&format!(
            "; once it exits with 0, it restarts {} where it ran",
            names.join(", ")
        ));
    }
    (said, pin)
}

/// What a call runs and what it would start for it, as digests, never the words, which may hold a
/// secret the card masks: that of `what`, then `<name> <digest>` for each service it `needs`, those
/// they need included, with ` up` after one Flottille runs now.
pub fn pin(
    daemon: &Daemon,
    services: &BTreeMap<String, Service>,
    what: &Value,
    needs: &[String],
) -> Vec<String> {
    let needed = service::in_order(services, needs).into_iter().map(|name| {
        let now = digest_of(&services[&name]);
        match flottille_runs(daemon, &name) {
            // What runs is what it was started with, whatever its file says since.
            true => {
                let started = daemon.services.known(&name).started.unwrap_or(now);
                format!("{name} {started}{UP}")
            }
            false => format!("{name} {now}"),
        }
    });
    std::iter::once(digest(&json!([what, needs])))
        .chain(needed)
        .collect()
}

const UP: &str = " up";

/// A digest is kept by the store from one version to the next: what it is made of never changes.
fn digest(value: &Value) -> String {
    crate::files::sha256(value.to_string().as_bytes())
}

/// The digest of what a start of the service runs.
fn digest_of(service: &Service) -> String {
    digest(&json!([
        service.line,
        service.folder,
        service.ready,
        service.url
    ]))
}

/// Whether what was `read` (a `pin`) is what the call would run `now`: the same lines, and those of
/// the services it would start. One that is up is not started, and compares nothing; one that was up
/// then and is not now would start on a line nobody read, and is not the same.
pub fn same(read: &[String], now: &[String]) -> bool {
    let own = |pin: &[String]| -> Vec<String> {
        let own = pin.iter().filter(|each| !each.contains(' '));
        own.cloned().collect()
    };
    own(read) == own(now) && unread(read, now).next().is_none()
}

/// The services of `now` that would start and are not as they were `read`.
fn unread<'a>(read: &'a [String], now: &'a [String]) -> impl Iterator<Item = &'a String> {
    now.iter()
        .filter(move |each| each.contains(' ') && !each.ends_with(UP) && !read.contains(each))
}

fn named_by(entry: &str) -> &str {
    entry.split(' ').next().unwrap_or_default()
}

/// The services of the pin `now`, for what starts them later with nobody asked again: each by its
/// line, up or not. With a `read`, each as it was read: one that was up then keeps its mark, since
/// its line was not said, and starts nothing.
pub fn held(now: &[String], read: Option<&[String]>) -> Vec<String> {
    now.iter()
        .filter(|each| each.contains(' '))
        .filter_map(|each| {
            let line = each.strip_suffix(UP).unwrap_or(each);
            match read {
                None => Some(line.to_owned()),
                Some(read) => as_read(read, line),
            }
        })
        .collect()
}

/// The entry of what was `read` for the service of the entry `line`: that very line when it is
/// there, else what was read of it.
fn as_read(read: &[String], line: &str) -> Option<String> {
    let of = |each: &&String| named_by(each) == named_by(line);
    let same = read.iter().find(|each| *each == line);
    same.or_else(|| read.iter().find(of)).cloned()
}

/// What a run of a task was allowed to run, kept with it, from its pin `now`: a service that is up
/// stays on the line allowed `before`, since nobody read another.
pub fn allowed(now: &[String], before: &[String]) -> Vec<String> {
    now.iter()
        .map(|each| match each.strip_suffix(UP) {
            Some(line) => as_read(before, line).unwrap_or_else(|| line.to_owned()),
            None => each.clone(),
        })
        .collect()
}

/// The variables of a place, as `$<name> <digest>`: kept beside what a run was allowed, to say
/// which changed. No service has such a name.
pub fn variables(place: &Place) -> Vec<String> {
    let each = |(name, value): (&String, &String)| format!("${name} {}", digest(&json!(value)));
    place.variables.iter().map(each).collect()
}

/// The names of the variables of a place that are not as they were `before`, never their values.
pub fn variables_changed(before: &[String], now: &[String]) -> Vec<String> {
    let of = |all: &[String], other: &[String]| -> Vec<String> {
        let gone = all
            .iter()
            .filter(|each| each.starts_with('$') && !other.contains(each));
        gone.map(|each| named_by(each)[1..].to_owned()).collect()
    };
    let names: std::collections::BTreeSet<String> =
        of(before, now).into_iter().chain(of(now, before)).collect();
    names.into_iter().collect()
}

/// The pin of the services `needs` names, as they are now.
pub fn needs_pin(daemon: &Daemon, needs: &[String]) -> Vec<String> {
    let services = load(daemon).unwrap_or_default();
    pin(daemon, &services, &Value::Null, needs)
}

/// How the line begins that says the services a call starts before what it names.
pub const STARTS_FIRST: &str = "It starts first what it needs, shared by every project: ";

fn said_first(
    daemon: &Daemon,
    services: &BTreeMap<String, Service>,
    first: Vec<String>,
) -> Vec<String> {
    let said: Vec<String> = first
        .iter()
        .filter_map(|name| {
            let service = services.get(name)?;
            let by = match by_an_agent(daemon, name) {
                true => ", written by an agent",
                false => "",
            };
            let outside = match now_of(daemon, name) {
                State::Outside => {
                    " (it runs outside Flottille now: started if it no longer answers)"
                }
                _ => "",
            };
            Some(format!(
                "the service {name}{by}{outside}: {}",
                said(service)
            ))
        })
        .collect();
    match said.is_empty() {
        true => Vec::new(),
        false => vec![format!("{STARTS_FIRST}{}", said.join("; "))],
    }
}

/// Why the gate holds a stop: whatever the mode, only the user stops what every project shares.
pub fn stop_reason(args: &Value) -> String {
    let name = args["name"].as_str().unwrap_or("a service");
    format!(
        "it stops the service {name}, which every project shares: only the user stops a service"
    )
}

/// A service in words: its line, where it runs and what it needs.
fn said(service: &Service) -> String {
    let mut notes = vec![format!(
        "in {}",
        service.folder.as_deref().unwrap_or("the home")
    )];
    if !service.needs.is_empty() {
        notes.push(format!("needs {}", service.needs.join(", ")));
    }
    if let Some(ready) = &service.ready {
        notes.push(ready.said());
    }
    if let Some(url) = &service.url {
        notes.push(url.said());
    }
    if service.ask_before_running {
        notes.push("judged each time it starts".into());
    }
    runs::visible(&format!("`{}` ({})", service.line, notes.join(", ")))
}

/// The `services` tool, once the gate let it through.
/// `judged`, what the gate judged a start to start first.
pub async fn tool(daemon: &Arc<Daemon>, grant: &Grant, args: Value, judged: &[String]) -> Outcome {
    let call = match tool_call(&args) {
        Ok(call) => call,
        Err(refusal) => return refusal,
    };
    let services = match load(daemon) {
        Ok(services) => services,
        Err(failure) => return Outcome::Refused(format!("refused: {}", failure.message)),
    };
    let name = call.name.clone().unwrap_or_default();
    if matches!(call.action.as_str(), "list" | "show") {
        probed(daemon, &services).await;
    }
    match call.action.as_str() {
        "list" => Outcome::Done(list_text(daemon, &services)),
        "show" => match services.get(&name) {
            Some(_) => Outcome::Done(show_text(daemon, &services, &name)),
            None => Outcome::Refused(format!("refused: there is no service {name}")),
        },
        "start" => match start(daemon, &name, Some(judged)).await {
            Ok(started) => {
                let services = load(daemon).unwrap_or(services);
                let mut text = match started.is_empty() {
                    true => format!("Nothing started: the service {name} runs.\n"),
                    false => format!("Started: {}.\n", started.join(", ")),
                };
                text.push_str(&line_text(daemon, &services, &name));
                Outcome::Done(text)
            }
            Err(failure) => Outcome::Refused(format!("refused: {}", failure.message)),
        },
        "stop" => match stop(daemon, &name).await {
            Ok(()) => Outcome::Done(format!(
                "The service {name} is stopped; what it needs and what needs it go on."
            )),
            Err(failure) => Outcome::Refused(format!("refused: {}", failure.message)),
        },
        action @ ("add" | "edit") => match put(
            daemon,
            &name,
            &call.keys,
            action == "edit",
            Some(&grant.agent),
        ) {
            Ok(_) => Outcome::Done(format!(
                "The service {name} is {}: services {{\"action\": \"start\", \"name\": \
                 \"{name}\"}} starts it.",
                if action == "add" { "added" } else { "changed" }
            )),
            Err(failure) => Outcome::Refused(format!("refused: {}", failure.message)),
        },
        "remove" => match remove(daemon, &name) {
            Ok(()) => Outcome::Done(format!("The service {name} is removed.")),
            Err(failure) => Outcome::Refused(format!("refused: {}", failure.message)),
        },
        other => Outcome::Refused(format!(
            "refused: services has no action {other:?}: its actions are {}",
            actions()
        )),
    }
}

/// One line of a service: its name, its state, its folder and its address.
fn line_text(daemon: &Daemon, services: &BTreeMap<String, Service>, name: &str) -> String {
    // A line of text says nothing of what needs it.
    let shown = to_json(daemon, services, &Needed::new(), name);
    let mut text = format!(
        "- {name}: {} in {}",
        shown["state"].as_str().unwrap_or_default(),
        shown["folder"].as_str().unwrap_or("the home")
    );
    if let Some(why) = shown["why"].as_str() {
        text.push_str(&format!(" ({why})"));
    }
    if let Some(address) = shown["address"].as_str() {
        text.push_str(&format!(", at {address}"));
    }
    if let Some(stopped) = shown["needs_stopped"].as_array()
        && !stopped.is_empty()
    {
        let names: Vec<&str> = stopped.iter().filter_map(Value::as_str).collect();
        text.push_str(&format!(
            ", but what it needs is not running: {}",
            names.join(", ")
        ));
    }
    text
}

fn list_text(daemon: &Daemon, services: &BTreeMap<String, Service>) -> String {
    if services.is_empty() {
        return format!(
            "The machine has no service: the user defines them in {}.",
            service::FILE
        );
    }
    let mut text = "The services of the machine, shared by every project (a task's needs starts \
                    them):\n"
        .to_owned();
    for name in services.keys() {
        text.push_str(&line_text(daemon, services, name));
        text.push('\n');
    }
    text
}

fn show_text(daemon: &Daemon, services: &BTreeMap<String, Service>, name: &str) -> String {
    let mut text = line_text(daemon, services, name);
    text.push_str(&format!("\nline: {}", said(&services[name])));
    let run = daemon.services.known(name).run;
    let output = run
        .as_deref()
        .and_then(|id| runs::view(daemon, id))
        .map(|view| view.output)
        .unwrap_or_default();
    let lines: Vec<&str> = output.lines().collect();
    match lines.is_empty() {
        true => text.push_str("\n(no output)"),
        false => {
            let from = lines.len().saturating_sub(SHOWN_LINES);
            text.push_str(&format!(
                "\nthe end of its output (lines {}-{} of {}):\n{}",
                from + 1,
                lines.len(),
                lines.len(),
                lines[from..].join("\n")
            ));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use flottille_core::project::{Ready, TaskUrl};

    use super::*;

    /// The store keeps these digests from one version to the next (`runs.allowed`, a setup step's
    /// `services`, a request's `digest`): one that changes makes every run, step and request of the
    /// version before read as edited.
    #[tokio::test]
    async fn what_was_allowed_keeps_its_digest_from_one_version_to_the_next() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = crate::daemon::tests::a_daemon(dir.path(), false);
        std::fs::create_dir_all(daemon.paths.config.clone()).unwrap();
        std::fs::write(
            daemon.paths.config.join(service::FILE),
            "[services.db]\nline = \"mongod --port 1\"\nfolder = \"~/db\"\n\
             ready = { command = \"true\" }\nurl = { command = \"port\" }\n",
        )
        .unwrap();
        let place = Place {
            project: "app".into(),
            workspace: None,
            root: "/work/app".into(),
            repositories: Vec::new(),
            branch: String::new(),
            variables: BTreeMap::from([("TARGET".to_owned(), "here".to_owned())]),
            home: None,
        };
        let task = runs::NamedTask {
            name: "api".into(),
            words: vec!["sleep".into(), "300".into()],
            folder: crate::place::Resolved {
                shown: ".".into(),
                path: "/work/app".into(),
                inside: true,
                written: "/work/app".into(),
                unfollowed: None,
                up_from_missing: false,
            },
            service: Service {
                folder: None,
                line: "sleep 300".into(),
                needs: vec!["db".into()],
                ready: Some(Box::new(Ready::Line("listening".into()))),
                url: Some(Box::new(TaskUrl::Address("http://127.0.0.1:1".into()))),
                ask_before_running: false,
            },
            restarts: vec!["web".into()],
        };

        let (_, pin) = task_said(&daemon, &place, &task);

        assert_eq!(
            pin,
            [
                "3acf3189f6ea983228b5c953044fa2629fc03c3af6b9049d4e1df17c8fd0b13b",
                "db 5a634f60664f641260a1a8930da0e059362e1dd3863dd20a3b2a673bc2556d4f"
            ]
        );
        assert_eq!(
            variables(&place),
            ["$TARGET 9509a71b99f0d0066ce21bd44e17bf6b00b91fe0fb8b1d5066fd1b12c9f7d141"]
        );
    }
}
