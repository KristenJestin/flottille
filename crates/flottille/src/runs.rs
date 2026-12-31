//! The command tools: `run` and `run_status` (`docs/tools.md`, "Running", and
//! `docs/reference/hemera.md` §3 "Commands"), and the tasks the user runs from the window.
//!
//! A run is a line split without a shell and spawned in a session of its own, with the
//! place's variables and, in Ask and Auto, an environment that keeps forges out of reach: no forge
//! token, the forge command lines' configuration in an empty folder, and no git hook (a run in
//! Full gets the daemon's environment as it is, `docs/tools.md`). The call waits
//! for its end a while, then answers that it keeps going; its output is kept (its end), masked
//! when shown or stored.

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use flottille_core::agent::{Agent, AgentState, GateMode, new_id};
use flottille_core::approval;
use flottille_core::command::split_line;
use flottille_core::project::{Down, Ready, TaskUrl};
use flottille_core::run::{Readiness, Run, RunState};
use flottille_core::secrets;
use flottille_core::service::Service;
use flottille_core::store::{Store, now_ms};
use flottille_core::user_line::{self, Block, Step};
use flottille_core::variables::{self, Names};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::sync::{Notify, watch};
use tokio_util::sync::CancellationToken;

use crate::agent_folders::Guard;
use crate::agents::{signal_group, start_time};
use crate::daemon::Daemon;
use crate::deliveries;
use crate::gate::{self, Verdict};
use crate::mcp::{Outcome, arguments};
use crate::place::{Folder, Place, Resolved};
use crate::projects;
use crate::ready::{self, Probe};

/// What the call waits for the end of a run, by default and at most, in seconds.
const WAIT_SECONDS: u64 = 30;
const WAIT_SECONDS_MAX: u64 = 600;
/// How long a task that does not say it keeps running counts as one that ends (`going_of`): one that
/// never does is not waited for for ever.
const TASK_ENDS_MS: u64 = 6 * 60 * 60 * 1000;
/// The lines of output an answer shows, by default and at most.
const TAIL_LINES: usize = 40;
const TAIL_LINES_MAX: usize = 1000;
/// A line longer than this is shown as several.
const LINE_CHARS: usize = 2000;
/// What the lines shown may hold, in bytes: the answer stays under 40,000 characters.
const SHOWN_BUDGET: usize = 30_000;
/// The end of the output kept, with a margin before it is cut back.
pub(crate) const OUTPUT_KEPT: usize = 64 * 1024;
const OUTPUT_MARGIN: usize = 16 * 1024;
/// What is read of the pipe once the run ended, at most: more than a pipe holds.
const DRAINED_MAX: usize = 256 * 1024;
/// A run asked to stop has this long before its group is killed.
fn stop_grace() -> Duration {
    crate::test_time::tuned("FLOTTILLE_TEST_RUN_GRACE_MS", Duration::from_secs(5))
}
/// The lines of output a `command-ended` delivery holds.
const ENDED_TAIL_LINES: usize = 20;

/// The forge tokens a run never gets: each is set empty.
pub(crate) const FORGE_TOKENS: [&str; 9] = [
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "GH_ENTERPRISE_TOKEN",
    "GITHUB_ENTERPRISE_TOKEN",
    "GITLAB_TOKEN",
    "GITLAB_ACCESS_TOKEN",
    "GL_TOKEN",
    "OAUTH_TOKEN",
    "BKT_TOKEN",
];
/// The forge command lines' configuration folders, pointed at an empty folder.
pub(crate) const FORGE_CONFIGS: [&str; 3] = ["GH_CONFIG_DIR", "GLAB_CONFIG_DIR", "BKT_CONFIG_DIR"];

/// The runs going on, by id.
#[derive(Default)]
pub struct Live {
    runs: crate::locks::Lock<HashMap<String, Arc<Going>>>,
    /// The runs a `run.restart` is working on, and whether each was asked to stop since.
    restarting: crate::locks::Lock<HashMap<String, bool>>,
    /// One start at a time of each task that keeps running, by its owner (an agent, or none for
    /// the user), its project and its name: a second waits while the services it needs start,
    /// then joins the first.
    serving: crate::locks::Lock<HashMap<Serving, Arc<tokio::sync::Mutex<()>>>>,
    /// The agent folders of each place an agent's run, or a workspace's setup line, goes on in
    /// (`agent_folders`).
    pub(crate) guards: crate::agent_folders::Guards,
}

/// A task that keeps running, by its owner, its project and its name.
type Serving = (Option<String>, String, String);

impl Live {
    fn serving(
        &self,
        agent: Option<&str>,
        project: &str,
        name: &str,
    ) -> Arc<tokio::sync::Mutex<()>> {
        let key = (
            agent.map(str::to_owned),
            project.to_owned(),
            name.to_owned(),
        );
        self.serving.lock().unwrap().entry(key).or_default().clone()
    }
}

/// A run going on.
struct Going {
    run: Run,
    output: Mutex<Output>,
    masked: Mutex<Masked>,
    end: watch::Sender<Option<End>>,
    stop: Notify,
    /// Who stopped it, when someone did.
    stopped_as: Mutex<Option<StoppedBy>>,
    /// What its output is masked with: its environment and the place's secret files.
    env: BTreeMap<OsString, OsString>,
    secrets: Vec<String>,
    /// Its process, which leads its process group: that of its command under way, when it has
    /// several.
    pid: AtomicU32,
    /// Its commands, written and masked, when the user ran several at once (`run.start`).
    commands: Vec<String>,
    /// How many of them were started.
    begun: AtomicUsize,
    /// Whether the call that started it still waits for its end, answered with it running, or
    /// is over: only a run that outlived its call wakes the agent when it ends.
    phase: Mutex<Phase>,
    /// The user stopped it to start it again (`run.restart`), which tells the agent once, with
    /// the new run's id, and not by its end.
    restarted: AtomicBool,
    /// Its process ended: it is ending, not running, and no restart waits on it (two tasks that
    /// restart each other, ending at once, would wait on each other's end).
    exited: AtomicBool,
    /// Its end is not delivered: its turn was stopped by the user with it, or the agent it would
    /// be told to is the one that stopped it (#1548).
    untold: AtomicBool,
    /// Whether it is ready, for a task that says when (`docs/projects.md`, "Tasks").
    readiness: Mutex<Option<Readiness>>,
    /// The text a line of its output holds once it is ready, when that is what its task says.
    ready_line: Option<String>,
    /// The text a line of its output holds once it is down, while it is ready, when its task
    /// says one (`down`).
    down_line: Option<String>,
    /// Since when it is down, and why, masked: while it is.
    down: Mutex<Option<(u64, String)>>,
    /// How many times it was ready or down: each delivery that says it again has an id of its
    /// own.
    turns: AtomicU32,
    /// The end of its output not yet looked at for that text, from a line's start.
    unseen: Mutex<Vec<u8>>,
    /// The line not ended yet at its start already made it ready or down: it is not looked at
    /// again as more of it comes, nor once it ends.
    tail_told: AtomicBool,
    /// The agent asked to be told when it is ready (`notify`).
    notify: AtomicBool,
    /// Told when it is ready, for what waits on it (a service a task needs).
    readied: Notify,
    /// The agent folders of an agent's place as they were before it, put back once it ends.
    guarded: Mutex<Option<Guard>>,
    /// The services its task needs, those they need included, followed while it runs
    /// (`services::follow_needs`).
    needs: Vec<String>,
    /// Those of them that stopped while it runs, in the order they stopped.
    needs_stopped: Mutex<Vec<String>>,
    /// Its runtime folder holding the session's Wayland socket alone, when its project lets its
    /// runs open windows: removed once it ends.
    display: Mutex<Option<crate::display::Folder>>,
    /// The folder a push the gate let through runs from: what the push set of the
    /// repository's settings is written back once it ends, and the folder removed.
    push_folder: Mutex<Option<crate::push_folder::PushFolder>>,
    /// It runs in the sandbox: not a run in Full, nor a push the gate let through.
    confined: bool,
    /// Its task keeps running until it is stopped.
    serve: bool,
}

/// How a run is told ready: its probe, the text of its task's `down` line, filled, and whether its
/// agent asked to be told.
struct Readying {
    probe: Option<Probe>,
    down: Option<String>,
    notify: bool,
    /// Its task keeps running until it is stopped.
    serve: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// The call that started it waits for it.
    Waited,
    /// The call answered while it ran: its end is delivered.
    Detached,
    /// It ended.
    Over,
}

/// What `agent` has running, in words (``its server `dev` ``, ``its command `make` ``), and until
/// when it counts as something that ends (`going_on`): `None` for a server and for a run that is
/// ready and stays, the longest a call may wait for a free line, whose end is not known, and six
/// hours for a task that does not say it keeps running.
pub fn going_of(daemon: &Daemon, agent: &str) -> Vec<(String, Option<u64>)> {
    let mut going: Vec<Arc<Going>> = daemon
        .mcp
        .runs
        .runs
        .lock()
        .unwrap()
        .values()
        .filter(|going| going.run.agent.as_deref() == Some(agent))
        .cloned()
        .collect();
    going.sort_by(|a, b| (a.run.started_at, &a.run.id).cmp(&(b.run.started_at, &b.run.id)));
    going
        .iter()
        .map(|going| {
            let stays = going.serve
                || matches!(
                    *going.readiness.lock().unwrap(),
                    Some(Readiness::Ready | Readiness::Down)
                );
            let line = secrets::mask_also(&going.run.line, &going.env, &going.secrets);
            let named = going.run.name.clone().unwrap_or(line);
            let named = crate::tree::cut(&named, 200);
            match (stays, going.run.name.is_some()) {
                (true, _) => (format!("its server `{named}`"), None),
                (false, true) => (
                    format!("its command `{named}`"),
                    Some(going.run.started_at + TASK_ENDS_MS),
                ),
                (false, false) => (
                    format!("its command `{named}`"),
                    Some(going.run.started_at + WAIT_SECONDS_MAX * 1000),
                ),
            }
        })
        .collect()
}

/// Whether a run is a line the agent's call waits for: the call's line in the developer log says
/// its start (`docs/developer.md`). A task, the user's run and a restart are not.
fn from_a_call(run: &Run, phase: Phase) -> bool {
    run.agent.is_some() && run.name.is_none() && phase == Phase::Waited
}

/// What a program wrote, bounded to its end from a line's start: a run's, and a setup step's.
#[derive(Default)]
pub(crate) struct Output {
    pub(crate) kept: Vec<u8>,
    /// Bytes cut from its start.
    pub(crate) cut: u64,
}

/// What a run printed, masked, as it was last read, and what it was made of: a window asks for it
/// at each refresh, and a server that says nothing has the same 64 KiB each time (#2512).
#[derive(Default)]
struct Masked {
    /// All it had printed, and how many of the vault's values there were.
    of: Option<(u64, usize)>,
    text: String,
}

impl Masked {
    /// The text of `of`, made by `mask` unless it is the one kept.
    fn of(&mut self, of: (u64, usize), mask: impl FnOnce() -> String) -> &str {
        if self.of != Some(of) {
            self.text = mask();
            self.of = Some(of);
        }
        &self.text
    }
}

#[derive(Clone, Copy)]
struct End {
    state: RunState,
    exit_code: Option<i32>,
    signal: Option<i32>,
    /// Who stopped it, for a run that was stopped: its result says so, never only "stopped".
    by: Option<StoppedBy>,
}

/// Who stops a run: no one else does (#1548). A call given up, its timeout or a turn cancelled
/// leaves it running.
#[derive(Clone, Copy, PartialEq, Eq)]
enum StoppedBy {
    /// The agent that started it (`run_status` with `action: stop`).
    Agent,
    /// The user (`run.stop`, a restart, a removal, the Stop on the turn that waits on it).
    User,
    /// A task's run that succeeded, to start it again (`then.restart`).
    Restart,
    /// Its session ended.
    Session,
    /// Its workspace was removed by an agent of its tree (`workspace` `remove`).
    Workspace,
    /// The daemon stopped: marked interrupted.
    Daemon,
}

impl StoppedBy {
    fn as_str(self) -> &'static str {
        match self {
            StoppedBy::Agent => "agent",
            StoppedBy::User => "user",
            StoppedBy::Restart => "restart",
            StoppedBy::Session => "session",
            StoppedBy::Workspace => "workspace",
            StoppedBy::Daemon => "daemon",
        }
    }

    fn parse(text: &str) -> Option<StoppedBy> {
        [
            StoppedBy::Agent,
            StoppedBy::User,
            StoppedBy::Restart,
            StoppedBy::Session,
            StoppedBy::Workspace,
            StoppedBy::Daemon,
        ]
        .into_iter()
        .find(|by| by.as_str() == text)
    }
}

impl Output {
    pub(crate) fn push(&mut self, read: &[u8]) {
        self.kept.extend_from_slice(read);
        if self.kept.len() > OUTPUT_KEPT + OUTPUT_MARGIN {
            let mut drop = self.kept.len() - OUTPUT_KEPT;
            // From a line's start, when there is one near.
            if let Some(newline) = self.kept[drop..].iter().position(|b| *b == b'\n')
                && newline < OUTPUT_MARGIN
            {
                drop += newline + 1;
            } else {
                // Inside a long line: never inside a word a token could be, whose end alone no
                // mask would know.
                let word = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.');
                if word(self.kept[drop - 1]) {
                    drop += self.kept[drop..]
                        .iter()
                        .take(OUTPUT_MARGIN)
                        .take_while(|b| word(**b))
                        .count();
                }
            }
            self.kept.drain(..drop);
            self.cut += drop as u64;
        }
    }

    /// How many bytes were printed, those cut included.
    fn printed(&self) -> u64 {
        self.cut + self.kept.len() as u64
    }

    /// What is kept, masked of the secrets of `env` and of `values`: once its start was cut, of
    /// the end of one the cut split too.
    pub(crate) fn masked(&self, env: &BTreeMap<OsString, OsString>, values: &[String]) -> String {
        let kept = String::from_utf8_lossy(&self.kept);
        // A diff shows what a file of secrets held before, which its place holds no more.
        let mut values = values.to_vec();
        values.extend(secrets::diff_values(&kept));
        let secrets = secrets::Secrets::new(env, &values);
        match self.cut {
            0 => secrets.mask(&kept),
            _ => secrets.mask(&secrets.mask_cut_start(&kept)),
        }
    }
}

// Running.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RunArguments {
    /// `command`, its name before tasks, is still read.
    #[serde(alias = "command")]
    task: Option<String>,
    line: Option<String>,
    repository: Option<String>,
    timeout: Option<u64>,
    /// `ready`: the agent is told when the run is ready.
    notify: Option<String>,
    #[allow(dead_code)]
    why: Option<String>,
    /// The values of the task's parameters.
    params: Option<Map<String, Value>>,
}

/// What a call to `run` asks, once its task is found and its line split.
struct Request {
    name: Option<String>,
    line: String,
    /// The words of the line as it is declared, which the gate judges.
    words: Vec<String>,
    /// The arguments its task's parameters put after them, checked against their bounds.
    args: Vec<String>,
    /// The values those arguments were made of, which a restart gives again.
    params: Map<String, Value>,
    repository: String,
    serve: bool,
    /// Where it runs.
    folder: Resolved,
    /// When it is ready and where it answers, as its task says.
    ready: Option<Box<Ready>>,
    down: Option<Box<Down>>,
    url: Option<Box<TaskUrl>>,
    /// The services its task needs.
    needs: Vec<String>,
    /// The tasks it restarts once it succeeds.
    restarts: Vec<String>,
}

impl Request {
    /// The task it runs, as it runs it: `None` for a line.
    fn named(&self) -> Option<NamedTask> {
        Some(NamedTask {
            name: self.name.clone()?,
            words: [self.words.clone(), self.args.clone()].concat(),
            folder: self.folder.clone(),
            service: Service {
                folder: None,
                line: flottille_core::params::shown(&self.line, &self.args),
                needs: self.needs.clone(),
                ready: self.ready.clone(),
                url: self.url.clone(),
                ask_before_running: false,
            },
            restarts: self.restarts.clone(),
        })
    }
}

fn request(daemon: &Daemon, place: &Place, args: RunArguments) -> Result<Request, Outcome> {
    request_of(daemon, place, args)?(place)
}

/// [`request`] in two steps: what the call asks, its task as the project declares it now, taken at
/// once; then, from what is returned, where it runs in the place, which reads the place's folders.
/// A task edited between the two changes nothing of the call.
fn request_of(
    daemon: &Daemon,
    place: &Place,
    args: RunArguments,
) -> Result<impl FnOnce(&Place) -> Result<Request, Outcome> + Send + use<>, Outcome> {
    let (repository, made) = taken(daemon, place, args)?;
    Ok(move |place: &Place| {
        let (repository, base) = place
            .base_for(repository.as_deref(), Folder::Line)
            .map_err(Outcome::Refused)?;
        Ok(made(repository.to_owned(), place.resolve(base, ".")))
    })
}

/// What a call asks, its task as the project declares it now, with nothing read of the place: the
/// repository it names, and the request it is, once that one's folder is known.
#[allow(clippy::type_complexity)]
fn taken(
    daemon: &Daemon,
    place: &Place,
    args: RunArguments,
) -> Result<
    (
        Option<String>,
        impl FnOnce(String, Resolved) -> Request + Send + use<>,
    ),
    Outcome,
> {
    let params = args.params.unwrap_or_default();
    let (mut extra, mut restarts) = (Vec::new(), Vec::new());
    let (name, line, repository, serve, ready, down, url, needs) = match (args.task, args.line) {
        (Some(name), None) => {
            let project = match projects::load_project(daemon, &place.project) {
                Ok(project) => project,
                Err(failure) => return Err(Outcome::Failed(failure.message)),
            };
            let Some(task) = project.tasks.get(&name) else {
                return Err(Outcome::Refused(format!(
                    "refused: the project has no task {name}: list them with tasks {{\"action\": \
                     \"list\"}}"
                )));
            };
            extra = flottille_core::params::arguments(&name, &task.params, Some(&params))
                .map_err(Outcome::Refused)?;
            restarts = task.restarts().to_vec();
            let repository = args.repository.or(task.repository.clone());
            (
                Some(name),
                task.line.clone(),
                repository,
                task.serve,
                task.ready.clone(),
                task.down.clone(),
                task.url.clone(),
                task.needs.to_vec(),
            )
        }
        (None, Some(_)) if !params.is_empty() => {
            return Err(Outcome::Refused(params_with_a_line()));
        }
        (None, Some(line)) => (
            None,
            line,
            args.repository,
            false,
            None,
            None,
            None,
            Vec::new(),
        ),
        _ => {
            return Err(Outcome::Refused(
                "refused: give exactly one of task (one of the project's) and line".into(),
            ));
        }
    };
    let words = split_line(&line).map_err(Outcome::Refused)?;
    let made = move |repository, folder| Request {
        name,
        line,
        words,
        args: extra,
        params,
        repository,
        serve,
        folder,
        ready,
        down,
        url,
        needs,
        restarts,
    };
    Ok((repository, made))
}

/// [`request`], the place's folders read off the runtime's thread, its task taken before the wait.
async fn request_aside(
    daemon: &Arc<Daemon>,
    place: &Place,
    args: RunArguments,
) -> Result<Request, Outcome> {
    let in_place = request_of(daemon, place, args)?;
    place
        .aside(in_place)
        .await
        .unwrap_or_else(|why| Err(Outcome::Failed(why)))
}

fn params_with_a_line() -> String {
    "refused: params are the values of a task's parameters: give them with task, not with a line"
        .into()
}

/// Why a call to `run` is refused before the gate is asked: values of a task's parameters outside
/// their bounds, unknown, missing, or given to a task with none or to a line. The task is judged
/// as it is declared, so a value is checked before anything is asked or runs. None for a call
/// that fits, or that the tool refuses for another reason.
pub fn params_refused(daemon: &Daemon, place: &Place, args: &Value) -> Option<String> {
    let args = serde_json::from_value::<RunArguments>(args.clone()).ok()?;
    match (args.task, args.line) {
        (Some(name), None) => {
            let project = projects::load_project(daemon, &place.project).ok()?;
            let task = project.tasks.get(&name)?;
            flottille_core::params::arguments(&name, &task.params, args.params.as_ref()).err()
        }
        (None, Some(_)) if args.params.is_some_and(|params| !params.is_empty()) => {
            Some(params_with_a_line())
        }
        _ => None,
    }
}

/// Why the push of `words`, run in `folder`, has nowhere to go: its repository has no remote. None
/// for a line that is no push, one that names an address, and one that forces or deletes, which
/// the gate says in its own words.
async fn nowhere_to_push(folder: &Path, words: &[String]) -> Option<String> {
    if !gate::is_push(words) {
        return None;
    }
    let (at, globals) = gate::git_globals(&words[1..]);
    let mut from = folder.to_owned();
    for (option, value) in globals {
        match option {
            "-C" => from.push(value.unwrap_or_default()),
            option if HARMLESS_GLOBALS.contains(&option) => {}
            // It may give a remote, or another git folder.
            _ => return None,
        }
    }
    let rest = &words[at + 2..];
    let forces = |word: &String| {
        ["-f", "-d", "--delete", "--mirror", "--prune"].contains(&word.as_str())
            || word.starts_with("--force")
            || word.starts_with(['+', ':'])
    };
    let elsewhere = |named: &String| named.contains(['/', ':']);
    let named = crate::message_checks::pushed_to(rest).ok()?;
    if rest.iter().any(forces) || rest.iter().any(|word| word.starts_with("--repo")) {
        return None;
    }
    if named.as_ref().is_some_and(elsewhere) || !crate::git::is_local_only(&from).await {
        return None;
    }
    Some(
        "refused: this repository has no remote, so there is nowhere to push and no pull request \
         to open: the work is saved by its commits, on their branch in the repository on this \
         machine, and nothing is left to send. Tell the user so, with the branch's name; a remote \
         is theirs to add (git remote add origin <address>)"
            .to_owned(),
    )
}

/// [`nowhere_to_push`] of a `run` call, before anyone is asked for it.
pub async fn refused_before(place: &Place, args: &Value) -> Result<(), Outcome> {
    let Some(words) = args["line"]
        .as_str()
        .and_then(|line| flottille_core::command::split_line(line).ok())
    else {
        return Ok(());
    };
    let Some((_, folder)) = place.known_base(args["repository"].as_str()) else {
        return Ok(());
    };
    match nowhere_to_push(folder, &words).await {
        Some(why) => Err(Outcome::Refused(why)),
        None => Ok(()),
    }
}

/// Why a run cannot be told ready, for `notify` on a task that does not say when it is.
fn says_no_ready(name: Option<&str>) -> Outcome {
    Outcome::Refused(match name {
        Some(name) => format!(
            "refused: task {name} says no ready (a line it prints, an address that answers or a \
             command that succeeds), so Flottille cannot tell when it is ready; it tells you when \
             the run ends, without notify"
        ),
        None => "refused: a line says no ready: only a task that says when it is ready can \
                 notify; Flottille tells you when the run ends, without notify"
            .into(),
    })
}

/// What a run's task says of where it answers and when it is ready, filled for the run.
struct Readied {
    /// Its address, or why it has none, both masked.
    url: Option<String>,
    url_error: Option<String>,
    probe: Option<Probe>,
    /// The text of its `down` line: none without a probe, a run with no ready state.
    down: Option<String>,
}

/// The run's address, or why it has none, both masked, its probe and its `down` text: `Err` when
/// the task's `ready` or `down` cannot be filled or split. A `ready` that asks the address it has
/// not got has no probe: the run cannot be told ready, which its reason says, rather than waiting
/// forever.
#[allow(clippy::too_many_arguments)]
async fn readied(
    daemon: &Daemon,
    ready: Option<&Ready>,
    down: Option<&Down>,
    url: Option<&TaskUrl>,
    names: &Names,
    env: &BTreeMap<OsString, OsString>,
    folder: &Path,
    secret_values: &[String],
) -> Result<Readied, String> {
    let (url, url_error) = match url {
        None => (None, None),
        Some(url) => match ready::address(daemon, url, names, env, secret_values, folder).await {
            Ok(address) => (Some(secrets::mask_also(&address, env, secret_values)), None),
            Err(why) => (None, Some(secrets::mask_also(&why, env, secret_values))),
        },
    };
    let asks_url = |template: &str| variables::check(template).is_err();
    let ready = match (ready, &url_error) {
        (
            Some(Ready::Url(template) | Ready::Line(template) | Ready::Command(template)),
            Some(why),
        ) if asks_url(template) => {
            let why = format!(
                "{why}; its ready asks for the address, so Flottille cannot tell when it is ready"
            );
            return Ok(Readied {
                url: None,
                url_error: Some(why),
                probe: None,
                down: None,
            });
        }
        (ready, _) => ready,
    };
    let probe = ready
        .map(|ready| ready::probe(ready, names, url.as_deref()))
        .transpose()
        .map_err(|why| format!("its ready cannot be used: {why}"))?;
    let down = down
        .filter(|_| probe.is_some())
        .map(|down| ready::down_text(down, names, url.as_deref()))
        .transpose()
        .map_err(|why| format!("its down cannot be used: {why}"))?;
    Ok(Readied {
        url,
        url_error,
        probe,
        down,
    })
}

/// The folder a call to `run` would run in, the words it would start and the task it names, for
/// the gate; nothing for a call that does not fit (the tool refuses it) and for any other tool.
pub fn reaches(
    daemon: &Daemon,
    place: &Place,
    tool: &str,
    args: &Value,
) -> (Vec<Resolved>, Vec<String>, Option<String>) {
    if tool != "run" {
        return (Vec::new(), Vec::new(), None);
    }
    let args = if args.is_null() {
        json!({})
    } else {
        args.clone()
    };
    serde_json::from_value::<RunArguments>(args)
        .ok()
        .and_then(|args| request(daemon, place, args).ok())
        .map_or_else(Default::default, |request| {
            (vec![request.folder], request.words, request.name)
        })
}

/// The arguments the values of a call to `run` put after its task's line, as the run will have
/// them; none for a call without values or that does not fit (the tool refuses it).
pub fn values_of(daemon: &Daemon, place: &Place, args: &Value) -> Vec<String> {
    serde_json::from_value::<RunArguments>(args.clone())
        .ok()
        .filter(|args| {
            args.params
                .as_ref()
                .is_some_and(|params| !params.is_empty())
        })
        .and_then(|args| request(daemon, place, args).ok())
        .map_or_else(Vec::new, |request| request.args)
}

/// The task a call to `run` names, as it would run now.
pub struct NamedTask {
    pub name: String,
    /// The words it starts, its values after its line.
    pub words: Vec<String>,
    pub folder: Resolved,
    /// Its line, its needs and the rest, as a service says them.
    pub service: Service,
    /// The tasks it restarts once it succeeds.
    pub restarts: Vec<String>,
}

/// The task a call to `run` names, its folder as `resolved` knows it: the folder to resolve when it
/// does not, since nothing is read of the place here. `None` for a line, and for a call that does
/// not fit.
pub fn named(
    daemon: &Daemon,
    place: &Place,
    args: &Value,
    resolved: impl FnOnce(&Path) -> Option<Resolved>,
) -> Result<Option<NamedTask>, std::path::PathBuf> {
    let args = serde_json::from_value::<RunArguments>(args.clone()).ok();
    let Some(args) = args.filter(|args| args.task.is_some()) else {
        return Ok(None);
    };
    let Ok((repository, made)) = taken(daemon, place, args) else {
        return Ok(None);
    };
    let Some((repository, base)) = place.known_base(repository.as_deref()) else {
        return Ok(None);
    };
    let folder = resolved(base).ok_or_else(|| base.to_owned())?;
    Ok(made(repository.to_owned(), folder).named())
}

/// The services a call to `run` would start first: those its task needs; none for a call that does
/// not fit.
pub fn needs_of(daemon: &Daemon, place: &Place, args: &Value) -> Vec<String> {
    serde_json::from_value::<RunArguments>(args.clone())
        .ok()
        .and_then(|args| request(daemon, place, args).ok())
        .map_or_else(Vec::new, |request| request.needs)
}

/// `approved` when the user or the judge let the call through: it may then run outside the place.
/// `judged`, the services the gate judged it to start first (`services::start_needed`). `read`, what
/// the task it names ran as the user or the judge read it (`services::pin`).
#[allow(clippy::too_many_arguments)]
pub async fn run(
    daemon: &Arc<Daemon>,
    agent: &str,
    place: &Place,
    args: Value,
    approved: bool,
    judged: &[String],
    read: &[String],
    cancelled: CancellationToken,
) -> Outcome {
    let call = args.clone();
    let args: RunArguments = match arguments("run", args) {
        Ok(args) => args,
        Err(refusal) => return refusal,
    };
    let notify = match args.notify.as_deref() {
        None => false,
        Some("ready") => true,
        Some(other) => {
            return Outcome::Refused(format!(
                "refused: notify has only \"ready\", not {other:?}: Flottille tells you when the \
                 run ends without it"
            ));
        }
    };
    let wait = args.timeout.unwrap_or(WAIT_SECONDS);
    if !(1..=WAIT_SECONDS_MAX).contains(&wait) {
        return Outcome::Refused(format!(
            "refused: timeout must be 1 to {WAIT_SECONDS_MAX} seconds: a run that takes longer \
             keeps going, read it with run_status"
        ));
    }
    let request = match request_aside(daemon, place, args).await {
        Ok(request) => request,
        Err(refusal) => return refusal,
    };
    let named = request.named();
    let Request {
        name,
        line,
        words,
        args,
        params,
        repository,
        serve,
        folder,
        ready,
        down,
        url,
        needs,
        restarts: _,
    } = request;
    // A parameter's value is a whole argument as it was given: never split nor templated.
    let line = flottille_core::params::shown(&line, &args);
    // Whether it pushes, and so is lent the user's credentials, is the task's as declared: a
    // value never makes a line a push.
    let declared_push = gate::is_push(&words);
    let words = [words, args].concat();
    if notify && ready.is_none() {
        return says_no_ready(name.as_deref());
    }
    if let Some(why) = nowhere_to_push(&folder.path, &words).await {
        return Outcome::Refused(why);
    }
    let (task, from) = (name.clone(), now_ms());
    let said_elsewhere = || elsewhere_before(daemon, place, task.as_deref(), from);
    if !approved && let Verdict::Deny(why) = gate::contained(std::slice::from_ref(&folder)) {
        return Outcome::Refused(why);
    }
    // A server already running for the agent is joined, not started twice.
    let serving = match (serve, name.as_deref()) {
        (true, Some(task)) => Some(daemon.mcp.runs.serving(Some(agent), &place.project, task)),
        _ => None,
    };
    let _serving = match &serving {
        Some(lock) => Some(lock.lock().await),
        None => None,
    };
    // Read before it is described, which takes the same lock: held across it, the daemon waits
    // on itself for ever.
    let joined = daemon
        .mcp
        .runs
        .runs
        .lock()
        .unwrap()
        .values()
        .find(|g| {
            // A bot has a server of the same name in each project.
            g.run.agent.as_deref() == Some(agent)
                && g.run.project == place.project
                && g.run.name == name
        })
        .cloned();
    if serve && let Some(going) = joined {
        if notify {
            notify_when_ready(daemon, &going);
        }
        crate::mcp::started_run(&going.run.id);
        let described = describe(daemon, &going.run.id, (None, None), false, true);
        return Outcome::Done(format!("{}{described}", said_elsewhere()));
    }
    // The project's checks of a commit's message, then the commit checks of its repository,
    // before git makes it.
    // A bot's own place is no project's: they are those of the project its line works in.
    let bots = match place.project.is_empty() {
        true => match crate::bots::checked_in(daemon, agent, place, &folder.path, &words).await {
            Ok(places) => places,
            Err(refusal) => return Outcome::Refused(refusal),
        },
        false => Vec::new(),
    };
    let mut checked_at: Vec<crate::message_checks::Where> = bots
        .iter()
        .map(|checked| crate::message_checks::Where {
            daemon,
            place: &checked.place,
            repository: &checked.repository,
            folder: &checked.folder,
        })
        .collect();
    if !place.project.is_empty() {
        checked_at.push(crate::message_checks::Where {
            daemon,
            place,
            repository: &repository,
            folder: &folder.path,
        });
    }
    let checks = async {
        for at in &checked_at {
            crate::message_checks::commits(at, &folder.path, &words).await?;
            crate::commit_checks::commits(at, &folder.path, &words).await?;
        }
        Ok::<_, String>(())
    };
    tokio::select! {
        checked = checks => {
            if let Err(refusal) = checked {
                return Outcome::Refused(refusal);
            }
        }
        () = cancelled.cancelled() => {
            return Outcome::Failed("the call was stopped before it ended".into());
        }
    }
    // The task taken above is the one that runs. What it needs is read from its file now, and may
    // have changed while it waited and was checked.
    let now = named
        .as_ref()
        .map(|task| crate::services::task_said(daemon, place, task).1);
    let changed = |now: &Vec<String>| !crate::services::same(read, now);
    if !read.is_empty() && now.as_ref().is_none_or(changed) {
        return Outcome::Refused(format!(
            "refused: {} changed since it was allowed, so nothing ran: call again",
            crate::actions::names("run", &call)
        ));
    }
    let needed = tokio::select! {
        needed = crate::services::start_needed(daemon, &needs, Some(judged)) => needed,
        () = cancelled.cancelled() => {
            return Outcome::Failed("the call was stopped before it ended".into());
        }
    };
    let started = match needed {
        Ok(started) => started,
        Err(why) => {
            return Outcome::Refused(format!(
                "refused: task {} cannot run: {why}",
                name.as_deref().unwrap_or_default()
            ));
        }
    };
    let services_said = match started.is_empty() {
        true => String::new(),
        false => format!("started the services it needs: {}\n", started.join(", ")),
    };
    // Read at each run's start: a switch reaches the next run, never one that goes on.
    let full = crate::judge::mode(daemon, agent) == GateMode::Full;
    let env = match full {
        true => own_environment(place, &repository),
        false => environment(daemon, place, &repository),
    };
    let mut env = match env {
        Ok(env) => env,
        Err(why) => return Outcome::Failed(why),
    };
    copy_settings(&daemon.paths.data, &folder, &mut env).await;
    // Only a push the gate read, and that the user or the judge let through, goes out. The
    // remote's program that receives it is git's own, over a `remote.<name>.receivepack` a run
    // may have written: git takes the first it reads, the repository's, so only the line's own
    // option wins over it (the gate refuses the agent's).
    // In Full, a push is a run of the user's own as any other: never lent (`own_environment`).
    let pushing = approved && !full && declared_push && gate::is_push(&words);
    // The words added to it below (its probe's `--dry-run`) must be read as options of their own.
    if pushing && let Err(refusal) = crate::message_checks::push_options(&words) {
        return Outcome::Refused(refusal);
    }
    let pushed_words = match pushing {
        true => receiving(&words),
        false => words.clone(),
    };
    // A push to paths alone needs nothing of the user's: it runs in the sandbox, as a run's own
    // would, with the hooks and settings of the repositories it reaches. Any other goes outside
    // the sandbox, as the user's own, judged from what its `ssh` reads now, and to no path.
    let to_paths = match pushing {
        true => {
            let to_paths_env = to_paths_env(&env);
            tokio::select! {
                paths = to_paths(&folder.path, &pushed_words, &to_paths_env) => {
                    paths.then_some(to_paths_env)
                }
                () = cancelled.cancelled() => {
                    return Outcome::Failed("the call was stopped before it ended".into());
                }
            }
        }
        false => None,
    };
    // Before anything of it runs outside the sandbox: where no push goes out, none is judged.
    if pushing
        && to_paths.is_none()
        && let Some(why) = crate::pushed::unlifted()
    {
        return Outcome::Refused(format!("refused: {}", crate::pushed::unlifted_said(&why)));
    }
    let judged = match pushing && to_paths.is_none() {
        true => Some(crate::pushed::judged(&folder.path).await),
        false => None,
    };
    let unlent_said = match judged.as_ref().and_then(|judged| judged.unlent.as_deref()) {
        Some(why) => format!("{}\n", crate::pushed::said(why)),
        None => String::new(),
    };
    // It runs from a folder of the daemon's, with none of the repository's settings but which
    // refs go where: a proxy, a rewritten URL or a header a run wrote never applies to it.
    let mut push_folder = match &judged {
        Some(_) => match push_folder(daemon, &folder.path, &pushed_words).await {
            Ok(made) => Some(made),
            Err(why) => return Outcome::Refused(format!("refused: {why}")),
        },
        None => None,
    };
    let lifted = match judged {
        Some(judged) => {
            let env = |from: Option<&crate::push_folder::PushFolder>| {
                lifted(
                    judged.ssh.clone(),
                    crate::confine::bus_replaced(),
                    judged.unlent.is_none(),
                    from,
                )
            };
            let mut lifted_env = env(push_folder.as_ref());
            // Read with every setting the push reads: the user's `push.default` may be set for
            // one forge alone.
            if let Some(made) = push_folder.as_mut() {
                made.destined(&lifted_env, &pushed_words).await;
                if let Err(why) = made.unsteered(&lifted_env).await {
                    return Outcome::Refused(format!("refused: {why}"));
                }
                lifted_env = env(Some(made));
            }
            Some(lifted_env)
        }
        None => None,
    };
    // Outside the sandbox, the `git` found at the daemon's start, never one a run put first in
    // the `PATH`.
    let pushed_words = match &lifted {
        Some(_) => match crate::git::program() {
            Some(git) => {
                let mut words = pushed_words;
                words[0] = git.to_string_lossy().into_owned();
                words
            }
            None => return Outcome::Refused(format!("refused: {}", crate::git::UNFOUND)),
        },
        None => pushed_words,
    };
    let services_said = format!("{unlent_said}{services_said}");
    // The project's checks of each commit the push sends, and its branch format on each branch
    // it makes, before it goes: however the commits were made, through a command the checks at
    // commit time read or not.
    let checked_with = match (&lifted, &to_paths) {
        (Some(lifted), _) => Some((lifted, true)),
        (None, Some(to_paths)) => Some((to_paths, false)),
        (None, None) if full && gate::is_push(&words) => Some((&env, true)),
        (None, None) => None,
    };
    if let Some((pushed_env, outside)) = checked_with {
        let checks = async {
            for at in &checked_at {
                crate::message_checks::push(at, &folder.path, &pushed_words, pushed_env, outside)
                    .await?;
            }
            Ok::<_, String>(())
        };
        tokio::select! {
            checked = checks => {
                if let Err(refusal) = checked {
                    return Outcome::Refused(refusal);
                }
            }
            () = cancelled.cancelled() => {
                return Outcome::Failed("the call was stopped before it ended".into());
            }
        }
    }
    // Never the submodules' pushes, which run with their own settings and receiving program.
    let pushed_words = match pushing {
        true => unrecursed(&pushed_words),
        false => pushed_words,
    };
    let secret_values = match place.secrets().await {
        Ok(values) => values,
        Err(why) => return Outcome::Failed(why),
    };
    let Readied {
        url,
        url_error,
        probe,
        down,
    } = match readied(
        daemon,
        ready.as_deref(),
        down.as_deref(),
        url.as_deref(),
        &names(place, &repository),
        // A push's probes are not the push: they run in the sandbox.
        &env,
        &folder.path,
        &secret_values,
    )
    .await
    {
        Ok(readied) => readied,
        Err(why) => return Outcome::Refused(format!("refused: {why}")),
    };
    let id = match new_id() {
        Ok(id) => id,
        Err(error) => return Outcome::Failed(error.to_string()),
    };
    let run = Run {
        id: id.clone(),
        agent: Some(agent.to_owned()),
        name,
        // What is stored, sent in `run.started` and shown is masked like a call's arguments.
        line: line_masked(&line, &secret_values),
        folder: folder.path,
        state: RunState::Running,
        exit_code: None,
        signal: None,
        started_at: now_ms(),
        ended_at: None,
        output: String::new(),
        dismissed: false,
        project: place.project.clone(),
        ready: probe.as_ref().map(|_| Readiness::Starting),
        url,
        url_error,
        workspace: None,
        by_user: false,
    };
    // A line the gate let through at once only reads, or writes the files it names; a task, or
    // a line of the same words, may run anything.
    let guarded = match approved || run.name.is_some() || a_task(daemon, place, &words) {
        true => match guard(daemon, place, &run).await {
            Ok(guard) => Some(guard),
            Err(why) => return Outcome::Refused(format!("refused: {why}")),
        },
        false => None,
    };
    if let Err(why) = crate::git::held::answers(&run.folder).await {
        return Outcome::Failed(why);
    }
    // Nothing waits any more: what `start` does not look at again is, here.
    if full && crate::judge::mode(daemon, agent) != GateMode::Full {
        return Outcome::Refused(
            "refused: the session left Full while this command was made ready, so it was not run \
             as the user's own: call again"
                .into(),
        );
    }
    if let Err(why) = start(
        daemon,
        run,
        pushed_words,
        to_paths.unwrap_or(env),
        lifted,
        push_folder,
        secret_values,
        Phase::Waited,
        Readying {
            probe,
            down,
            notify,
            serve,
        },
        guarded,
        &needs,
        full,
        Vec::new(),
    ) {
        return Outcome::Failed(why);
    }
    keep_params(daemon, &id, &params);
    if let Some(now) = &now {
        keep_allowed(daemon, &id, place, &crate::services::allowed(now, &[]));
    }
    crate::mcp::started_run(&id);
    if serve {
        detach(daemon, &id);
        let described = describe(daemon, &id, (None, None), false, true);
        return Outcome::Done(format!("{services_said}{}{described}", said_elsewhere()));
    }
    // Held now: once ended, the run is no longer among those going on.
    let going = daemon.mcp.runs.runs.lock().unwrap().get(&id).cloned();
    let ended = wait_for_end(daemon, &id);
    // What the answer would leave of a result for notes, were it given now. What comes before
    // the run is measured once: the room is measured at each note, and the line reads the store.
    let before = std::sync::LazyLock::new(|| {
        said_elsewhere().chars().count() + services_said.chars().count()
    });
    let room = || {
        let answer = describe(daemon, &id, (None, None), false, true);
        crate::mcp::RESULT_LIMIT.saturating_sub(*before + answer.chars().count())
    };
    // A call given up (its turn cancelled to take a delivery, a message sent at once) leaves its
    // run going, as its timeout does: its end is delivered (#1548). One given up as its run ended
    // has no one to answer: that end is delivered too. An urgent note for its agent that fits in
    // the answer answers the call early, the run detached as at its timeout, and the note goes in
    // that answer: the turn is kept (#1558).
    tokio::select! {
        biased;
        () = ended => {
            if cancelled.is_cancelled() && let Some(going) = &going {
                tell_given_up(daemon, going).await;
            }
        }
        () = tokio::time::sleep(Duration::from_secs(wait)) => detach(daemon, &id),
        () = cancelled.cancelled() => {
            if let Some(going) = &going && !detach_going(going) {
                tell_given_up(daemon, going).await;
            }
        }
        () = deliveries::pinned_for(daemon, agent, room) => detach(daemon, &id),
    }
    let described = describe(daemon, &id, (None, None), false, true);
    Outcome::Done(format!("{services_said}{}{described}", said_elsewhere()))
}

/// A task the user runs from the window, in the project folder (`main`): a run of no agent's,
/// which the gate does not see, since the user asked for it, in the environment an agent's run
/// gets. The services it needs are started and waited for first (up to `services::READY_LIMIT`);
/// the run itself is not waited for: the window follows it in the project's list of commands. A
/// task that keeps running and already runs for the user is joined, not started twice.
pub async fn run_for_user(
    daemon: &Arc<Daemon>,
    project: &flottille_core::project::Project,
    name: &str,
    workspace: Option<&str>,
    params: &Map<String, Value>,
) -> Result<String, String> {
    let task = project
        .tasks
        .get(name)
        .ok_or_else(|| format!("project {} has no task named {name}", project.name))?;
    let args = flottille_core::params::arguments(name, &task.params, Some(params))?;
    let place = user_place(daemon, project, workspace)?;
    let serving = task
        .serve
        .then(|| daemon.mcp.runs.serving(None, &project.name, name));
    let _serving = match &serving {
        Some(lock) => Some(lock.lock().await),
        None => None,
    };
    if task.serve
        && let Some(going) = daemon.mcp.runs.runs.lock().unwrap().values().find(|g| {
            g.run.agent.is_none()
                && g.run.project == project.name
                && g.run.workspace == place.workspace
                && g.run.name.as_deref() == Some(name)
        })
    {
        return Ok(going.run.id.clone());
    }
    // As they are when they start: the wait below may be long.
    let services = crate::services::needs_pin(daemon, &task.needs);
    crate::services::start_needed(daemon, &task.needs, None)
        .await
        .map_err(|why| format!("task {name} cannot run: {why}"))?;
    let words = [split_line(&task.line)?, args.clone()].concat();
    let asked = task.repository.clone();
    let read = place.aside(move |place| {
        let (repository, base) = place.base_for(asked.as_deref(), Folder::Task)?;
        let folder = place.resolve(base, ".");
        Ok::<_, String>((repository.to_owned(), folder, place.read_secrets()?))
    });
    let (repository, folder, secret_values) = read.await??;
    let named = NamedTask {
        name: name.to_owned(),
        words: words.clone(),
        folder: folder.clone(),
        service: Service {
            folder: None,
            line: flottille_core::params::shown(&task.line, &args),
            needs: task.needs.to_vec(),
            ready: task.ready.clone(),
            url: task.url.clone(),
            ask_before_running: false,
        },
        restarts: task.restarts().to_vec(),
    };
    let (_, mut allowed) = crate::services::task_said(daemon, &place, &named);
    allowed.truncate(1);
    allowed.extend(crate::services::held(&services, None));
    let env = environment(daemon, &place, &repository)?;
    let Readied {
        url,
        url_error,
        probe,
        down,
    } = readied(
        daemon,
        task.ready.as_deref(),
        task.down.as_deref(),
        task.url.as_deref(),
        &names(&place, &repository),
        &env,
        &folder.path,
        &secret_values,
    )
    .await?;
    let id = new_id().map_err(|error| error.to_string())?;
    let run = Run {
        id: id.clone(),
        agent: None,
        name: Some(name.to_owned()),
        line: line_masked(
            &flottille_core::params::shown(&task.line, &args),
            &secret_values,
        ),
        folder: folder.path,
        state: RunState::Running,
        exit_code: None,
        signal: None,
        started_at: now_ms(),
        ended_at: None,
        output: String::new(),
        dismissed: false,
        project: project.name.clone(),
        ready: probe.as_ref().map(|_| Readiness::Starting),
        url,
        url_error,
        workspace: place.workspace.clone(),
        by_user: false,
    };
    crate::git::held::answers(&run.folder).await?;
    // The task is run as the user sees it.
    let now = projects::load_project(daemon, &project.name);
    if now.is_ok_and(|now| now.tasks.get(name) != Some(task) || now.folder != project.folder) {
        return Err(format!(
            "task {name} changed while its folder was read: run it again"
        ));
    }
    start(
        daemon,
        run,
        words,
        env,
        None,
        None,
        secret_values,
        Phase::Waited,
        Readying {
            probe,
            down,
            notify: false,
            serve: task.serve,
        },
        None,
        &task.needs,
        false,
        Vec::new(),
    )?;
    keep_params(daemon, &id, params);
    keep_allowed(daemon, &id, &place, &allowed);
    Ok(id)
}

/// A command the user runs, as it is kept for a restart too (`Store::set_run_commands`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UserCommand {
    /// The program, then each argument as it is given.
    pub words: Vec<String>,
    /// Where it runs.
    pub folder: PathBuf,
}

/// A block of the conversation of an agent, as it would run for the user: what its dialog shows
/// (`run.check`), and what `run.start` runs.
pub struct UserLine {
    /// Its commands, in order; none for a block that could not be read, the shell alone for one
    /// that needs it.
    pub commands: Vec<UserCommand>,
    /// The text given to a shell, for a block that needs one.
    pub shell: Option<String>,
    /// The place of the conversation.
    pub place: Place,
    /// Where the first command runs.
    pub folder: PathBuf,
    /// Where the user's home and the place really are, either being maybe a link.
    real: (Option<PathBuf>, PathBuf),
    /// This machine's name, when it has one for the user's others.
    pub machine: Option<String>,
    /// Why it does not run, in the user's words.
    pub refused: Option<String>,
}

/// What the user confirmed: what `run.check` answered and their dialog showed.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Confirmed {
    /// Those of a block of one command, all that an older window knows.
    words: Vec<String>,
    folder: String,
    machine: Option<String>,
    /// The commands of a block of several.
    #[serde(default)]
    commands: Vec<ConfirmedCommand>,
    /// What a shell runs, for a block that needs one.
    shell: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfirmedCommand {
    words: Vec<String>,
    folder: String,
}

impl UserLine {
    /// A folder as the user reads it: `~/…` in their home.
    pub fn shown(&self, folder: &Path) -> String {
        let home = self.place.home.as_deref();
        // The folder is the real one, where the home may be a link.
        let rest = [home, self.real.0.as_deref()]
            .into_iter()
            .flatten()
            .find_map(|home| folder.strip_prefix(home).ok());
        match rest {
            Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
            Some(rest) => format!("~/{}", rest.display()),
            None => folder.display().to_string(),
        }
    }

    /// Whether the first command runs in the place of the conversation, not where a `cd` led out
    /// of it.
    pub fn in_place(&self) -> bool {
        self.folder.starts_with(&self.place.root) || self.folder.starts_with(&self.real.1)
    }

    fn is(&self, confirmed: &Confirmed) -> bool {
        let same = |command: &UserCommand, words: &[String], folder: &str| {
            command.words == words && self.shown(&command.folder) == folder
        };
        let commands = match (&self.commands[..], &confirmed.commands[..]) {
            // The text is what runs, whichever shell reads it.
            _ if self.shell.is_some() || confirmed.shell.is_some() => self.shell == confirmed.shell,
            // Refused, for a reason that is said rather than "changed".
            ([], _) => confirmed.words.is_empty() && confirmed.commands.is_empty(),
            ([one], []) => same(one, &confirmed.words, &confirmed.folder),
            (read, confirmed) => {
                read.len() == confirmed.len()
                    && read
                        .iter()
                        .zip(confirmed)
                        .all(|(command, as_said)| same(command, &as_said.words, &as_said.folder))
            }
        };
        commands
            && self.shown(&self.folder) == confirmed.folder
            && self.machine == confirmed.machine
    }
}

/// Why a line of the user's did not start.
pub enum NotStarted {
    /// It would run something else, or elsewhere, than what the user confirmed.
    Changed,
    Refused(String),
}

/// Reads `line`, a block of a message of `agent` marked `language`, for the user: its commands,
/// their words as the user's shell gives them (`flottille_core::user_line`), where each runs, and
/// why none does when none does. All that can be known before it starts is said here, before the
/// user answers.
///
/// Its folders are read off the runtime's thread, and where it runs is looked at again after.
pub async fn read_user_line(
    daemon: &Daemon,
    agent: &str,
    line: &str,
    language: Option<&str>,
) -> Result<UserLine, String> {
    let (_, place, base) = user_line_place(daemon, agent)?;
    // A `cd` may lead to another disk: it is waited for as itself, never the place in its stead.
    for folder in folders_of(&place, line, &base) {
        crate::git::held::answers(&folder).await?;
    }
    let (of, text, from) = (place, line.to_owned(), base.clone());
    let language = language.map(str::to_owned);
    let looked = move || look_at_block(&of, &text, language.as_deref(), &from);
    let looked = crate::git::held::read_in(&base, crate::git::Class::Read, looked).await?;
    let (agent, place, now) = user_line_place(daemon, agent)?;
    if now != base {
        return Err("its place changed while it was read: ask again".into());
    }
    let (commands, shell, refused) = match looked.read {
        Ok((commands, shell)) => {
            let refused = if agent.state.is_final() {
                Some("The session has ended: resume it to run a command in it.".to_owned())
            } else if crate::workspaces::being_removed(daemon, &agent.id, "run").is_some() {
                Some("Its workspace is being removed: ask again once it is.".to_owned())
            } else {
                looked.not_runnable
            };
            (commands, shell, refused)
        }
        Err(why) => (Vec::new(), None, Some(why)),
    };
    Ok(UserLine {
        folder: commands.first().map_or(base, |first| first.folder.clone()),
        commands,
        shell,
        place,
        real: looked.real,
        machine: crate::across::own_name(daemon),
        refused,
    })
}

/// The agent whose message a block is of, its place, and the folder the block starts in.
fn user_line_place(daemon: &Daemon, agent: &str) -> Result<(Agent, Place, PathBuf), String> {
    // A caller of another machine stood in for here is no agent of this machine's.
    let agent = daemon
        .read(|store| store.agent(agent))
        .map_err(|error| error.to_string())?
        .filter(|agent| !crate::across::is_stand_in(&agent.id))
        .ok_or_else(|| format!("there is no agent {agent}"))?;
    let place = crate::mcp::grant_of(daemon, &agent)?.place;
    // A bot has no project: it runs in the user's home.
    let folder = match (&place.home, place.project.is_empty()) {
        (Some(home), true) => home.clone(),
        _ => place.root.clone(),
    };
    Ok((agent, place, folder))
}

/// The folders the `cd`s of a block lead to from `base`, as they are written.
fn folders_of(place: &Place, line: &str, base: &Path) -> Vec<PathBuf> {
    let home = place.home.as_ref().and_then(|home| home.to_str());
    let folders: Vec<String> = match user_line::read(line, home.unwrap_or_default()) {
        Ok(Block::Steps(steps)) => steps
            .into_iter()
            .filter_map(|(_, step)| match step {
                Step::Folder(to) => Some(to),
                Step::Command(_) => None,
            })
            .collect(),
        Ok(Block::Shell { folders, .. }) => folders,
        Err(_) => Vec::new(),
    };
    let mut at = base.to_owned();
    folders
        .iter()
        .map(|to| {
            at.push(to);
            at.clone()
        })
        .collect()
}

/// What the folders of a block say of it.
struct Looked {
    /// As [`read_block`] gives it.
    read: Result<(Vec<UserCommand>, Option<String>), String>,
    not_runnable: Option<String>,
    /// As [`UserLine`] keeps it.
    real: (Option<PathBuf>, PathBuf),
}

/// Reads a block and all it needs of the disk, which may never answer: played aside.
fn look_at_block(place: &Place, line: &str, language: Option<&str>, base: &Path) -> Looked {
    let read = read_block(place, line, language, base);
    let commands = read.as_ref().map_or(&[][..], |(commands, _)| &commands[..]);
    let not_runnable = commands
        .iter()
        .enumerate()
        .find_map(|(at, command)| not_runnable(place, at, command));
    let real = |folder: &Path| std::fs::canonicalize(folder).ok();
    let real = (
        place.home.as_deref().and_then(real),
        real(&place.root).unwrap_or_else(|| place.root.clone()),
    );
    Looked {
        read,
        not_runnable,
        real,
    }
}

/// Whether a character of a line does not show, or turns the text around it.
fn unseen(c: char) -> bool {
    flottille_link::hidden(c)
        || (c.is_control() && !matches!(c, '\n' | '\t'))
        || (c.is_whitespace() && !c.is_ascii())
}

/// What a card says of a line someone else wrote, each `unseen` character by its number.
pub fn visible(text: &str) -> String {
    text.chars()
        .map(|c| match unseen(c) {
            true => format!("[U+{:04X}]", u32::from(c)),
            false => c.to_string(),
        })
        .collect()
}

/// What a block the user runs is, from the folder `base`: its commands, each in its folder, or,
/// for one that needs a shell, the shell alone, with the text it is given; or why it does not run.
/// This is where a block is refused, whatever it needs, and the only place a shell is given a
/// text: what the user clicked, never what an agent calls (`run_line_for_user`).
fn read_block(
    place: &Place,
    line: &str,
    language: Option<&str>,
    base: &Path,
) -> Result<(Vec<UserCommand>, Option<String>), String> {
    if line.contains(secrets::MASK) {
        return Err(format!(
            "It holds a secret, shown as {}: copy it into a terminal and write the secret there.",
            secrets::MASK
        ));
    }
    // What the user reads must be what is there: nothing invisible, nothing that turns the text.
    if let Some(c) = line.chars().find(|c| unseen(*c)) {
        return Err(format!(
            "It holds a character that does not show (U+{:04X}): what you read is not what would \
             run.",
            u32::from(c)
        ));
    }
    if names_flottille(line) {
        return Err(
            "It is a command of Flottille's own, which answers no command run from a \
             conversation: copy it into a terminal to run it."
                .into(),
        );
    }
    let home = place.home.as_ref().and_then(|home| home.to_str());
    let home = home.unwrap_or_default();
    match user_line::read(line, home)? {
        Block::Steps(steps) => {
            let steps = steps.into_iter().map(|(_, step)| step);
            Ok((placed(steps, base, home)?, None))
        }
        Block::Shell { folders, text } => {
            // Another shell reads the same text otherwise: `$DIR` that fish set is empty in bash.
            match language.map(str::to_ascii_lowercase).as_deref() {
                Some("sh" | "bash" | "shell") => {}
                Some(other) => {
                    return Err(format!(
                        "It is a {other} block that needs its shell, and only one of sh or bash \
                         is given to a shell: copy it into a terminal to run it."
                    ));
                }
                None => {
                    return Err(
                        "It needs a shell, and this window is too old to say which: update \
                         Flottille here to run it."
                            .into(),
                    );
                }
            }
            let steps = folders.into_iter().map(Step::Folder);
            // `sh` where there is no `bash`: nothing of a block says it needs more than POSIX.
            let shell = match in_path(place, base, "bash") {
                true => "bash",
                false => "sh",
            };
            // It ends where `-e` ends it, by the shell's own rules: not at a failure on the left of
            // `&&` or `||`, nor at a part of a pipe, which a `head` would fail.
            let words = [shell, "-e", "-c", &text].map(str::to_owned).to_vec();
            let command = Step::Command(words);
            Ok((placed(steps.chain([command]), base, home)?, Some(text)))
        }
    }
}

/// Whether a block names a command of Flottille's where a command starts, as far as it is read
/// without a shell. The daemon refuses such a client whatever is read here: it descends from it.
fn names_flottille(block: &str) -> bool {
    let starts = |part: &str| {
        part.split_whitespace()
            .find(|word| {
                let runs_another = ["env", "sudo", "exec", "command", "nohup", "nice", "time"];
                !gate::assignment(word) && !word.starts_with('-') && !runs_another.contains(word)
            })
            .is_some_and(|word| gate::base(word) == "flottille")
    };
    unquoted(block).lines().any(starts)
}

/// A block with a line for each place a command may start in it, its quotes read: what one holds
/// is text, a part of its word, but for the commands a double one runs (`"$(…)"`).
fn unquoted(block: &str) -> String {
    const APART: [char; 7] = [';', '|', '&', '(', ')', '{', '}'];
    let text = |c: char| match c.is_whitespace() || APART.contains(&c) {
        true => '_',
        false => c,
    };
    let mut read = String::new();
    // What is open: a double quote, a backtick, a parenthesis.
    let mut open: Vec<char> = Vec::new();
    let mut chars = block.chars().peekable();
    while let Some(c) = chars.next() {
        let quoted = open.last() == Some(&'"');
        match c {
            // A line continued is one line.
            '\\' => read.extend(chars.next().filter(|next| *next != '\n').map(text)),
            '"' if quoted => {
                open.pop();
            }
            '"' => open.push(c),
            '`' => {
                if open.last() == Some(&'`') {
                    open.pop();
                } else {
                    open.push(c);
                }
                read.push('\n');
            }
            '$' if quoted && chars.peek() == Some(&'(') => {
                chars.next();
                open.push('(');
                read.push('\n');
            }
            c if quoted => read.push(text(c)),
            '\'' => read.extend(chars.by_ref().take_while(|c| *c != '\'').map(text)),
            '#' if read.chars().next_back().is_none_or(char::is_whitespace) => {
                while chars.next_if(|c| *c != '\n').is_some() {}
            }
            c if APART.contains(&c) => {
                if c == '(' {
                    open.push(c);
                } else if c == ')' && open.last() == Some(&'(') {
                    open.pop();
                }
                read.push('\n');
            }
            c => read.push(c),
        }
    }
    read
}

/// The commands of `steps`, each in its folder: `base`, or where the `cd`s before it lead. Each
/// folder must be there now, even one an earlier command would make, since the user reads it
/// before they answer.
fn placed(
    steps: impl IntoIterator<Item = Step>,
    base: &Path,
    home: &str,
) -> Result<Vec<UserCommand>, String> {
    // As a shell does, `..` leaves a link by the folder the link is in; the folder shown and run
    // in is the real one.
    let mut at = base.to_owned();
    let mut folder = std::fs::canonicalize(base).unwrap_or_else(|_| base.to_owned());
    let mut commands = Vec::new();
    for step in steps {
        match step {
            Step::Folder(to) => {
                // Called as the user reads it.
                let called = match to.strip_prefix(home).filter(|_| !home.is_empty()) {
                    Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
                    _ => to.clone(),
                };
                for part in Path::new(&to).components() {
                    if part == Component::ParentDir {
                        // A folder it leaves must be there too.
                        entered(&at, &called)?;
                        at.pop();
                    } else {
                        at.push(part);
                    }
                }
                folder = entered(&at, &called)?;
            }
            Step::Command(words) => commands.push(UserCommand {
                words,
                folder: folder.clone(),
            }),
        }
    }
    Ok(commands)
}

/// The real folder at `path`, which a `cd` calls `named`, or why it cannot be entered.
fn entered(path: &Path, named: &str) -> Result<PathBuf, String> {
    // Its `.` is read only by who may enter it.
    std::fs::metadata(path.join("."))
        .and_then(|_| std::fs::canonicalize(path))
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => {
                format!("There is no folder {named} on this machine: nothing runs.")
            }
            std::io::ErrorKind::NotADirectory => {
                format!("{named} is not a folder: nothing runs.")
            }
            std::io::ErrorKind::PermissionDenied => {
                format!("You may not enter the folder {named}: nothing runs.")
            }
            _ => format!("The folder {named} cannot be entered ({error}): nothing runs."),
        })
}

/// The commands of a run as one line: what is shown of it, never read back.
fn line_of(commands: &[UserCommand]) -> String {
    let mut parts = Vec::new();
    let mut folder = commands.first().map(|first| &first.folder);
    for command in commands {
        if folder != Some(&command.folder) {
            parts.push(cd_to(&command.folder));
            folder = Some(&command.folder);
        }
        parts.push(user_line::written(&command.words));
    }
    parts.join(user_line::THEN)
}

fn cd_to(folder: &Path) -> String {
    user_line::written(&["cd".to_owned(), folder.display().to_string()])
}

/// Why the command `at` of a block does not run, when it is known before the block starts.
fn not_runnable(place: &Place, at: usize, command: &UserCommand) -> Option<String> {
    let UserCommand { words, folder } = command;
    if !folder.is_dir() {
        return Some(format!("Its folder {} is gone.", folder.display()));
    }
    let program = &words[0];
    let found = match program.contains('/') {
        // One the commands before it may make (`cargo build`, then `target/debug/app`).
        true => at > 0 || is_program(&folder.join(program)),
        false => in_path(place, folder, program),
    };
    (!found).then(|| format!("There is no program {program} on this machine."))
}

fn is_program(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Whether the `PATH` of the place has `program`, for a command run in `folder`.
fn in_path(place: &Place, folder: &Path, program: &str) -> bool {
    // An empty part of the `PATH` is the folder it runs in.
    search_path(place, ".").is_some_and(|path| {
        std::env::split_paths(&path).any(|at| is_program(&folder.join(at).join(program)))
    })
}

/// A block of the conversation of `agent` the user runs (`run.start`): the user's word, so the gate
/// is not asked, in their own environment and confined in no way, as in their terminal, so that a
/// graphical program shows. It is a run of the agent's, which reads it (`run_status`) and is told
/// of its end as of a run that outlived its call. It runs as `read_user_line` says, in a shell only
/// when it needs one, or not at all, and only what the user `confirmed`, where they read it: the
/// place may have changed since (its workspace removed, the session is in the project's own folder).
///
/// Its one caller is `run.start` (`run_methods.rs`), which answers a client's connection alone: one
/// of this machine that no agent started (`daemon.rs`, `started_by_an_agent`), or a request the
/// device of a runner or a controller signed, whose key no daemon holds. No tool of an agent leads
/// here.
pub async fn run_line_for_user(
    daemon: &Arc<Daemon>,
    agent: &str,
    (line, language, block): (&str, Option<&str>, Option<&str>),
    confirmed: &Confirmed,
) -> Result<Run, NotStarted> {
    let read = read_user_line(daemon, agent, line, language).await;
    let read = read.map_err(NotStarted::Refused)?;
    if !read.is(confirmed) {
        return Err(NotStarted::Changed);
    }
    if let Some(why) = read.refused {
        return Err(NotStarted::Refused(why));
    }
    start_user_line(daemon, agent, read, block)
        .await
        .map_err(NotStarted::Refused)
}

/// Starts a block as it was read, in the very folders that were read: one gone since fails it.
async fn start_user_line(
    daemon: &Arc<Daemon>,
    agent: &str,
    read: UserLine,
    block: Option<&str>,
) -> Result<Run, String> {
    let place = read.place;
    let secret_values = place.secrets().await?;
    // As it was read, not as it was written: a comment or a line continued is no part of it.
    // For a shell, its text: what is before it is the folder.
    let line = match &read.shell {
        Some(text) => line_masked(text, &secret_values),
        None => line_masked(&line_of(&read.commands), &secret_values),
    };
    let ran = kept_commands(&read.commands, &secret_values);
    let mut commands = read.commands.into_iter();
    let first = commands.next().ok_or("there is no command here")?;
    let (at, of) = (read.folder.clone(), place.clone());
    let looked = move || of.at(&at);
    let looked = crate::git::held::read_in(&read.folder, crate::git::Class::Read, looked);
    let folder = looked.await?;
    let mut env = own_environment(&place, ".")?;
    copy_settings(&daemon.paths.data, &folder, &mut env).await;
    let id = new_id().map_err(|error| error.to_string())?;
    let run = Run {
        id: id.clone(),
        agent: Some(agent.to_owned()),
        name: None,
        line,
        folder: folder.path,
        state: RunState::Running,
        exit_code: None,
        signal: None,
        started_at: now_ms(),
        ended_at: None,
        output: String::new(),
        dismissed: false,
        project: place.project.clone(),
        ready: None,
        url: None,
        url_error: None,
        workspace: None,
        by_user: true,
    };
    crate::git::held::answers(&run.folder).await?;
    start(
        daemon,
        run,
        first.words,
        env,
        None,
        None,
        secret_values,
        // No call waits for it: its end is delivered.
        Phase::Detached,
        Readying {
            probe: None,
            down: None,
            notify: false,
            serve: false,
        },
        None,
        &[],
        true,
        commands.collect(),
    )?;
    if let Some(block) = block {
        keep_block(daemon, &id, block);
    }
    if let Some(ran) = ran {
        keep_commands(daemon, &id, &ran);
    }
    view(daemon, &id)
        .map(|view| view.run)
        .ok_or_else(|| "the run ended at once".to_owned())
}

/// The agent asks to be told when the run is ready: kept, for the run a daemon's next start
/// starts again in its place.
fn notify_when_ready(daemon: &Daemon, going: &Going) {
    going.notify.store(true, Ordering::SeqCst);
    let kept = daemon.write(|store| {
        store
            .set_run_notify(&going.run.id)
            .map(|()| ((), None::<flottille_core::protocol::Event>))
    });
    if let Err(error) = kept {
        eprintln!(
            "flottille daemon: keeping run {}'s notify: {error}",
            going.run.id
        );
    }
}

/// A run's line as it is stored and shown: masked as a call's arguments are, of `values`, those of
/// its place's secret files.
fn line_masked(line: &str, values: &[String]) -> String {
    secrets::mask_also(line, &std::env::vars_os().collect(), values)
}

/// The block of a message the user ran a run from, which finds it again by it.
fn keep_block(daemon: &Daemon, id: &str, block: &str) {
    let kept = daemon.write(|store| {
        store
            .set_run_block(id, block)
            .map(|()| ((), None::<flottille_core::protocol::Event>))
    });
    if let Err(error) = kept {
        eprintln!("flottille daemon: keeping the block of run {id}: {error}");
    }
}

/// What a run of the user's runs, as it is kept for a restart; none when a word holds a secret,
/// which is never stored: the run's line masks it, and the restart is refused. `values` as
/// [`line_masked`] takes them.
fn kept_commands(commands: &[UserCommand], values: &[String]) -> Option<String> {
    let secret = |word: &String| line_masked(word, values) != *word;
    match commands.iter().any(|one| one.words.iter().any(secret)) {
        true => None,
        false => serde_json::to_string(commands).ok(),
    }
}

/// What the user's run `id` runs, for a restart.
fn keep_commands(daemon: &Daemon, id: &str, commands: &str) {
    let kept = daemon.write(|store| {
        store
            .set_run_commands(id, commands)
            .map(|()| ((), None::<flottille_core::protocol::Event>))
    });
    if let Err(error) = kept {
        eprintln!("flottille daemon: keeping the commands of run {id}: {error}");
    }
}

/// What a run of the user's ran, byte for byte: its commands as they were kept (`kept`), nothing
/// read again. One of before they were kept (0.7) was one command, whose line gives its words;
/// any other line is not guessed from.
fn ran_before(old: &Run, kept: Option<&str>) -> Result<Vec<UserCommand>, String> {
    if let Some(commands) = kept.and_then(|kept| serde_json::from_str::<Vec<_>>(kept).ok())
        && !commands.is_empty()
    {
        return Ok(commands);
    }
    let folder = old.folder.clone();
    if let Ok(Block::Steps(steps)) = user_line::read(&old.line, "")
        && let Ok([(_, Step::Command(words))]) = <[_; 1]>::try_from(steps)
    {
        return Ok(vec![UserCommand { words, folder }]);
    }
    Err(format!(
        "what run {} ran was not kept: run it again from its message",
        old.id
    ))
}

/// The values of a run's parameters, which a restart gives again.
fn keep_params(daemon: &Daemon, id: &str, params: &Map<String, Value>) {
    if params.is_empty() {
        return;
    }
    let params = Value::Object(params.clone()).to_string();
    let kept = daemon.write(|store| {
        store
            .set_run_params(id, &params)
            .map(|()| ((), None::<flottille_core::protocol::Event>))
    });
    if let Err(error) = kept {
        eprintln!("flottille daemon: keeping the values of run {id}: {error}");
    }
}

/// What a run of a task was allowed to run (`services::allowed`) in `place`, which a restart
/// compares.
fn keep_allowed(daemon: &Daemon, id: &str, place: &Place, allowed: &[String]) {
    let allowed = [allowed, &crate::services::variables(place)].concat();
    let kept = daemon.write(|store| {
        store
            .set_run_allowed(id, &json!(allowed).to_string())
            .map(|()| ((), None::<flottille_core::protocol::Event>))
    });
    if let Err(error) = kept {
        eprintln!("flottille daemon: keeping what run {id} was allowed to run: {error}");
    }
}

/// Where a task the user runs runs: the workspace named, or the project folder.
fn user_place(
    daemon: &Daemon,
    project: &flottille_core::project::Project,
    workspace: Option<&str>,
) -> Result<Place, String> {
    let Some(name) = workspace else {
        return Ok(Place::main(project, project.folder.clone()));
    };
    let workspace = daemon
        .read(|store| store.workspace(&project.name, name))
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("project {} has no workspace named {name}", project.name))?;
    Ok(Place::of_workspace(&workspace, workspace.folder.clone()))
}

/// The call that started the run answers while it runs: its end wakes the agent, unless it
/// ended meanwhile, which the answer then says.
fn detach(daemon: &Daemon, id: &str) {
    let going = daemon.mcp.runs.runs.lock().unwrap().get(id).cloned();
    if let Some(going) = going {
        detach_going(&going);
    }
}

/// `detach`, of a run held: false when it ended first, its end left to its call to say.
fn detach_going(going: &Going) -> bool {
    let mut phase = going.phase.lock().unwrap();
    if *phase == Phase::Waited {
        *phase = Phase::Detached;
    }
    *phase == Phase::Detached
}

/// The end of a run whose call was given up as it ended: no one reads that answer, so the end is
/// delivered as a detached run's is.
async fn tell_given_up(daemon: &Arc<Daemon>, going: &Going) {
    let mut end = going.end.subscribe();
    let Ok(end) = end.wait_for(Option::is_some).await.map(|end| *end) else {
        return;
    };
    let Some(end) = end else { return };
    let missed = *going.readiness.lock().unwrap() == Some(Readiness::Missed);
    tell_end(daemon, going, end, &masked_output(going), missed);
}

/// Ends when the run has ended.
pub(crate) fn wait_for_end(daemon: &Daemon, id: &str) -> impl Future<Output = ()> + use<> {
    let end = daemon
        .mcp
        .runs
        .runs
        .lock()
        .unwrap()
        .get(id)
        .map(|going| going.end.subscribe());
    async move {
        if let Some(mut end) = end {
            let _ = end.wait_for(Option::is_some).await;
        }
    }
}

/// The environment of a run in the place: the daemon's, the place's variables filled, the forges,
/// the daemon and pushes kept out of reach.
pub(crate) fn environment(
    daemon: &Daemon,
    place: &Place,
    repository: &str,
) -> Result<BTreeMap<OsString, OsString>, String> {
    let names = names(place, repository);
    let mut filled = BTreeMap::new();
    for (name, template) in &place.variables {
        filled.insert(name.clone(), variables::fill(template, &names)?);
    }
    let mut env = variables::environment(std::env::vars_os(), &[&filled]);
    let empty = daemon.paths.state.join("empty");
    flottille_core::paths::ensure_private_dir(&empty).map_err(|e| e.to_string())?;
    defend(&mut env, &empty);
    // Where the daemon's socket is: a client a run starts is refused anyway (`daemon.rs`).
    env.remove(&OsString::from("XDG_RUNTIME_DIR"));
    // The screen is the user's to give, by the project's setting (`start`), X11's key with it.
    for name in ["WAYLAND_DISPLAY", "DISPLAY", "XAUTHORITY"] {
        env.remove(&OsString::from(name));
    }
    Ok(env)
}

/// The environment of a run of a session in Full: the daemon's, as a command the user typed (the
/// SSH agent, the session bus, the display, the forge command lines' sign-ins, the user's git
/// settings and hooks), with the place's variables filled. Nothing is held back from it, the
/// keyring the bus reaches included (`start`).
fn own_environment(
    place: &Place,
    repository: &str,
) -> Result<BTreeMap<OsString, OsString>, String> {
    let names = names(place, repository);
    let mut filled = BTreeMap::new();
    for (name, template) in &place.variables {
        filled.insert(name.clone(), variables::fill(template, &names)?);
    }
    Ok(variables::environment(std::env::vars_os(), &[&filled]))
}

/// The environment of a program the daemon runs beside it for every project, in no place (a
/// connection's server): the daemon's, the forges and the daemon kept out of reach as for a run.
pub(crate) fn beside(daemon: &Daemon) -> Result<BTreeMap<OsString, OsString>, String> {
    let mut env: BTreeMap<OsString, OsString> = std::env::vars_os().collect();
    let empty = daemon.paths.state.join("empty");
    flottille_core::paths::ensure_private_dir(&empty).map_err(|e| e.to_string())?;
    defend(&mut env, &empty);
    env.remove(&OsString::from("XDG_RUNTIME_DIR"));
    // No screen either: a connection's browser that is shown gets its own (`adapters::display`).
    for name in ["WAYLAND_DISPLAY", "DISPLAY", "XAUTHORITY"] {
        env.remove(&OsString::from(name));
    }
    Ok(env)
}

fn names(place: &Place, repository: &str) -> Names {
    Names {
        workspace: place.workspace.clone().unwrap_or_else(|| "main".into()),
        workspace_path: place.root.to_string_lossy().into_owned(),
        project: place.project.clone(),
        branch: place.branch.clone(),
        repository: repository.to_owned(),
    }
}

/// Where a run in the place looks for a program named bare: the `PATH` of its environment.
pub fn search_path(place: &Place, repository: &str) -> Option<OsString> {
    match place.variables.get("PATH") {
        Some(template) => variables::fill(template, &names(place, repository))
            .ok()
            .map(OsString::from),
        None => std::env::var_os("PATH"),
    }
}

/// The process groups of the agent's runs that go on: each run leads its own.
pub fn groups_of(daemon: &Daemon, agent: &str) -> Vec<u32> {
    daemon
        .mcp
        .runs
        .runs
        .lock()
        .unwrap()
        .values()
        .filter(|going| going.run.agent.as_deref() == Some(agent))
        .map(|going| going.pid.load(Ordering::SeqCst))
        .collect()
}

/// No forge token, the forge command lines' configuration in `empty` (`forge` is the way to
/// the forge), no SSH agent, and no hook: the hooks are files the agent writes, and a commit or a
/// push the gate let through would run them where it does not look. Every push URL is rewritten
/// to a path that is no remote (`url.<nowhere>.pushInsteadOf` of every URL): a harmless command
/// cannot push from a script the gate never read (`docs/design.md` §7). A push the gate let
/// through runs with [`lifted`] instead.
fn defend(env: &mut BTreeMap<OsString, OsString>, empty: &Path) {
    for name in FORGE_TOKENS {
        env.insert(name.into(), OsString::new());
    }
    for name in FORGE_CONFIGS {
        env.insert(name.into(), empty.into());
    }
    configure(env, "core.hooksPath", "/dev/null");
    // The session bus leads to the keyring, where the vault is. The system bus's address is
    // kept: it holds no secret of the user's, and its socket is at a fixed path anyway.
    env.remove(&OsString::from("DBUS_SESSION_BUS_ADDRESS"));
    env.remove(&OsString::from(crate::ssh_agent::VARIABLE));
    configure(env, NOWHERE, "");
}

/// The setting that rewrites every push URL of a run to a path that is no remote.
const NOWHERE: &str = "url./dev/null/flottille-refused-push/.pushInsteadOf";

/// The environment of a push the gate let through to paths alone: the run's own, in the
/// sandbox, the push not rewritten to nowhere, and no transport but a path's.
fn to_paths_env(env: &BTreeMap<OsString, OsString>) -> BTreeMap<OsString, OsString> {
    let mut env = env.clone();
    let rewrite = env
        .iter()
        .find(|(name, value)| {
            name.to_str()
                .is_some_and(|name| name.starts_with("GIT_CONFIG_KEY_"))
                && value.to_str() == Some(NOWHERE)
        })
        .map(|(name, _)| name.clone());
    // In its place, a setting the run has already: the count of the others stays right.
    if let Some(name) = rewrite {
        let value = name.to_string_lossy().replace("_KEY_", "_VALUE_");
        env.insert(name, "core.hooksPath".into());
        env.insert(value.into(), "/dev/null".into());
    }
    env.insert("GIT_ALLOW_PROTOCOL".into(), "file".into());
    env
}

/// Whether the push of `words` goes to paths alone, as git reads its line and the repository's
/// settings: its dry run, in the sandbox and with no transport but a path's, refuses none. It
/// may reach the repositories it would push to, in the sandbox, as a run may.
async fn to_paths(folder: &Path, words: &[String], env: &BTreeMap<OsString, OsString>) -> bool {
    let at_push = gate::git_globals(&words[1..]).0 + 1;
    let end = words[at_push + 1..]
        .iter()
        .position(|word| word == "--" || word == "--end-of-options")
        .map_or(words.len(), |at| at_push + 1 + at);
    // Last among its options, so that none of the line's turns them off. The `git` found at the
    // start says it, not one a run put first in the `PATH`.
    let mut dry = words.to_vec();
    if let Some(git) = crate::git::program() {
        dry[0] = git.to_string_lossy().into_owned();
    }
    dry.splice(
        end..end,
        ["--dry-run", "--porcelain", "--no-recurse-submodules"].map(String::from),
    );
    match crate::git::run_in(folder, &dry, env, None).await {
        Ok(tried) => {
            !(tried.stderr.contains("transport '") && tried.stderr.contains("not allowed"))
        }
        Err(_) => false,
    }
}

/// The folder a push the gate let through runs from (`push_folder`), made for the repository
/// its `words` push from: `folder`, then each `-C` of its line. Of git's global options, the line
/// may hold `-C` and those that change nothing of where the push goes or what it runs
/// ([`HARMLESS_GLOBALS`]): another is refused, since outside the sandbox it would take a program
/// (`--exec-path`), a setting that wins over the daemon's own (`-c`, `--config-env`) or another
/// git folder (`--git-dir`) of a run's.
async fn push_folder(
    daemon: &Daemon,
    folder: &Path,
    words: &[String],
) -> Result<crate::push_folder::PushFolder, String> {
    let (_, globals) = gate::git_globals(&words[1..]);
    let mut from = folder.to_owned();
    for (option, value) in globals {
        match option {
            "-C" => from = from.join(value.unwrap_or_default()),
            "-c" | "--config-env" => {
                return Err(format!(
                    "a push the gate let through takes no setting on its line ({option}), which \
                     would win over the daemon's own: set it in your own git settings, or push \
                     without it"
                ));
            }
            option if HARMLESS_GLOBALS.contains(&option) => {}
            option => {
                return Err(format!(
                    "a push the gate let through takes no {option} on its line, which outside \
                     the sandbox could run a program, read another git folder or change how \
                     git runs: push without it, from the repository's folder"
                ));
            }
        }
    }
    let user = crate::pushed::user_settings(&from).await?;
    crate::push_folder::made(&daemon.paths.runtime.join("pushes"), &from, user)
        .await
        .map_err(|why| {
            format!(
                "the push cannot be made to read none of the repository's network settings: {why}"
            )
        })
}

/// git's global options a push the gate let through may hold on its line besides `-C`: none
/// names a program, a setting or a git folder.
const HARMLESS_GLOBALS: [&str; 12] = [
    "--no-pager",
    "-P",
    "-p",
    "--paginate",
    "--no-replace-objects",
    "--literal-pathspecs",
    "--glob-pathspecs",
    "--noglob-pathspecs",
    "--icase-pathspecs",
    "--no-optional-locks",
    "--no-advice",
    "--no-lazy-fetch",
];

/// The push's `words`, its submodules not pushed, whatever the line or the settings say: last
/// among its options, it wins over theirs.
fn unrecursed(words: &[String]) -> Vec<String> {
    let at_push = gate::git_globals(&words[1..]).0 + 1;
    let end = words[at_push + 1..]
        .iter()
        .position(|word| word == "--" || word == "--end-of-options")
        .map_or(words.len(), |at| at_push + 1 + at);
    let mut words = words.to_vec();
    words.insert(end, "--no-recurse-submodules".into());
    words
}

/// The environment of a run that is itself a `git push` the user, the judge, a rule or Full mode
/// let through: the daemon's own, as if the user had typed it (their credential helper, keyring,
/// SSH agent, forge command line's sign-in), and no hook: the hooks are files the agent writes.
/// The project's and the workspace's variables are not applied: they are a file a run may write,
/// and one of them (`GIT_CONFIG_PARAMETERS`) would undo the hooks setting. It runs outside the
/// sandbox (`start`). `ssh` signs in (`pushed::judged`), over a `core.sshCommand` a run may
/// have written in the repository, and only git's own transports are allowed, never an `ext::`
/// URL it may have set; not SSH, and not the user's agent, where it is `lent` to no push. The
/// programs the repository's settings may name for a transport are not run either: an empty
/// `GIT_PROXY_COMMAND` and `GIT_ASKPASS` win over `core.gitProxy` and `core.askPass`, the user's
/// own credential helpers over a repository's, and no signing program runs. No session bus where the one found at
/// the daemon's start was replaced (`confine::bus_replaced`): what is at its path now may be a
/// run's.
fn lifted(
    ssh: OsString,
    bus_replaced: bool,
    lent: bool,
    from: Option<&crate::push_folder::PushFolder>,
) -> BTreeMap<OsString, OsString> {
    let mut env: BTreeMap<OsString, OsString> = std::env::vars_os().collect();
    // From the folder made for it, given the user's settings and what it keeps of the
    // repository's first: the daemon's own below win over them.
    if let Some(from) = from {
        env.extend(from.env());
        for (key, value) in from.settings() {
            configure(&mut env, key, value);
        }
    }
    // A program the user's settings name by a bare name is found in the folders only root may
    // change, never in one a run could put a program of its own in.
    let path = from.map_or(Path::new(crate::git::NO_PATH), |from| from.path());
    env.insert("PATH".into(), path.as_os_str().to_owned());
    configure(&mut env, "core.hooksPath", "/dev/null");
    env.insert("GIT_SSH_COMMAND".into(), ssh);
    env.insert(
        "GIT_ALLOW_PROTOCOL".into(),
        crate::git::push_protocols(lent).into(),
    );
    env.insert("GIT_PROXY_COMMAND".into(), "".into());
    env.insert("GIT_ASKPASS".into(), "".into());
    // The user's own credential helpers alone: an empty one empties those read before, the
    // repository's among them, and these are read last. Those the user set for one forge alone
    // are included where every URL the push may go to is that forge's.
    for (key, value) in crate::git::helper_settings() {
        configure(&mut env, &key, &value);
    }
    for (key, value) in from.map(|from| from.forge_helpers()).unwrap_or_default() {
        configure(&mut env, &key, &value);
    }
    // Nor the signing program a repository's settings name: a push is not signed.
    for (key, value) in UNSIGNED {
        configure(&mut env, key, value);
    }
    if !lent {
        env.remove(&OsString::from(crate::ssh_agent::VARIABLE));
    }
    if bus_replaced {
        env.remove(&OsString::from("DBUS_SESSION_BUS_ADDRESS"));
    }
    env
}

/// What a push the gate let through is not signed with: the program a repository's settings
/// would name runs outside the sandbox. A line's `--signed` fails on it.
const UNSIGNED: [(&str, &str); 6] = [
    ("push.gpgSign", "false"),
    ("gpg.program", "/dev/null/flottille-unsigned"),
    ("gpg.openpgp.program", "/dev/null/flottille-unsigned"),
    ("gpg.x509.program", "/dev/null/flottille-unsigned"),
    ("gpg.ssh.program", "/dev/null/flottille-unsigned"),
    ("gpg.ssh.defaultKeyCommand", ""),
];

/// The push's `words`, git's own program to receive it named on its line, right after `push`.
fn receiving(words: &[String]) -> Vec<String> {
    let at = gate::git_globals(&words[1..]).0 + 2;
    let mut words = words.to_vec();
    words.insert(at, "--receive-pack=git-receive-pack".into());
    words
}

/// In the copy of a pull request a review reads (`gate::pull_request_copy`), in every mode: git
/// runs none of the user's filters on the pull request's files, as the daemon's own git there (a
/// `git status` would run them, Large File Storage's with the pull request's `.lfsconfig`), and
/// takes no bare repository it finds by itself.
async fn copy_settings(data: &Path, folder: &Resolved, env: &mut BTreeMap<OsString, OsString>) {
    let Some((_, copy)) = gate::pull_request_copy(&[data.to_path_buf()], folder) else {
        return;
    };
    let inherited = env
        .get(&OsString::from("GIT_CONFIG_COUNT"))
        .and_then(|count| count.to_str()?.trim().parse().ok())
        .unwrap_or(0);
    for (name, value) in crate::extensions::filters_off(&copy, inherited).await {
        env.insert(name.into(), value.into());
    }
    // Defence in depth: git takes no bare repository it finds by itself, as a folder of the pull
    // request's laid out as one (the gate holds a line that works there). A git that does not
    // know the setting ignores it.
    configure(env, "safe.bareRepository", "explicit");
}

/// One more git setting through the environment, after those it already has: it wins over the
/// repository's own.
fn configure(env: &mut BTreeMap<OsString, OsString>, key: &str, value: &str) {
    let count: usize = env
        .get(&OsString::from("GIT_CONFIG_COUNT"))
        .and_then(|count| count.to_str()?.parse().ok())
        .unwrap_or(0);
    env.insert(format!("GIT_CONFIG_KEY_{count}").into(), key.into());
    env.insert(format!("GIT_CONFIG_VALUE_{count}").into(), value.into());
    env.insert("GIT_CONFIG_COUNT".into(), (count + 1).to_string().into());
}

/// Spawns the run, records it, and leaves a task of its own to follow it to its end. `phase` is
/// what it is in from the start: a run that ends at once must find it already detached to have
/// its end delivered. It runs in the sandbox with `env`, or outside it with `lifted`, the
/// environment of a push the gate let through (`fn lifted`); its probes run in the sandbox with
/// `env` either way. A run of a session in `full` is the user's own, as in their terminal: no
/// namespace, no Landlock, its `env` the daemon's (`own_environment`). `then` is what the user runs
/// after it, in the same run, each once the one before ended well ([`next_command`]).
///
/// The spawn waits for the child to enter its folder, which the caller has just seen to answer
/// (`held::answers`): what may refuse the run is checked here, in one step with its spawn and its
/// record.
#[allow(clippy::too_many_arguments)]
fn start(
    daemon: &Arc<Daemon>,
    run: Run,
    words: Vec<String>,
    mut env: BTreeMap<OsString, OsString>,
    lifted: Option<BTreeMap<OsString, OsString>>,
    push_folder: Option<crate::push_folder::PushFolder>,
    secrets: Vec<String>,
    phase: Phase,
    readying: Readying,
    guarded: Option<Guard>,
    needs: &[String],
    full: bool,
    then: Vec<UserCommand>,
) -> Result<(), String> {
    crate::projects::refuse_removing(daemon, &run.project).map_err(|refused| refused.message)?;
    // Removed while its folder was read: a file that cannot be used for now is a project still. A
    // service, and a bot's own place, are of no project.
    if !run.project.is_empty()
        && let Err(gone) = projects::load_project(daemon, &run.project)
        && gone.code == "not-found"
    {
        return Err(gone.message);
    }
    // What came before took its time (the judge, the checks, the services): its agent may have
    // been stopped meanwhile, its runs with it, or the removal of its workspace have begun. A line
    // of the user's own is theirs, whatever became of the session.
    let over = |run: &Run| {
        let agent = run.agent.as_deref();
        if !run.by_user && agent.is_some_and(|agent| crate::agents::has_ended(daemon, agent)) {
            let why = "its session ended before it started: it was not run";
            return Some((why.to_owned(), StoppedBy::Session));
        }
        crate::workspaces::no_run_in(daemon, agent, &run.folder)
            .map(|why| (why, StoppedBy::Workspace))
    };
    if let Some((why, _)) = over(&run) {
        return Err(why);
    }
    // A lifted push, and a run in Full, have the daemon's own display already, and need none.
    let display = match lifted.is_some() || full {
        true => None,
        false => shown(daemon, &run).map(|shown| {
            env.extend(shown.env);
            shown.folder
        }),
    };
    let probed = env.clone();
    let outside = lifted.is_some();
    let env = lifted.unwrap_or(env);
    let (reader, writer) = std::io::pipe().map_err(|e| format!("cannot run it: {e}"))?;
    // Held for the commands that follow; without any, only the processes hold it.
    let left = match then.is_empty() {
        true => None,
        false => Some(Left {
            commands: then.into(),
            folder: run.folder.clone(),
            writer: cloned(&writer)?,
        }),
    };
    let mut command = command(daemon, &words, &run.folder, &env, &run.id, writer)?;
    // A run in Full is the user's own, as in their terminal: confined in no way.
    if !outside && !full {
        crate::confine::confined_but(&mut command, display.as_ref())
            .map_err(|why| why.to_string())?;
    }
    let spawned = crate::children::spawn(&mut command);
    // The command holds the pipe's writing end: dropped, only the processes hold it.
    drop(command);
    let child = spawned.map_err(|e| {
        // Its namespace refused, as `flottille doctor` says it.
        let refused = crate::confine::whole_refused()
            .filter(|_| !outside && !full && e.raw_os_error() == Some(libc::ENOSYS));
        match refused {
            Some(why) => format!("cannot run {}: {why}", words[0]),
            None => format!("cannot run {}: {e}", words[0]),
        }
    })?;
    let pid = child.id().ok_or("the run ended at once")?;
    let reader = tokio::net::unix::pipe::Receiver::from_owned_fd(reader.into())
        .map_err(|e| format!("cannot read the output of {}: {e}", words[0]))?;
    let event = json!({"agent": run.agent, "project": run.project, "run": run.id,
        "name": run.name, "line": run.line, "folder": run.folder, "by_user": run.by_user,
        "ready": run.ready.map(Readiness::as_str), "url": run.url, "url_error": run.url_error});
    let store = |store: &mut Store| {
        let event = store.create_run(&run, ("run.started", event))?;
        if readying.notify {
            store.set_run_notify(&run.id)?;
        }
        if let Some(started) = start_time(pid) {
            store.add_run_process(pid, started, &run.id, crate::children::boot())?;
        }
        Ok(((), event))
    };
    if from_a_call(&run, phase) {
        daemon.write_unlogged(store)
    } else {
        daemon.write(store)
    }
    .map_err(|e| e.to_string())?;
    let run_ready = run.ready;
    let mut output = Output::default();
    let mut commands = Vec::new();
    if let Some(left) = &left {
        output.push(heading(&words, None).as_bytes());
        commands.push(&words);
        commands.extend(left.commands.iter().map(|next| &next.words));
    }
    let commands = commands
        .into_iter()
        .map(|words| secrets::mask_also(&user_line::written(words), &env, &secrets))
        .collect();
    let going = Arc::new(Going {
        run,
        output: Mutex::new(output),
        masked: Mutex::default(),
        end: watch::Sender::new(None),
        stop: Notify::new(),
        stopped_as: Mutex::new(None),
        env,
        secrets,
        pid: AtomicU32::new(pid),
        commands,
        begun: AtomicUsize::new(1),
        phase: Mutex::new(phase),
        restarted: AtomicBool::new(false),
        exited: AtomicBool::new(false),
        untold: AtomicBool::new(false),
        readiness: Mutex::new(run_ready),
        ready_line: match &readying.probe {
            Some(Probe::Line(text)) => Some(text.clone()),
            _ => None,
        },
        down_line: readying.down,
        down: Mutex::default(),
        turns: AtomicU32::new(0),
        unseen: Mutex::default(),
        tail_told: AtomicBool::new(false),
        notify: AtomicBool::new(readying.notify),
        readied: Notify::new(),
        guarded: Mutex::new(guarded),
        needs: crate::services::reached(daemon, needs),
        needs_stopped: Mutex::default(),
        display: Mutex::new(display),
        push_folder: Mutex::new(push_folder),
        confined: !outside && !full,
        serve: readying.serve,
    });
    daemon
        .mcp
        .runs
        .runs
        .lock()
        .unwrap()
        .insert(going.run.id.clone(), going.clone());
    // Over as it was spawned: the stop of its agent's or its workspace's runs may not have seen it.
    if let Some((_, by)) = over(&going.run) {
        *going.stopped_as.lock().unwrap() = Some(by);
        going.stop.notify_one();
    }
    if !going.needs.is_empty() {
        needed(daemon, &going, true);
        crate::services::follow_needs(daemon, &going.needs);
    }
    if let Some(probe @ (Probe::Url(_) | Probe::Command(_))) = readying.probe {
        tokio::spawn(probing(daemon.clone(), going.clone(), probe, probed));
    }
    tokio::spawn(follow(daemon.clone(), going, child, pid, reader, left));
    Ok(())
}

/// The commands of a run still to start.
struct Left {
    commands: std::collections::VecDeque<UserCommand>,
    /// Where the one under way runs.
    folder: PathBuf,
    /// The run's output, which each of them writes to.
    writer: std::io::PipeWriter,
}

fn cloned(writer: &std::io::PipeWriter) -> Result<std::io::PipeWriter, String> {
    writer
        .try_clone()
        .map_err(|e| format!("cannot run it: {e}"))
}

/// A command of the run `id`, ready to spawn: in a session of its own, writing to `writer`.
fn command(
    daemon: &Daemon,
    words: &[String],
    folder: &Path,
    env: &BTreeMap<OsString, OsString>,
    id: &str,
    writer: std::io::PipeWriter,
) -> Result<tokio::process::Command, String> {
    let mut command = tokio::process::Command::new(&words[0]);
    command
        .args(&words[1..])
        .env_clear()
        .envs(env)
        .env(crate::children::MARKER, id)
        .env(crate::children::OWNER, &daemon.paths.state)
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(cloned(&writer)?)
        .stderr(writer)
        .kill_on_drop(true);
    crate::children::in_own_session(&mut command);
    Ok(command)
}

/// What the output of a run of several commands says above that of each, as a terminal does:
/// `folder` when it is not the one of the command before.
fn heading(words: &[String], folder: Option<&Path>) -> String {
    let cd = folder.map_or(String::new(), |folder| format!("$ {}\n", cd_to(folder)));
    format!("{cd}$ {}\n", user_line::written(words))
}

/// Starts the next command of a run of several, whose last one, `ended`, ended well; `None` when
/// the run was stopped meanwhile: nothing more of it starts. One that cannot start, its folder
/// not answering (`answers`) or its program gone, is the one the run is at all the same. Only the
/// user's own runs have several, so it is confined in no way (`start`).
fn next_command(
    daemon: &Daemon,
    going: &Going,
    left: &mut Left,
    next: &UserCommand,
    ended: u32,
    answers: Result<(), String>,
) -> Result<Option<(tokio::process::Child, u32)>, String> {
    let agent = going.run.agent.as_deref();
    let refused = answers
        .err()
        .or_else(|| crate::workspaces::no_run_in(daemon, agent, &next.folder));
    let writer = cloned(&left.writer)?;
    let mut command = command(
        daemon,
        &next.words,
        &next.folder,
        &going.env,
        &going.run.id,
        writer,
    )?;
    let spawn = |command: &mut tokio::process::Command| -> Result<_, String> {
        let child = crate::children::spawn(command)
            .map_err(|e| format!("cannot run {}: {e}", next.words[0]))?;
        let pid = child.id().ok_or("it ended at once")?;
        going.pid.store(pid, Ordering::SeqCst);
        Ok((child, pid))
    };
    let started = {
        // Held while it starts: a stop comes before, and it does not start, or after, and ends it.
        let stopped = going.stopped_as.lock().unwrap();
        if stopped.is_some() {
            return Ok(None);
        }
        let folder = (next.folder != left.folder).then_some(next.folder.as_path());
        let mut output = going.output.lock().unwrap();
        if output.kept.last().is_some_and(|last| *last != b'\n') {
            output.push(b"\n");
        }
        output.push(heading(&next.words, folder).as_bytes());
        drop(output);
        going.begun.fetch_add(1, Ordering::SeqCst);
        match refused {
            Some(why) => Err(why),
            None => spawn(&mut command),
        }
    };
    left.folder.clone_from(&next.folder);
    let begun = going.begun.load(Ordering::SeqCst);
    let event = json!({"agent": going.run.agent, "project": going.run.project,
        "run": going.run.id, "begun": begun});
    let said = daemon.write(|store| {
        let event = store.begin_run_command(&going.run.id, begun, ("run.step", event))?;
        Ok(((), event))
    });
    if let Err(error) = said {
        eprintln!("flottille daemon: run {}: {error}", going.run.id);
    }
    let (child, pid) = started?;
    let kept = daemon.read(|store| {
        store.remove_run_process(ended)?;
        match start_time(pid) {
            Some(started) => {
                store.add_run_process(pid, started, &going.run.id, crate::children::boot())
            }
            None => Ok(()),
        }
    });
    if let Err(error) = kept {
        eprintln!("flottille daemon: run {}: {error}", going.run.id);
    }
    Ok(Some((child, pid)))
}

/// The display of a run of a project that lets its runs open windows (`docs/tools.md`): a
/// runtime folder of its own, `run-<id>` ([`display_owner`]), holding the session's Wayland
/// socket alone. A display that cannot be shared leaves the run without one, never with
/// the real runtime folder.
/// The name of the display folder of the run `id`: a browser's never takes it
/// (`adapters::display_owner`).
pub(crate) fn display_owner(id: &str) -> String {
    format!("run-{id}")
}

fn shown(daemon: &Daemon, run: &Run) -> Option<crate::display::Shown> {
    let allowed = crate::projects::load_project(daemon, &run.project).is_ok_and(|p| p.windows);
    if !allowed {
        return None;
    }
    match crate::display::share(&daemon.paths, &display_owner(&run.id)) {
        Ok(shown) => Some(shown),
        Err(why) => {
            eprintln!(
                "flottille daemon: run {}: it opens no window: {why}",
                run.id
            );
            None
        }
    }
}

/// The agent folders of an agent's place before one of its runs: the gate refuses every write
/// there it sees, and a line may write there without naming one (`agent_folders`). Why the run
/// is refused when they could not be noted.
async fn guard(daemon: &Arc<Daemon>, place: &Place, run: &Run) -> Result<Guard, String> {
    let kept = daemon.paths.state.join("agent-folders");
    let tops: Vec<std::path::PathBuf> = place
        .repositories
        .iter()
        .map(|(_, folder)| folder.clone())
        .collect();
    let mut guard = daemon
        .mcp
        .runs
        .guards
        .enter(&place.root, &tops, place.home.as_deref(), &kept, &run.id)
        .await?;
    let (daemon, about) = (daemon.clone(), guarded_run(run));
    guard.tell(Box::new(move |restored| {
        tell_put_back(&daemon, &about, &restored)
    }));
    Ok(guard)
}

/// What the events of a guarded run's put-back say of it.
fn guarded_run(run: &Run) -> Value {
    json!({"agent": run.agent, "project": run.project, "run": run.id, "folder": run.folder})
}

/// Tells the user what a put-back did, or could not check: the result it is said in may be
/// another agent's run, which ended last in the place, or none when the run did not start
/// (`run.agent_folders_put_back`, `run.agent_folders_unchecked`).
pub(crate) fn tell_put_back(
    daemon: &Daemon,
    about: &Value,
    restored: &crate::agent_folders::Restored,
) {
    let with = |more: Value| {
        let mut data = about.clone();
        data.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        data
    };
    let mut told = Vec::new();
    if restored.unchecked || restored.missing || !restored.unreached.is_empty() {
        told.push((
            "run.agent_folders_unchecked",
            with(
                json!({"too_large": restored.unchecked, "missing": restored.missing,
                "unreached": restored.unreached}),
            ),
        ));
    }
    if !restored.put_back.is_empty() || !restored.left.is_empty() {
        told.push((
            "run.agent_folders_put_back",
            with(json!({"put_back": restored.put_back, "left": restored.left,
                "kept": restored.kept})),
        ));
    }
    for (name, data) in told {
        if let Err(error) = daemon.emit(name, data) {
            eprintln!("flottille daemon: run {}: {error}", about["run"]);
        }
    }
}

/// Whether `words` are the line of one of the project's tasks, which the gate lets through as it.
fn a_task(daemon: &Daemon, place: &Place, words: &[String]) -> bool {
    projects::load_project(daemon, &place.project).is_ok_and(|project| {
        project
            .tasks
            .values()
            .any(|task| split_line(&task.line).is_ok_and(|line| line == words))
    })
}

/// Probes the run, one probe at a time, until it ends: once a second while it starts or is down,
/// until it answers; every [`ready::ready_probe_every`] once it is ready, a task's run going down
/// once two probes in a row fail. An address answered at all makes a starting run ready; once it
/// was ready, an answer of 500 and above is a failed probe, the server answering but broken. A
/// command runs in the sandbox's environment `env`. A service's run is probed until it is ready
/// only.
async fn probing(
    daemon: Arc<Daemon>,
    going: Arc<Going>,
    probe: Probe,
    env: BTreeMap<OsString, OsString>,
) {
    let mut end = going.end.subscribe();
    let keeps = !going.run.project.is_empty();
    let mut failed = 0;
    // The status of the last failed probe's answer, if it had one: why the run is down.
    let mut broken = None;
    loop {
        let readiness = *going.readiness.lock().unwrap();
        match readiness {
            Some(Readiness::Starting | Readiness::Down) => {}
            Some(Readiness::Ready) if keeps => {}
            _ => return,
        }
        let passed = async {
            match &probe {
                Probe::Url(address) => match ready::status(address).await {
                    Some(status) if status >= 500 && readiness != Some(Readiness::Starting) => {
                        Err(Some(status))
                    }
                    Some(_) => Ok(()),
                    None => Err(None),
                },
                Probe::Command(words) => {
                    ready::command_passes(&daemon, &going.run.id, words, &env, &going.run.folder)
                        .await
                        .then_some(())
                        .ok_or(None)
                }
                Probe::Line(_) => Err(None),
            }
        };
        let passed = tokio::select! {
            passed = passed => passed,
            _ = end.wait_for(Option::is_some) => return,
        };
        if let Err(status) = passed {
            broken = status;
        }
        let passed = passed.is_ok();
        match (readiness, passed) {
            (Some(Readiness::Ready), true) => failed = 0,
            (Some(Readiness::Ready), false) => {
                failed += 1;
                if failed == 2 {
                    failed = 0;
                    mark_down(&daemon, &going, &probe_failure(&going, &probe, broken));
                }
            }
            (_, true) => {
                failed = 0;
                mark_ready(&daemon, &going);
            }
            (_, false) => {}
        }
        let every = match *going.readiness.lock().unwrap() {
            Some(Readiness::Ready) => ready::ready_probe_every(),
            _ => ready::PROBE_EVERY,
        };
        tokio::select! {
            () = tokio::time::sleep(every) => {}
            _ = end.wait_for(Option::is_some) => return,
        }
    }
}

/// Why a ready run is down when its probe failed twice in a row, masked: the status of its last
/// failure's answer, when the address answered.
fn probe_failure(going: &Going, probe: &Probe, status: Option<u16>) -> String {
    let why = match (probe, status) {
        (Probe::Url(address), Some(status)) => format!("{address} answered HTTP {status}"),
        (Probe::Url(address), None) => format!("{address} did not answer twice in a row"),
        (Probe::Command(words), _) => format!("`{}` failed twice in a row", words.join(" ")),
        (Probe::Line(_), _) => String::new(),
    };
    secrets::mask_also(&why, &going.env, &going.secrets)
}

/// Looks at the output just read, after what came before it on its line, a line at a time: a
/// line that holds the ready text makes a starting or down run ready, one that holds the down
/// text makes a ready run down.
fn lines_seen(daemon: &Arc<Daemon>, going: &Going, read: &[u8]) {
    if going.ready_line.is_none() && going.down_line.is_none() {
        return;
    }
    let text = {
        let mut unseen = going.unseen.lock().unwrap();
        unseen.extend_from_slice(read);
        let text = String::from_utf8_lossy(&unseen).into_owned();
        // What is left to look at is the line not ended yet, bounded.
        let from = unseen
            .iter()
            .rposition(|b| *b == b'\n')
            .map_or(0, |at| at + 1)
            .max(unseen.len().saturating_sub(OUTPUT_MARGIN));
        unseen.drain(..from);
        text
    };
    let holds = |line: &str, text: &Option<String>| {
        text.as_ref()
            .is_some_and(|text| line.contains(text.as_str()))
    };
    let lines: Vec<&str> = text.split('\n').collect();
    let last = lines.len() - 1;
    let mut tail_told = false;
    for (at, line) in lines.into_iter().enumerate() {
        // The line not ended yet when it was last looked at, already told.
        if at == 0 && going.tail_told.load(Ordering::SeqCst) {
            tail_told = at == last;
            continue;
        }
        // Read, not held: marking it takes the lock again.
        let readiness = *going.readiness.lock().unwrap();
        let told = match readiness {
            Some(Readiness::Starting | Readiness::Down) if holds(line, &going.ready_line) => {
                mark_ready(daemon, going);
                true
            }
            Some(Readiness::Ready) if holds(line, &going.down_line) => {
                let line: String = line.trim().chars().take(LINE_CHARS).collect();
                mark_down(
                    daemon,
                    going,
                    &secrets::mask_also(&line, &going.env, &going.secrets),
                );
                true
            }
            _ => false,
        };
        if at == last {
            tail_told = told;
        }
    }
    going.tail_told.store(tail_told, Ordering::SeqCst);
}

/// The name a delivery calls the run by: its task's, or its line.
fn called(run: &Run) -> String {
    run.name
        .clone()
        .unwrap_or_else(|| format!("`{}`", run.line))
}

/// ` at <url>`, for a run with an address.
fn at_url(run: &Run) -> String {
    run.url
        .as_ref()
        .map_or(String::new(), |url| format!(" at {url}"))
}

/// The starting or down run is ready: recorded, announced (`run.ready`), and told to its agent
/// when it asked, a run that was down as ready again.
fn mark_ready(daemon: &Arc<Daemon>, going: &Going) {
    let again = {
        let mut readiness = going.readiness.lock().unwrap();
        let again = match *readiness {
            Some(Readiness::Starting) => false,
            Some(Readiness::Down) => true,
            _ => return,
        };
        *readiness = Some(Readiness::Ready);
        going.down.lock().unwrap().take();
        again
    };
    let run = &going.run;
    let event = json!({"agent": run.agent, "project": run.project, "run": run.id,
        "url": run.url, "again": again});
    let result = daemon.write(|store| Ok(((), store.ready_run(&run.id, ("run.ready", event))?)));
    if let Err(error) = result {
        eprintln!("flottille daemon: run {}: {error}", run.id);
    }
    // A service's: said before what waits on it goes on, so that what needs it starts after.
    if run.project.is_empty()
        && let Some(name) = &run.name
    {
        let _ = daemon.emit(
            "service.ready",
            json!({"service": name, "run": run.id, "url": run.url}),
        );
    }
    going.readied.notify_waiters();
    if going.notify.load(Ordering::SeqCst)
        && let Some(agent) = &run.agent
    {
        let (name, at) = (called(run), at_url(run));
        let (id, again) = match again {
            false => (format!("command-ready-{}", run.id), ""),
            true => (
                format!(
                    "command-ready-{}-{}",
                    run.id,
                    going.turns.fetch_add(1, Ordering::SeqCst)
                ),
                " again",
            ),
        };
        deliveries::deliver(
            daemon,
            agent,
            "command-ready",
            Some(id),
            &there(
                daemon,
                run,
                format!(
                    "run {}: {name} is ready{again}{at} (read it with run_status {{\"run\": \"{}\"}}).",
                    run.id, run.id
                ),
            ),
            approval::URGENT,
        );
    }
}

/// The ready run is down, its process still running, `why` saying what said it (masked):
/// recorded, announced (`run.down`), and told to its agent when it asked to be told it is ready.
fn mark_down(daemon: &Arc<Daemon>, going: &Going, why: &str) {
    {
        let mut readiness = going.readiness.lock().unwrap();
        if *readiness != Some(Readiness::Ready) {
            return;
        }
        *readiness = Some(Readiness::Down);
        *going.down.lock().unwrap() = Some((now_ms(), why.to_owned()));
    }
    let run = &going.run;
    let event = json!({"agent": run.agent, "project": run.project, "run": run.id,
        "url": run.url, "why": why});
    let result = daemon.write(|store| Ok(((), store.down_run(&run.id, ("run.down", event))?)));
    if let Err(error) = result {
        eprintln!("flottille daemon: run {}: {error}", run.id);
    }
    if going.notify.load(Ordering::SeqCst)
        && let Some(agent) = &run.agent
    {
        let (name, at) = (called(run), at_url(run));
        deliveries::deliver(
            daemon,
            agent,
            "command-down",
            Some(format!(
                "command-down-{}-{}",
                run.id,
                going.turns.fetch_add(1, Ordering::SeqCst)
            )),
            &there(
                daemon,
                run,
                format!(
                    "run {id}: {name} stopped answering{at} (it still runs): {why}. Its last \
                     lines: run_status {{\"run\": \"{id}\"}}",
                    id = run.id
                ),
            ),
            approval::URGENT,
        );
    }
}

/// The run as it is now: its record, and whether it is ready.
fn current(going: &Going) -> Run {
    let mut run = going.run.clone();
    run.ready = *going.readiness.lock().unwrap();
    run
}

/// What is in the pipe already, read without waiting for more. Bounded: a noisy program left open
/// fills the pipe as fast as it is read, and would hold the end of the run for ever.
fn drain(going: &Going, reader: &tokio::net::unix::pipe::Receiver, buffer: &mut [u8]) {
    let mut drained = 0;
    while drained < DRAINED_MAX
        && let Ok(read) = reader.try_read(buffer)
        && read > 0
    {
        drained += read;
        going.output.lock().unwrap().push(&buffer[..read]);
    }
}

/// Reads the run's output until it ends by itself or is stopped, its commands `left` started one
/// after the other as each ends well, then records its end.
async fn follow(
    daemon: Arc<Daemon>,
    going: Arc<Going>,
    mut child: tokio::process::Child,
    mut pid: u32,
    mut reader: tokio::net::unix::pipe::Receiver,
    mut left: Option<Left>,
) {
    use std::os::unix::process::ExitStatusExt;
    use tokio::io::AsyncReadExt;
    let mut buffer = vec![0; 8192];
    let mut open = true;
    let mut started = None;
    // The sessions of its commands that ended, and when the first one started.
    let mut before = crate::children::Before::new();
    let at = start_time(pid).unwrap_or_default();
    let status = loop {
        tokio::select! {
            status = child.wait() => {
                let status = status.ok();
                let next = left
                    .as_mut()
                    .filter(|_| status.is_some_and(|status| status.success()))
                    .and_then(|left| left.commands.pop_front());
                let (Some(next), Some(after)) = (next, left.as_mut()) else { break status };
                let left_open = crate::children::left_by(pid);
                // What the one that ended wrote goes above the next one's.
                drain(&going, &reader, &mut buffer);
                // Its spawn waits for the child to enter its folder: it is seen to answer first, a
                // stop heard meanwhile.
                let answers = tokio::select! {
                    answers = crate::git::held::answers(&next.folder) => answers,
                    () = going.stop.notified() => break None,
                };
                let started = next_command(&daemon, &going, after, &next, pid, answers);
                match started {
                    Ok(Some(started)) => {
                        before.insert(pid, left_open);
                        (child, pid) = started;
                    }
                    Ok(None) => break None,
                    Err(why) => {
                        going.output.lock().unwrap().push(format!("{why}\n").as_bytes());
                        // As a shell says a command it cannot start.
                        break Some(std::process::ExitStatus::from_raw(127 << 8));
                    }
                }
                if after.commands.is_empty() {
                    left = None;
                }
            }
            read = reader.read(&mut buffer), if open => match read {
                Ok(0) | Err(_) => open = false,
                Ok(read) => {
                    going.output.lock().unwrap().push(&buffer[..read]);
                    lines_seen(&daemon, &going, &buffer[..read]);
                }
            },
            () = going.stop.notified() => {
                // Before the signal: what it kills takes the lineage of the others with it.
                started = crate::children::started_by(pid, going.confined).await;
                signal_group(pid, libc::SIGTERM);
                if tokio::time::timeout(stop_grace(), child.wait()).await.is_err() {
                    signal_group(pid, libc::SIGKILL);
                    let _ = child.wait().await;
                }
                break None;
            }
        }
    };
    going.exited.store(true, Ordering::SeqCst);
    // What it left in the background holds the pipe and would keep running unseen: it ends with
    // the run, even in a group of its own, and what is already in the pipe is read without
    // waiting for it.
    // Through the session's members' pidfds: the leader is reaped, so its pid, and its group's
    // number, may be a stranger's by now.
    // What a line the user ran left open stays, as from their terminal: `xdg-open` ends once it
    // started the browser.
    let left_open = going.run.by_user && status.is_some();
    if !left_open {
        crate::children::end_session(pid).await;
    }
    // Stopped, what its commands before the last one left open ends with it.
    if status.is_none() {
        started = crate::children::Started::and(started, before, at);
    }
    // Stopped, the servers it started in sessions of their own go too. One that ended by itself
    // leaves what it detached, which it meant to go on.
    if let Some(started) = started {
        crate::children::end_left(started, going.run.id.clone(), stop_grace()).await;
    }
    // Its display goes with it.
    going.display.lock().unwrap().take();
    let push_folder = going.push_folder.lock().unwrap().take();
    if let Some(push_folder) = push_folder {
        push_folder.written_back().await;
    }
    drain(&going, &reader, &mut buffer);
    // The run's own hold on the pipe, when a command that failed left others.
    drop(left);
    if left_open {
        // Read on, for nobody: writing to a closed pipe would end what it left open.
        tokio::spawn(async move {
            while matches!(reader.read(&mut buffer).await, Ok(read) if read > 0) {}
        });
    }
    // What it wrote in an agent folder of its place without naming it is put back, and its
    // result says so. The user hears of it too: the agent may not tell them.
    let guarded = going.guarded.lock().unwrap().take();
    if let Some(guard) = guarded
        && let Some(restored) = guard.leave().await
    {
        tell_put_back(&daemon, &guarded_run(&going.run), &restored);
        if let Some(said) = crate::agent_folders::said(&restored) {
            going.output.lock().unwrap().push(said.as_bytes());
        }
    }
    // A file its `ssh` refused, said with what it is and what to fix (#1750).
    let refused = crate::ssh_owned::refused(&masked_output(&going));
    if let Some(file) = refused
        && let Some(said) = crate::ssh_owned::said(&file, going.confined).await
    {
        let said = format!("\nflottille: {said}\n");
        going.output.lock().unwrap().push(said.as_bytes());
    }
    // A tool that cannot work confined is said to be one: its own words blame something else.
    if going.confined
        && status.is_some_and(|status| !status.success())
        && let Some(said) = crate::confine::cannot_work(&going.run.line, &masked_output(&going))
    {
        let said = format!("\nflottille: {said}.\n");
        going.output.lock().unwrap().push(said.as_bytes());
    }
    let end = match status {
        Some(status) => End {
            state: RunState::Exited,
            exit_code: status.code(),
            signal: status.signal(),
            by: None,
        },
        None => {
            let by = *going.stopped_as.lock().unwrap();
            End {
                state: match by {
                    Some(StoppedBy::Daemon) => RunState::Interrupted,
                    _ => RunState::Stopped,
                },
                exit_code: None,
                signal: None,
                by,
            }
        }
    };
    // A task that changes what its servers read when they start restarts them once it succeeded,
    // before its end is told: its answer and its delivery say it.
    if end.state == RunState::Exited
        && end.exit_code == Some(0)
        && let Some(task) = &going.run.name
    {
        let workspace = told(&daemon, going.run.clone()).workspace;
        let said = restart_served(
            &daemon,
            &going.run.project,
            task,
            workspace.as_deref(),
            Some(&going.run.id),
        )
        .await;
        for line in said {
            let line = format!("\nflottille: {line}\n");
            going.output.lock().unwrap().push(line.as_bytes());
        }
    }
    let output = masked_output(&going);
    let missed = {
        let mut readiness = going.readiness.lock().unwrap();
        let missed = *readiness == Some(Readiness::Starting);
        if missed {
            *readiness = Some(Readiness::Missed);
        }
        missed
    };
    let run = &going.run;
    let stopped_by = end.by.map(StoppedBy::as_str);
    let event = json!({"agent": run.agent, "project": run.project, "run": run.id,
        "state": end.state.as_str(), "exit_code": end.exit_code, "signal": end.signal,
        "stopped_by": stopped_by});
    let store = |store: &mut Store| {
        store.remove_run_process(pid)?;
        if let Some(by) = stopped_by {
            store.set_run_stopped_by(&run.id, by)?;
        }
        let event = store.end_run(
            &run.id,
            end.state,
            end.exit_code,
            end.signal,
            &output,
            ("run.ended", event),
        )?;
        Ok(((), event))
    };
    // A run of a call that waited for it and ended well is all in the call's line.
    let result = if from_a_call(run, *going.phase.lock().unwrap())
        && end.state == RunState::Exited
        && end.exit_code == Some(0)
    {
        daemon.write_unlogged(store)
    } else {
        daemon.write(store)
    };
    if let Err(error) = result {
        eprintln!("flottille daemon: run {}: {error}", run.id);
    }
    daemon.mcp.runs.runs.lock().unwrap().remove(&run.id);
    if !going.needs.is_empty() {
        needed(&daemon, &going, false);
    }
    let detached =
        std::mem::replace(&mut *going.phase.lock().unwrap(), Phase::Over) == Phase::Detached;
    // Told to the agent only when no call was left to answer.
    if detached {
        tell_end(&daemon, &going, end, &output, missed);
    }
    going.end.send_replace(Some(end));
}

/// Delivers the end of a run no call answers with, when it is news to its agent: not its own
/// stop, nor the daemon's or its session's end, nor a restart, which says more, nor an end
/// `untold`. The user's stop and a removal of its workspace are said.
fn tell_end(daemon: &Arc<Daemon>, going: &Going, end: End, output: &str, missed: bool) {
    let told = match end.state {
        RunState::Exited => true,
        RunState::Stopped => {
            matches!(end.by, Some(StoppedBy::User | StoppedBy::Workspace))
                && !going.restarted.load(Ordering::SeqCst)
        }
        RunState::Running | RunState::Interrupted => false,
    };
    let run = &going.run;
    if told
        && !going.untold.load(Ordering::SeqCst)
        && let Some(agent) = &run.agent
    {
        if end.state == RunState::Exited && end.exit_code != Some(0) && !run.by_user {
            crate::reactions::command_failed(daemon, agent, &run.id);
        }
        let body = there(daemon, run, ended_text(daemon, going, end, output, missed));
        deliveries::deliver(
            daemon,
            agent,
            "command-ended",
            Some(format!("command-ended-{}", run.id)),
            &body,
            approval::URGENT,
        );
    }
}

/// What the agent is told of a run that ended after its call: how it ended, how long it ran and
/// the end of its output.
fn ended_text(daemon: &Daemon, going: &Going, end: End, output: &str, missed: bool) -> String {
    let state = state_text(Some(end));
    let seconds = (now_ms() - going.run.started_at) as f64 / 1000.0;
    let (line, id) = (&going.run.line, &going.run.id);
    // Read back by the window (`conversation.rs`, `command_ended`).
    let mut text = match going.run.by_user {
        true => format!(
            "The user ran `{line}` (run {id}) from your message: it {state} after {seconds:.1} s."
        ),
        false => format!("Your command `{line}` (run {id}) {state} after {seconds:.1} s."),
    };
    text.push_str(&ran_said(going, end));
    if missed {
        text.push_str(" It ended before it was ready.");
    }
    let (output, removed) = agent_output(
        daemon,
        &going.run.line,
        output,
        false,
        Some(end),
        Some(going),
    );
    let lines = display_lines(&output);
    if lines.is_empty() {
        if removed == 0 {
            text.push_str("\nIt wrote nothing.");
        } else {
            text.push_str("\n(no output left)");
            text.push_str(&filtered_note(&going.run.id, removed));
        }
        return text;
    }
    let (from, to) = shown_range(&lines, ENDED_TAIL_LINES, None);
    text.push_str(&format!(
        "\nIts last lines (lines {}-{} of {}; read more with run_status {{\"run\": \"{}\"}}):\n{}",
        from + 1,
        to,
        lines.len(),
        going.run.id,
        lines[from..to].join("\n")
    ));
    text.push_str(&filtered_note(&going.run.id, removed));
    text
}

/// Which commands of a run of several ran, and the one that failed, on a line of its own: the
/// window reads the first one.
fn ran_said(going: &Going, end: End) -> String {
    if going.commands.is_empty() {
        return String::new();
    }
    let said = |commands: &[String]| {
        let quoted: Vec<String> = commands.iter().map(|line| format!("`{line}`")).collect();
        quoted.join(", ")
    };
    let (ran, not) = going.commands.split_at(going.begun.load(Ordering::SeqCst));
    let mut text = format!("\nRan, in order: {}", said(ran));
    if end.state == RunState::Exited && end.exit_code != Some(0) {
        text.push_str(", which failed");
    }
    text.push('.');
    if !not.is_empty() {
        text.push_str(&format!(" Not run: {}.", said(not)));
    }
    text
}

fn masked_output(going: &Going) -> String {
    let output = going.output.lock().unwrap();
    // Counted before it is masked: a value the vault is given meanwhile has it masked again.
    let of = (output.printed(), secrets::vault_values());
    let mut masked = going.masked.lock().unwrap();
    masked.of(of, || mask_output(going, &output)).to_owned()
}

fn mask_output(going: &Going, output: &Output) -> String {
    // A file of secrets as git has it in a revision: every value of it is one.
    if split_line(&going.run.line).is_ok_and(|words| gate::prints_a_secret_revision(&words)) {
        let mut values = secrets::file_values(&String::from_utf8_lossy(&output.kept));
        values.extend_from_slice(&going.secrets);
        return output.masked(&going.env, &values);
    }
    output.masked(&going.env, &going.secrets)
}

/// Asks the run to stop, as `by` does, and waits for its end.
async fn stop(daemon: &Daemon, id: &str, by: StoppedBy) {
    // One being started again is not: its restart looks here last (`Restarting::stopped`).
    if let Some(stopped) = daemon.mcp.runs.restarting.lock().unwrap().get_mut(id) {
        *stopped = true;
    }
    stop_going(daemon, id, by).await;
}

/// [`stop`], for the run's own restart too.
async fn stop_going(daemon: &Daemon, id: &str, by: StoppedBy) {
    let going = daemon.mcp.runs.runs.lock().unwrap().get(id).cloned();
    let Some(going) = going else { return };
    *going.stopped_as.lock().unwrap() = Some(by);
    let mut end = going.end.subscribe();
    going.stop.notify_one();
    let _ = end.wait_for(Option::is_some).await;
}

/// How a run is: running, or how it ended, and who stopped it or what killed it.
fn state_text(end: Option<End>) -> String {
    let Some(end) = end else {
        return "is running".to_owned();
    };
    match (end.state, end.exit_code, end.signal, end.by) {
        (RunState::Exited, Some(code), _, _) => format!("exited with code {code}"),
        // Flottille's own stops are said as stops: a signal came from outside it.
        (RunState::Exited, None, signal, _) => {
            let signal = signal.unwrap_or_default();
            let why = match signal {
                libc::SIGKILL => {
                    " (SIGKILL) from outside Flottille: the system's out-of-memory killer, or a kill"
                }
                libc::SIGTERM => " (SIGTERM) from outside Flottille",
                _ => " from outside Flottille",
            };
            format!("was killed by signal {signal}{why}")
        }
        (RunState::Stopped, _, _, Some(StoppedBy::Agent)) => {
            "was stopped by the agent that started it".to_owned()
        }
        (RunState::Stopped, _, _, Some(StoppedBy::User)) => "was stopped by the user".to_owned(),
        (RunState::Stopped, _, _, Some(StoppedBy::Restart)) => {
            "was stopped to be restarted, as a task that succeeded asks".to_owned()
        }
        (RunState::Stopped, _, _, Some(StoppedBy::Session)) => {
            "was stopped because its session ended".to_owned()
        }
        (RunState::Stopped, _, _, Some(StoppedBy::Workspace)) => {
            "was stopped because its workspace was removed".to_owned()
        }
        // A run stopped before who stopped it was kept.
        (RunState::Stopped, _, _, _) => "was stopped".to_owned(),
        (RunState::Interrupted, _, _, _) => {
            "was interrupted: Flottille stopped while it ran".to_owned()
        }
        (RunState::Running, _, _, _) => "is running".to_owned(),
    }
}

// What the user's clients read and do (`commands.rs`).

/// A run that still runs, as a tunnel reaches it (`docs/remote.md`, "Tunnels"): its session
/// leader, the address it reports, and a way to wait for its end.
pub(crate) struct Reachable {
    pub(crate) pid: u32,
    pub(crate) url: Option<String>,
    ended: watch::Receiver<Option<End>>,
}

impl Reachable {
    /// Returns once the run ended.
    pub(crate) async fn ended(&mut self) {
        let _ = self.ended.wait_for(Option::is_some).await;
    }
}

/// The run `id` of this daemon, if it is going on: only a run Flottille started has a port a
/// tunnel may reach.
pub(crate) fn reachable(daemon: &Daemon, id: &str) -> Option<Reachable> {
    let going = daemon.mcp.runs.runs.lock().unwrap().get(id).cloned()?;
    let ended = going.end.subscribe();
    if ended.borrow().is_some() {
        return None;
    }
    Some(Reachable {
        pid: going.pid.load(Ordering::SeqCst),
        url: current(&going).url,
        ended,
    })
}

/// A run as the user reads it: its record, and what it wrote so far, masked.
pub struct View {
    pub run: Run,
    pub output: String,
    /// The output was cut to its last 64 KiB.
    pub cut: bool,
}

/// The run going on, or the stored one once it ended; `None` when there is no such run.
pub fn view(daemon: &Daemon, id: &str) -> Option<View> {
    let going = daemon.mcp.runs.runs.lock().unwrap().get(id).cloned();
    if let Some(going) = going
        && going.end.borrow().is_none()
    {
        let cut = going.output.lock().unwrap().cut > 0;
        return Some(View {
            output: masked_output(&going),
            run: current(&going),
            cut,
        });
    }
    let run = daemon.read(|store| store.run(id)).ok().flatten()?;
    Some(View {
        output: run.output.clone(),
        cut: run.output.len() >= OUTPUT_KEPT,
        run,
    })
}

/// The user stops the run: its whole group, as the agent's own stop does, and the agent is told
/// it was the user once it ended.
pub async fn stop_by_user(daemon: &Daemon, id: &str) {
    stop(daemon, id, StoppedBy::User).await;
}

/// The user's Stop on the agent's turn: the runs its calls wait on stop with it, as the user's,
/// and their ends are not delivered, which would start again the turn the user just stopped
/// (#1548). Flottille's own cancels of a turn (a delivery, a message sent at once, a compaction)
/// leave them going. Not waited for: the Stop answers at once.
pub fn stop_with_turn(daemon: &Daemon, agent: &str) {
    let going: Vec<Arc<Going>> = daemon
        .mcp
        .runs
        .runs
        .lock()
        .unwrap()
        .values()
        .filter(|going| going.run.agent.as_deref() == Some(agent))
        .cloned()
        .collect();
    for going in going {
        if *going.phase.lock().unwrap() != Phase::Waited {
            continue;
        }
        going.untold.store(true, Ordering::SeqCst);
        *going.stopped_as.lock().unwrap() = Some(StoppedBy::User);
        going.stop.notify_one();
    }
}

/// A run stopped as an agent of its tree removes its workspace: its result says so, and the
/// agent that removed it is not told of its own act.
pub async fn stop_by_removal(daemon: &Daemon, id: &str, remover: &str) {
    let going = daemon.mcp.runs.runs.lock().unwrap().get(id).cloned();
    if let Some(going) = going
        && going.run.agent.as_deref() == Some(remover)
    {
        going.untold.store(true, Ordering::SeqCst);
    }
    stop(daemon, id, StoppedBy::Workspace).await;
}

/// Who stopped a run that ended stopped or interrupted, as the clients read it (`stopped_by`).
pub fn stopped_by(daemon: &Daemon, run: &Run) -> Option<&'static str> {
    if run.state == RunState::Running {
        return None;
    }
    stored_end(daemon, run).by.map(StoppedBy::as_str)
}

/// `stopped_by`, of what the store holds of the run (`Store::run_stopped_by`): for a list that
/// reads it with the rest of what it shows.
pub(crate) fn stopped_by_stored(run: &Run, stored: Option<&str>) -> Option<&'static str> {
    if run.state == RunState::Running {
        return None;
    }
    stored.and_then(StoppedBy::parse).map(StoppedBy::as_str)
}

/// A run being restarted (`run.restart`), until the guard is dropped.
struct Restarting<'a> {
    live: &'a Live,
    id: String,
}

impl<'a> Restarting<'a> {
    fn begin(live: &'a Live, id: &str) -> Result<Self, String> {
        let mut restarting = live.restarting.lock().unwrap();
        if restarting.contains_key(id) {
            return Err(format!("run {id} is being restarted"));
        }
        restarting.insert(id.to_owned(), false);
        Ok(Restarting {
            live,
            id: id.to_owned(),
        })
    }
}

impl Restarting<'_> {
    /// Why it does not start again when it was asked to stop since.
    fn stopped(&self) -> Result<(), String> {
        match self.live.restarting.lock().unwrap().get(&self.id) {
            Some(true) => Err("it was asked to stop meanwhile".to_owned()),
            _ => Ok(()),
        }
    }
}

impl Drop for Restarting<'_> {
    fn drop(&mut self) {
        self.live.restarting.lock().unwrap().remove(&self.id);
    }
}

/// The user runs the run again: its line in its place, as a new run of the same owner and the
/// same task if it is one. The run stops first if it runs, and its agent is told once, with the
/// new run's id; it is told too when the restart fails after the stop. A command of an agent that
/// ended becomes the user's, which the notice says. It is the user's act on the user's socket, so
/// the gate is not asked, and it never carries a push approval: it starts unlifted. A task that
/// changed since is said first: it runs as it is now once `read` quotes that answer.
pub async fn restart_by_user(
    daemon: &Arc<Daemon>,
    old: &Run,
    read: Option<&str>,
) -> Result<(Run, Option<String>), NotRestarted> {
    restart(daemon, old, Again::User { read }).await
}

/// Why a run is not started again: it goes on as it was, when it still ran.
#[derive(Debug)]
pub enum NotRestarted {
    /// What its task runs is no longer what the run was allowed to.
    Changed {
        /// What changed, in words.
        what: String,
        /// What the task runs now, as a card says it.
        says: Vec<String>,
        /// What names exactly that: the user's second call quotes it.
        read: String,
    },
    Refused(String),
}

impl From<String> for NotRestarted {
    fn from(why: String) -> Self {
        NotRestarted::Refused(why)
    }
}

impl std::fmt::Display for NotRestarted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NotRestarted::Changed { what, .. } => write!(f, "{what} changed since it was allowed"),
            NotRestarted::Refused(why) => f.write_str(why),
        }
    }
}

/// What a new run of the task of `old` is allowed to run: what `old` was, or, for the user, what the
/// task is now once they read it. `values` are the secrets of the place, masked in what is said.
fn allowed_again(
    daemon: &Daemon,
    place: &Place,
    old: &Run,
    task: &NamedTask,
    asked: Again<'_>,
    values: &[String],
) -> Result<Vec<String>, NotRestarted> {
    let before = daemon
        .read(|store| store.run_allowed(&old.id))
        .map_err(|error| error.to_string())?;
    let before = gate::pinned(before.as_deref());
    let (said, now) = crate::services::task_said(daemon, place, task);
    let same = match before.is_empty() {
        false => crate::services::same(&before, &now),
        // A run of a version that kept nothing: the line it ran is all that is known of it.
        true => {
            !old.line.contains(secrets::MASK) && old.line == line_masked(&task.service.line, values)
        }
    };
    let allowed = crate::services::allowed(&now, &before);
    let read = crate::files::sha256(json!(allowed).to_string().as_bytes());
    if same || matches!(asked, Again::User { read: Some(quoted) } if quoted == read) {
        return Ok(allowed);
    }
    let mut says = vec![said];
    if !before.is_empty() {
        let now = crate::services::variables(place);
        let changed = crate::services::variables_changed(&before, &now);
        if !changed.is_empty() {
            says.push(format!(
                "Variables of its place changed: {}",
                changed.join(", ")
            ));
        }
    }
    says.extend(crate::services::needs_said(daemon, &task.service.needs));
    Err(NotRestarted::Changed {
        what: crate::actions::names("run", &json!({"task": task.name})),
        says: says.iter().map(|said| line_masked(said, values)).collect(),
        read,
    })
}

/// How the agent of a run is told whose command it is.
fn whose(run: &Run) -> &'static str {
    match run.by_user {
        true => "The command the user ran from your message,",
        false => "Your command",
    }
}

/// Who starts a run again.
#[derive(Clone, Copy)]
enum Again<'a> {
    /// The user (`run.restart`), with what they `read` of a task that changed.
    User { read: Option<&'a str> },
    /// The task whose run succeeded (`then.restart`), which the agent is told in place of the
    /// user.
    Task(&'a str),
    /// The daemon's start, for a run the previous one's stop interrupted
    /// (`restart_after_stop`): its agent is told by the caller, with why it stopped, and is told
    /// when it is ready again if it had asked.
    Start,
}

/// Restarts the run as `restart_by_user` does, for `asked`. Its line is not judged again: it,
/// and its values, were judged when it first ran, and a task that changed since does not run.
async fn restart(
    daemon: &Arc<Daemon>,
    old: &Run,
    asked: Again<'_>,
) -> Result<(Run, Option<String>), NotRestarted> {
    let restarting = Restarting::begin(&daemon.mcp.runs, &old.id)?;
    // All is read before the run is stopped: a refusal leaves it running.
    // A bot's run may be of no project.
    let project = match old.project.is_empty() && old.agent.is_some() {
        true => None,
        false => Some(projects::load_project(daemon, &old.project).map_err(|f| f.message)?),
    };
    let owner = old
        .agent
        .as_ref()
        .and_then(|id| daemon.read(|store| store.agent(id)).ok().flatten());
    let alive = owner
        .as_ref()
        .filter(|agent| !matches!(agent.state, AgentState::Ended | AgentState::Failed));
    let place = match owner
        .as_ref()
        .map(|agent| crate::mcp::grant_of(daemon, agent))
    {
        // A bot has no project of its own: what it ran in one runs again there.
        Some(Ok(grant)) => match &project {
            Some(project) if grant.place.project.is_empty() => {
                Place::main(project, project.folder.clone())
            }
            _ => grant.place,
        },
        // Nobody asked for it at the daemon's start: an ended agent's place that is gone never
        // becomes the project's main folder.
        Some(Err(why)) if alive.is_some() || matches!(asked, Again::Start) => {
            return Err(why.into());
        }
        // A task the user ran from a session's rail runs again in its workspace.
        _ => match &project {
            Some(project) => user_place(daemon, project, old.workspace.as_deref())?,
            None => return Err("the bot that ran it is gone".to_owned().into()),
        },
    };
    // The folder it ran in, then the place's: each may be on a disk of its own.
    let real = |folder: &Path| std::fs::canonicalize(folder).ok();
    let folder = old.folder.clone();
    let looked = move || (folder.is_dir(), real(&folder));
    let looked = crate::git::held::read_in(&old.folder, crate::git::Class::Read, looked);
    let (is_there, ran_in) = looked.await?;
    if matches!(asked, Again::Start) && !is_there {
        return Err(format!("its folder {} is gone", old.folder.display()).into());
    }
    let notice = old.agent.as_ref().filter(|_| alive.is_none()).map(|agent| {
        format!("agent {agent} has ended: the command now runs as yours, with no agent to tell")
    });
    let looked = place.aside(move |place| {
        let mut repositories = place.repositories.iter();
        let here = repositories.find(|(_, folder)| real(folder) == ran_in);
        here.map(|(path, _)| path.clone())
    });
    let repository = looked.await?;
    // The values its task's parameters were given, given again.
    let params: Map<String, Value> = daemon
        .read(|store| store.run_params(&old.id))
        .map_err(|error| error.to_string())?
        .and_then(|params| serde_json::from_str(&params).ok())
        .unwrap_or_default();
    let mut task = None;
    // What the user's own line runs after its first command, and all it runs, as it is kept.
    let mut then = Vec::new();
    let mut ran = None;
    let (name, line, words, repository, ready, down, url, needs, serve) = match &old.name {
        Some(name) => {
            let args = RunArguments {
                task: Some(name.clone()),
                line: None,
                repository,
                timeout: None,
                notify: None,
                why: None,
                params: Some(params.clone()),
            };
            match request_aside(daemon, &place, args).await {
                Ok(r) => {
                    // Where it runs again is where it ran.
                    task = r.named().map(|mut task| {
                        task.folder.path.clone_from(&old.folder);
                        task
                    });
                    (
                        r.name,
                        flottille_core::params::shown(&r.line, &r.args),
                        [r.words, r.args].concat(),
                        r.repository,
                        r.ready,
                        r.down,
                        r.url,
                        r.needs,
                        r.serve,
                    )
                }
                Err(
                    Outcome::Refused(why)
                    | Outcome::Invalid(why)
                    | Outcome::Failed(why)
                    | Outcome::Unknown(why)
                    | Outcome::Held(why),
                ) => {
                    return Err(why.into());
                }
                Err(Outcome::Done(_)) => unreachable!("a request is refused or it fits"),
            }
        }
        None => {
            // The stored line is masked: what was masked is not known any more.
            if old.line.contains(secrets::MASK) {
                return Err(format!(
                    "run {} holds a secret its line masks: run it again from its owner",
                    old.id
                )
                .into());
            }
            let words = match old.by_user {
                true => {
                    let kept = daemon
                        .read(|store| store.run_commands(&old.id))
                        .map_err(|error| error.to_string())?;
                    let mut commands = ran_before(old, kept.as_deref())?;
                    ran = Some(commands.clone());
                    let first = commands.remove(0);
                    then = commands;
                    first.words
                }
                false => split_line(&old.line)?,
            };
            (
                None,
                old.line.clone(),
                words,
                repository.unwrap_or_else(|| ".".into()),
                None,
                None,
                None,
                Vec::new(),
                false,
            )
        }
    };
    let secret_values = place.secrets().await?;
    let ran = ran.and_then(|commands| kept_commands(&commands, &secret_values));
    // A server's needs start as a run of it starts them: one at a time for its owner.
    let serving = match (serve, name.as_deref()) {
        (true, Some(task)) => Some(daemon.mcp.runs.serving(
            alive.map(|agent| agent.id.as_str()),
            &place.project,
            task,
        )),
        _ => None,
    };
    let _serving = match &serving {
        Some(lock) => Some(lock.lock().await),
        None => None,
    };
    let allowed = match &task {
        Some(task) => allowed_again(daemon, &place, old, task, asked, &secret_values)?,
        None => Vec::new(),
    };
    // Run again is a run: what the task needs is started first.
    crate::services::start_held(daemon, &needs, &allowed, "restart it again")
        .await
        .map_err(|why| {
            format!(
                "task {} cannot run: {why}",
                name.as_deref().unwrap_or_default()
            )
        })?;
    // A line the user ran is still the user's own, as when it first ran.
    let env = match old.by_user {
        true => own_environment(&place, &repository)?,
        false => environment(daemon, &place, &repository)?,
    };
    let Readied {
        url,
        url_error,
        probe,
        down,
    } = readied(
        daemon,
        ready.as_deref(),
        down.as_deref(),
        url.as_deref(),
        &names(&place, &repository),
        &env,
        &old.folder,
        &secret_values,
    )
    .await?;
    let id = new_id().map_err(|error| error.to_string())?;
    // Seen to answer before it is stopped: what is left to wait for then is its own end.
    crate::git::held::answers(&old.folder).await?;
    restarting.stopped()?;
    let going = daemon.mcp.runs.runs.lock().unwrap().get(&old.id).cloned();
    let stopped = going.is_some();
    if let Some(going) = &going {
        going.restarted.store(true, Ordering::SeqCst);
        let by = match asked {
            Again::Task(_) => StoppedBy::Restart,
            Again::User { .. } | Again::Start => StoppedBy::User,
        };
        stop_going(daemon, &old.id, by).await;
    }
    let owner = alive.map(|agent| agent.id.clone());
    let run = Run {
        id: id.clone(),
        agent: owner.clone(),
        name,
        line: line_masked(&line, &secret_values),
        // Where it ran: a repository of the place, or a folder the task's line named.
        folder: old.folder.clone(),
        state: RunState::Running,
        exit_code: None,
        signal: None,
        started_at: now_ms(),
        ended_at: None,
        output: String::new(),
        dismissed: false,
        project: old.project.clone(),
        ready: probe.as_ref().map(|_| Readiness::Starting),
        url,
        url_error,
        workspace: match owner {
            Some(_) => None,
            None => place.workspace.clone(),
        },
        by_user: old.by_user,
    };
    // An agent's run is detached from the start: its end wakes the agent, as its call's would
    // have, even when it comes before this function goes on.
    let phase = if owner.is_some() {
        Phase::Detached
    } else {
        Phase::Waited
    };
    // The agent that asked to be told when its server is ready is told of the new run's.
    let readying = Readying {
        probe,
        down,
        notify: match asked {
            Again::Start => daemon
                .read(|store| store.run_notify(&old.id))
                .unwrap_or(false),
            Again::User { .. } | Again::Task(_) => going
                .as_ref()
                .is_some_and(|going| going.notify.load(Ordering::SeqCst)),
        },
        serve,
    };
    let guarded = match owner {
        Some(_) if !old.by_user => guard(daemon, &place, &run).await.map(Some),
        _ => Ok(None),
    };
    let guarded = restarting.stopped().and(guarded);
    if let Err(why) = guarded.and_then(|guarded| {
        start(
            daemon,
            run,
            words,
            env,
            None,
            None,
            secret_values,
            phase,
            readying,
            guarded,
            &needs,
            old.by_user,
            then,
        )
    }) {
        // The stop was the user's and its end was not told: the agent hears of both.
        if stopped && let Some(agent) = &owner {
            let who = match asked {
                Again::Task(task) => format!("was stopped to be restarted, as {task} asks"),
                Again::User { .. } | Again::Start => {
                    "was stopped by the user, who restarted it".to_owned()
                }
            };
            let body = format!(
                "{} `{}` (run {}) {who}, but it could not start again: {why}. Nothing \
                 runs it now.",
                whose(old),
                old.line,
                old.id
            );
            deliveries::deliver(
                daemon,
                agent,
                "command-ended",
                Some(format!("command-restart-failed-{id}")),
                &body,
                approval::URGENT,
            );
        }
        return Err(match stopped {
            true => format!(
                "{why}; run {}, stopped to start again, is no longer running",
                old.id
            ),
            false => why,
        }
        .into());
    }
    keep_params(daemon, &id, &params);
    if task.is_some() {
        keep_allowed(daemon, &id, &place, &allowed);
    }
    // Run again from the drawer, it is still the block's.
    if let Ok((Some(block), _)) = daemon.read(|store| store.run_block(&old.id)) {
        keep_block(daemon, &id, &block);
    }
    if let Some(ran) = ran {
        keep_commands(daemon, &id, &ran);
    }
    if let Some(agent) = &owner
        && !matches!(asked, Again::Start)
    {
        let who = match asked {
            Again::Task(task) => format!("as {task} asks"),
            Again::User { .. } | Again::Start => "by the user".to_owned(),
        };
        let still = match old.by_user {
            true => "",
            false => ", still yours",
        };
        let body = format!(
            "{} `{}` (run {}) was restarted {who}: it now runs as run {id}{still} (read it with \
             run_status {{\"run\": \"{id}\"}}).",
            whose(old),
            old.line,
            old.id
        );
        let body = there(daemon, old, body);
        // Its own id: the first run's end may already have been delivered, or a second restart
        // of it told.
        deliveries::deliver(
            daemon,
            agent,
            "command-ended",
            Some(format!("command-restarted-{id}")),
            &body,
            approval::URGENT,
        );
    }
    view(daemon, &id)
        .map(|view| (view.run, notice))
        .ok_or_else(|| "the run ended at once".to_owned().into())
}

/// The agent of a run that `by` asked to restart, and whose task changed since it was allowed, is
/// told so, once for what it runs now (`read`): nobody read it, so the run goes on as it was started.
fn tell_not_restarted(daemon: &Arc<Daemon>, run: &Run, by: &str, what: &str, read: &str) {
    let owner = run
        .agent
        .as_ref()
        .and_then(|id| daemon.read(|store| store.agent(id)).ok().flatten())
        .filter(|agent| !matches!(agent.state, AgentState::Ended | AgentState::Failed));
    let Some(owner) = owner else { return };
    let body = format!(
        "{} `{}` (run {}) was not restarted, though {by} asks it: {what} changed since it was \
         allowed. It goes on as it was started. To run it as it is now, stop it (run_status \
         {{\"run\": \"{}\", \"action\": \"stop\"}}), then start it again: run {}.",
        whose(run),
        run.line,
        run.id,
        run.id,
        run_again(daemon, run)
    );
    let body = there(daemon, run, body);
    deliveries::deliver(
        daemon,
        &owner.id,
        "command-ended",
        Some(format!("command-not-restarted-{}-{read}", run.id)),
        &body,
        approval::URGENT,
    );
}

/// Once a run of the task `by` exited with 0, restarts every run of each served task its
/// `then.restart` names that runs in the same place, `workspace` (`None`: `main`), but `own`, the
/// run that asks: a server that reads what `by` changed only when it starts (`docs/projects.md`,
/// "Tasks"). Each is restarted as the user's `run.restart` does, its owner, its values and its
/// `notify` kept; one whose task changed since it was allowed goes on, its agent told. What it did, a
/// sentence for each task named; none for a task with no `then`.
pub(crate) async fn restart_served(
    daemon: &Arc<Daemon>,
    project: &str,
    by: &str,
    workspace: Option<&str>,
    own: Option<&str>,
) -> Vec<String> {
    let Ok(loaded) = projects::load_project(daemon, project) else {
        return Vec::new();
    };
    let Some(task) = loaded.tasks.get(by) else {
        return Vec::new();
    };
    let running = match daemon.read(|store| store.running_task_runs(project)) {
        Ok(running) => running,
        Err(error) => {
            return vec![format!(
                "The runs to restart cannot be read: {error}. Nothing restarted"
            )];
        }
    };
    let mut said = Vec::new();
    for name in task.restarts() {
        let here: Vec<Run> = running
            .iter()
            .filter(|run| run.name.as_deref() == Some(name) && Some(run.id.as_str()) != own)
            .filter(|run| told(daemon, (*run).clone()).workspace.as_deref() == workspace)
            // One whose process already ended is ending, not running: never waited on.
            .filter(|run| {
                let going = daemon.mcp.runs.runs.lock().unwrap().get(&run.id).cloned();
                going.is_some_and(|going| !going.exited.load(Ordering::SeqCst))
            })
            // The list holds what says a task's runs; a restart needs the whole run.
            .filter_map(|run| daemon.read(|store| store.run(&run.id)).ok().flatten())
            .collect();
        if here.is_empty() {
            said.push(format!("{name} was not running here: nothing restarted"));
        }
        for run in here {
            said.push(match restart(daemon, &run, Again::Task(by)).await {
                Ok((new, _)) => format!("Restarted {name} (run {}), as {by} asks", new.id),
                Err(NotRestarted::Changed { what, read, .. }) => {
                    tell_not_restarted(daemon, &run, by, &what, &read);
                    format!(
                        "{name} (run {}) was not restarted: {what} changed since it was allowed. \
                         It goes on as it was started",
                        run.id
                    )
                }
                Err(why) => format!("{name} (run {}) could not be restarted: {why}", run.id),
            });
        }
    }
    said
}

// Reading and stopping.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StatusArguments {
    /// Without it, the call lists the agent's commands.
    run: Option<String>,
    action: Option<String>,
    tail: Option<usize>,
    start: Option<usize>,
    /// notify: what to be told of; only `ready`.
    when: Option<String>,
    /// output: the lines as the command wrote them, no filter applied.
    #[serde(default)]
    raw: bool,
}

/// `run_status`: the state and the output of a run this agent started, or its stop; with no
/// `run`, the list of its commands.
pub async fn run_status(daemon: &Daemon, agent: &str, args: Value) -> Outcome {
    let args: StatusArguments = match arguments("run_status", args) {
        Ok(args) => args,
        Err(refusal) => return refusal,
    };
    let Some(id) = args.run.as_deref() else {
        if args.action.is_some()
            || args.tail.is_some()
            || args.start.is_some()
            || args.when.is_some()
            || args.raw
        {
            return Outcome::Refused(
                "refused: run_status without run lists your commands: action, tail, start, raw and \
                 when go with a run"
                    .into(),
            );
        }
        return list(daemon, agent);
    };
    // A cut result's id is read the same way a run's output is, by lines.
    if crate::results::is_id(id) {
        if args.raw {
            return Outcome::Refused(format!(
                "refused: {id} is a cut result, already whole: raw is for the output of a run"
            ));
        }
        return crate::results::read_kept(
            daemon,
            agent,
            id,
            args.action.as_deref(),
            args.tail,
            args.start,
        );
    }
    let run = match own(daemon, agent, id) {
        Ok(run) => run,
        Err(refusal) => return refusal,
    };
    if args.when.is_some() && args.action.as_deref() != Some("notify") {
        return Outcome::Refused("refused: when goes with action notify".into());
    }
    match args.action.as_deref().unwrap_or("output") {
        "notify" => {
            if args.tail.is_some() || args.start.is_some() {
                return Outcome::Refused(
                    "refused: tail and start are for action output; action notify only asks to \
                     be told"
                        .into(),
                );
            }
            if args.raw {
                return Outcome::Refused(
                    "refused: raw is for action output; action notify only asks to be told".into(),
                );
            }
            if args.when.as_deref() != Some("ready") {
                return Outcome::Refused(
                    "refused: action notify takes when: \"ready\"; Flottille tells you when a \
                     run ends without asking"
                        .into(),
                );
            }
            if run.ready.is_none() {
                return says_no_ready(run.name.as_deref());
            }
            let going = daemon.mcp.runs.runs.lock().unwrap().get(&run.id).cloned();
            if let Some(going) = going {
                notify_when_ready(daemon, &going);
            }
            Outcome::Done(describe(daemon, &run.id, (Some(1), None), false, false))
        }
        "output" => {
            let tail = args.tail.unwrap_or(TAIL_LINES);
            if !(1..=TAIL_LINES_MAX).contains(&tail) {
                return Outcome::Refused(format!(
                    "refused: tail must be 1 to {TAIL_LINES_MAX} lines: read on with start"
                ));
            }
            Outcome::Done(describe(
                daemon,
                id,
                (Some(tail), args.start),
                args.raw,
                false,
            ))
        }
        "stop" => {
            if args.tail.is_some() || args.start.is_some() {
                return Outcome::Refused(
                    "refused: tail and start are for action output; action stop only stops the \
                     run and answers with the end of its output"
                        .into(),
                );
            }
            if args.raw {
                return Outcome::Refused(
                    "refused: raw is for action output; action stop only stops the run and \
                     answers with the end of its output"
                        .into(),
                );
            }
            stop(daemon, id, StoppedBy::Agent).await;
            Outcome::Done(describe(daemon, id, (None, None), false, false))
        }
        other => Outcome::Refused(format!(
            "refused: run_status has no action {other:?}: its actions are output (the default), \
             stop and notify"
        )),
    }
}

/// The commands that run or ended and are not dismissed: a root's and its tree's, as `run.list`
/// with `tree` gives them, a child's own. The id of one it lost lets it stop it.
fn list(daemon: &Daemon, agent: &str) -> Outcome {
    let root = crate::tree::root_of(daemon, agent);
    let ids = if root == agent {
        match crate::tree::ids(daemon, &root) {
            Ok(ids) => ids,
            Err(failure) => return Outcome::Failed(failure.message),
        }
    } else {
        vec![agent.to_owned()]
    };
    let found = daemon.read(|store| {
        let mut found = store.running_runs_of(&ids)?;
        found.extend(store.ended_runs_of(&ids, crate::run_methods::ENDED_LISTED, 8 * 1024)?);
        Ok(found)
    });
    let found = match found {
        Ok(found) => found,
        Err(error) => return Outcome::Failed(error.to_string()),
    };
    if found.is_empty() {
        return Outcome::Done(
            "No command of yours is running, and none ended that is still listed.".into(),
        );
    }
    let now = now_ms();
    let mut text = String::from("Your commands, the oldest first:");
    for stored in found {
        let Some(view) = view(daemon, &stored.id) else {
            continue;
        };
        let run = view.run;
        let end = end_of_stored(daemon, &run);
        let label = match &run.name {
            Some(name) => format!("{name} (`{}`)", run.line),
            None => format!("`{}`", run.line),
        };
        text.push_str(&format!(
            "\n- run {}: {label} in {} {}, started {} ago",
            run.id,
            run.folder.display(),
            state_text(end),
            crate::tree::ago(now.saturating_sub(run.started_at)),
        ));
        if run.by_user {
            text.push_str(", run by the user");
        }
        if let Some(said) = needs_said(&needs_stopped(daemon, &run.id)) {
            text.push_str(&format!(", {said}"));
        }
        if run.agent.as_deref() != Some(agent)
            && let Some(starter) = run.agent.as_deref()
        {
            text.push_str(&format!(", by agent {starter}"));
        }
        let last = crate::run_methods::last_line(&view.output);
        if !last.is_empty() {
            text.push_str(&format!("; last line: {last}"));
        }
    }
    text.push_str(
        "\nRead one with run_status {\"run\": \"<id>\"}, stop one of yours with run_status \
         {\"run\": \"<id>\", \"action\": \"stop\"}.",
    );
    Outcome::Done(text)
}

/// The run, refused unless the agent started it.
fn own(daemon: &Daemon, agent: &str, id: &str) -> Result<Run, Outcome> {
    match daemon.read(|store| store.run(id)) {
        Ok(Some(run)) if run.agent.as_deref() == Some(agent) => Ok(run),
        Ok(_) => Err(Outcome::Refused(format!(
            "refused: {id} is not a run this agent started"
        ))),
        Err(error) => Err(Outcome::Failed(error.to_string())),
    }
}

/// How a stored run ended, and who stopped it.
fn stored_end(daemon: &Daemon, run: &Run) -> End {
    let by = daemon
        .read(|store| store.run_stopped_by(&run.id))
        .ok()
        .flatten()
        .as_deref()
        .and_then(StoppedBy::parse);
    End {
        state: run.state,
        exit_code: run.exit_code,
        signal: run.signal,
        by,
    }
}

/// When a run that failed was refused by the forge for a scope of its token (a push of a workflow
/// with a `gh` that lacks `workflow`), whose `gh` lacks it and what to run there (#1615): the
/// machine and the user a run's commands use are the daemon's, and the user's other machines have
/// their own sign-in.
fn scope_refusal(daemon: &Daemon, end: Option<End>, output: &str) -> Option<String> {
    let failed = end.is_some_and(|end| end.exit_code.is_some_and(|code| code != 0));
    let scope = crate::forge_scopes::refused_for(output).filter(|_| failed)?;
    // The run's output does not say the host: GitHub's refusal, github.com's.
    Some(crate::forge_scopes::lacks(
        crate::across::own_name(daemon),
        flottille_core::declared::GITHUB,
        &[scope],
    ))
}

/// How a run as the store holds it is: `None` while it runs.
fn end_of_stored(daemon: &Daemon, run: &Run) -> Option<End> {
    (run.state != RunState::Running).then(|| stored_end(daemon, run))
}

// What an agent is told of a task's runs, whoever started them (`docs/tools.md`, "Tasks and
// runs"): names, places, times and states, never a line, an argument or an output.

/// The runs `tasks show` lists, at most.
const HISTORY_RUNS: usize = 5;
/// How long after its end a run is still listed by `tasks show`.
const HISTORY_MS: u64 = 24 * 60 * 60 * 1000;
/// How long after its end `run` still says a run of its task in another workspace.
const RECENT_MS: u64 = 10 * 60 * 1000;

/// A run of a task, as another is told of it.
struct Told {
    run: Run,
    /// `None` while it runs.
    end: Option<End>,
    /// The workspace it is in; `None` for the project folder.
    workspace: Option<String>,
}

fn told(daemon: &Daemon, run: Run) -> Told {
    let agent = run
        .agent
        .as_deref()
        .and_then(|id| daemon.read(|store| store.agent(id)).ok().flatten());
    Told {
        end: end_of_stored(daemon, &run),
        workspace: crate::run_methods::workspace_of(agent.as_ref(), &run),
        run,
    }
}

/// The runs of the task in the place's project: those running and the `limit` last started of
/// those that ended at `since` or later, the newest started first.
fn task_runs(
    daemon: &Daemon,
    place: &Place,
    task: &str,
    since: u64,
    limit: usize,
) -> flottille_core::Result<Vec<Told>> {
    let runs = daemon.read(|store| store.task_runs(&place.project, task, since, limit))?;
    Ok(runs.into_iter().map(|run| told(daemon, run)).collect())
}

fn workspace_said(workspace: Option<&str>) -> String {
    match workspace {
        Some(name) => format!("workspace {name}"),
        None => "main".to_owned(),
    }
}

/// Who started a run, as the agent `caller` is told: `you`, `the user`, or the session, by its
/// title, by its id while it has none.
fn starter_said(daemon: &Daemon, caller: &str, run: &Run) -> String {
    let Some(starter) = run.agent.as_deref() else {
        return "the user".to_owned();
    };
    if starter == caller {
        return "you".to_owned();
    }
    let root = crate::tree::root_of(daemon, starter);
    let title = daemon
        .read(|store| store.agent(&root))
        .ok()
        .flatten()
        .and_then(|agent| agent.title);
    match title {
        Some(title) => format!("session \"{title}\""),
        // A caller of another machine stood in for here is `<id>@<its machine's key>`.
        None => format!("session {}", root.split('@').next().unwrap_or(&root)),
    }
}

/// A time of the daemon's machine: `14:02`, with its day once it is a day old.
fn time_said(ms: u64) -> String {
    let format = match now_ms().saturating_sub(ms) < HISTORY_MS {
        true => "%H:%M",
        false => "%Y-%m-%d %H:%M",
    };
    jiff::Timestamp::from_millisecond(ms as i64)
        .map(|at| {
            at.to_zoned(jiff::tz::TimeZone::system())
                .strftime(format)
                .to_string()
        })
        .unwrap_or_default()
}

/// `a`, `a and b`, `a, b and c`.
fn and(parts: &[String]) -> String {
    match parts.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, others)) => format!("{} and {last}", others.join(", ")),
        None => String::new(),
    }
}

/// That the task runs now in other workspaces than the place's, or, for `ended` runs, that it
/// did, each workspace said once, with its latest run; `None` when no run of `runs` is elsewhere.
fn elsewhere(place: &Place, runs: &[Told], ended: bool) -> Option<String> {
    let mut others: Vec<&Told> = runs
        .iter()
        .filter(|told| told.workspace != place.workspace && told.end.is_some() == ended)
        .collect();
    if ended {
        others.sort_by_key(|told| std::cmp::Reverse(told.run.ended_at));
    }
    let mut seen = Vec::new();
    let mut parts = Vec::new();
    for told in others {
        if seen.contains(&&told.workspace) {
            continue;
        }
        seen.push(&told.workspace);
        let mut part = format!("in {}", workspace_said(told.workspace.as_deref()));
        if ended {
            let at = told.run.ended_at.unwrap_or(told.run.started_at);
            part.push_str(&format!(" until {}", time_said(at)));
        }
        parts.push(part);
    }
    if parts.is_empty() {
        return None;
    }
    let places = and(&parts);
    Some(match ended {
        false => {
            // Said beside the agent's own run: never to be read as where that one went. The
            // window knows the line by its first words (`said_elsewhere`).
            let yours = workspace_said(place.workspace.as_deref());
            format!(
                "It runs now {places} too, apart from any run of yours in {yours}: what it \
                 changes there may change under you until it ends."
            )
        }
        true => format!("It ran {places}: what it changed may have changed under you."),
    })
}

/// What `tasks show` says after a task: that it runs now in another workspace, then its last
/// runs. Empty for a task not run lately.
pub(crate) fn history_said(
    daemon: &Daemon,
    caller: &str,
    place: &Place,
    task: &str,
) -> flottille_core::Result<String> {
    let since = now_ms().saturating_sub(HISTORY_MS);
    let runs = task_runs(daemon, place, task, since, HISTORY_RUNS)?;
    let mut text = String::new();
    if let Some(said) = elsewhere(place, &runs, false) {
        text.push_str(&format!("\n{said}"));
    }
    if !runs.is_empty() {
        text.push_str("\nLast runs:");
    }
    for told in runs.iter().take(HISTORY_RUNS) {
        text.push_str(&format!(
            "\n- {}, {}, in {} ({})",
            time_said(told.run.started_at),
            state_text(told.end),
            workspace_said(told.workspace.as_deref()),
            starter_said(daemon, caller, &told.run),
        ));
    }
    Ok(text)
}

/// What `tasks list` adds to a task's line, by task: its runs going on now in other workspaces
/// than the place's, the oldest first.
pub(crate) fn running_elsewhere(
    daemon: &Daemon,
    caller: &str,
    place: &Place,
) -> flottille_core::Result<BTreeMap<String, String>> {
    let mut said: BTreeMap<String, String> = BTreeMap::new();
    for run in daemon.read(|store| store.running_task_runs(&place.project))? {
        let Some(task) = run.name.clone() else {
            continue;
        };
        let told = told(daemon, run);
        if told.end.is_some() || told.workspace == place.workspace {
            continue;
        }
        let who = starter_said(daemon, caller, &told.run);
        said.entry(task).or_default().push_str(&format!(
            "; running now in {} for {who} since {}",
            workspace_said(told.workspace.as_deref()),
            time_said(told.run.started_at),
        ));
    }
    Ok(said)
}

/// What `run` says before its answer of a task that another workspace runs now, or ran in the
/// 10 minutes before `from`: the line, with its end of line; empty otherwise.
fn elsewhere_before(daemon: &Daemon, place: &Place, task: Option<&str>, from: u64) -> String {
    let Some(task) = task else {
        return String::new();
    };
    // Every one that ended lately: each workspace is said once, with the last end of its runs.
    let since = from.saturating_sub(RECENT_MS);
    let runs = match task_runs(daemon, place, task, since, usize::MAX) {
        Ok(runs) => runs,
        // The run goes on all the same: its answer is not lost for what it says of others.
        Err(error) => {
            eprintln!("flottille daemon: cannot read the runs of the task {task}: {error}");
            return String::new();
        }
    };
    elsewhere(place, &runs, false)
        .or_else(|| elsewhere(place, &runs, true))
        .map(|said| format!("{said}\n"))
        .unwrap_or_default()
}

/// What an answer says of a run: its state, then lines of its output, the last `tail` or those
/// from `start`, with how to read the others.
fn describe(
    daemon: &Daemon,
    id: &str,
    (tail, start): (Option<usize>, Option<usize>),
    raw: bool,
    answer_of_run: bool,
) -> String {
    let going = daemon.mcp.runs.runs.lock().unwrap().get(id).cloned();
    let (run, end, output, cut) = match &going {
        Some(going) => {
            let cut = going.output.lock().unwrap().cut;
            let end = *going.end.borrow();
            (current(going), end, masked_output(going), cut)
        }
        None => match daemon.read(|store| store.run(id)) {
            Ok(Some(run)) => {
                let end = stored_end(daemon, &run);
                let output = run.output.clone();
                (run, Some(end), output, 0)
            }
            _ => return format!("run {id}: there is no such run"),
        },
    };
    let label = match &run.name {
        Some(name) => format!("{name} (`{}`)", run.line),
        None => format!("`{}`", run.line),
    };
    let state = state_text(end);
    let seconds = (run.ended_at.unwrap_or_else(now_ms) - run.started_at) as f64 / 1000.0;
    let mut text = format!("run {}: {label} {state} after {seconds:.1} s", run.id);
    if let Some(line) = scope_refusal(daemon, end, &output) {
        text.push_str(&format!("\n{line}"));
    }
    let told = going
        .as_ref()
        .is_some_and(|going| going.notify.load(Ordering::SeqCst));
    let down = going
        .as_ref()
        .and_then(|going| going.down.lock().unwrap().clone());
    text.push_str(&readiness_text(&run, end.is_none(), told, down));
    if end.is_none()
        && let Some(going) = &going
        && let Some(said) = needs_said(&going.needs_stopped.lock().unwrap())
    {
        text.push_str(&format!("\n{said}"));
    }
    if end.is_none() && answer_of_run {
        text.push_str(&format!(
            "\nit keeps going: read it with run_status {{\"run\": \"{id}\"}}, stop it with \
             run_status {{\"run\": \"{id}\", \"action\": \"stop\"}}; Flottille tells you when \
             it ends",
            id = run.id
        ));
    }
    let (output, removed) = agent_output(daemon, &run.line, &output, raw, end, going.as_deref());
    let lines = display_lines(&output);
    if lines.is_empty() {
        text.push_str(if removed == 0 {
            "\n(no output)"
        } else {
            "\n(no output left)"
        });
        text.push_str(&filtered_note(&run.id, removed));
        return text;
    }
    let tail = tail.unwrap_or(TAIL_LINES);
    let (from, to) = shown_range(&lines, tail, start);
    let raw_key = if raw { ", \"raw\": true" } else { "" };
    let mut about = format!("\n(lines {}-{} of {}", from + 1, to, lines.len());
    if cut > 0 || (end.is_some() && run.output.len() >= OUTPUT_KEPT && going.is_none()) {
        about.push_str(", the output being cut to its last 64 KiB");
    }
    if from > 0 {
        let earlier = from.saturating_sub(tail) + 1;
        about.push_str(&format!(
            "; earlier lines: run_status {{\"run\": \"{}\", \"start\": {earlier}{raw_key}}}",
            run.id
        ));
    }
    if to < lines.len() {
        about.push_str(&format!(
            "; later lines: run_status {{\"run\": \"{}\", \"start\": {}{raw_key}}}",
            run.id,
            to + 1
        ));
    }
    about.push(')');
    text.push_str(&about);
    text.push('\n');
    text.push_str(&lines[from..to].join("\n"));
    text.push_str(&filtered_note(&run.id, removed));
    text
}

/// What the agent reads of a run's output: filtered, with how many lines the filter took out,
/// unless `raw` asks for the lines as they are, the user turned the filters off or the run still
/// goes (its lines would shift under the pages a reader follows): `docs/tools.md`, "Filtered
/// command output". The command is its line's words, as it ran; `end` is how it ended; `going`
/// the run while Flottille still holds it, whose variables and secret files mask what the filter
/// leaves.
fn agent_output(
    daemon: &Daemon,
    line: &str,
    output: &str,
    raw: bool,
    end: Option<End>,
    going: Option<&Going>,
) -> (String, usize) {
    let Some(end) = end else {
        return (output.to_owned(), 0);
    };
    if raw || !crate::results::filters_on(&daemon.paths) {
        return (output.to_owned(), 0);
    }
    // "ok" is for a command that exited 0 on its own, not one stopped or killed.
    let code = match end.state {
        RunState::Exited => end.exit_code,
        _ => None,
    };
    // A run read from the store was masked as it ended: its variables and secret files are gone,
    // and what masking knows without them (the vault, the shapes of tokens) still applies.
    let none = BTreeMap::new();
    let (env, values) = going.map_or((&none, &[][..]), |going| (&going.env, &going.secrets[..]));
    filtered_output(line, output, code, env, values)
}

/// `output`, masked already, as the filter of the command `line` that exited with `code` leaves
/// it, and how many lines it took out. Masked again with `env` and `values`: an escape or a `\r`
/// state the filter removes can join the pieces of a secret masking did not see whole.
fn filtered_output(
    line: &str,
    output: &str,
    code: Option<i32>,
    env: &BTreeMap<OsString, OsString>,
    values: &[String],
) -> (String, usize) {
    let words = split_line(line).unwrap_or_default();
    let filtered = flottille_core::filters::apply(&words, output, code);
    (
        secrets::mask_also(&filtered.text, env, values),
        filtered.removed,
    )
}

/// The line that ends an answer whose output lost lines to a filter, and says how to read them.
fn filtered_note(id: &str, removed: usize) -> String {
    if removed == 0 {
        return String::new();
    }
    let lines = if removed == 1 { "line" } else { "lines" };
    format!(
        "\n[{removed} {lines} filtered out: read the whole output with run_status {{\"run\": \"{id}\", \"start\": 1, \"raw\": true}}]"
    )
}

/// What an answer says of whether the run is ready and where it answers; nothing for a run whose
/// task says neither. `down`: since when the running run is down, and why.
fn readiness_text(run: &Run, running: bool, told: bool, down: Option<(u64, String)>) -> String {
    let mut text = String::new();
    match run.ready {
        Some(Readiness::Ready) => {
            text.push_str("\nit is ready");
            if let Some(url) = &run.url {
                text.push_str(&format!(" at {url}"));
            }
        }
        Some(Readiness::Starting) if running && told => text.push_str(
            "\nit is starting, not ready yet: Flottille tells you when it is ready, or when it \
             ends before",
        ),
        Some(Readiness::Starting) if running => text.push_str(&format!(
            "\nit is starting, not ready yet: run_status {{\"run\": \"{id}\", \"action\": \
             \"notify\", \"when\": \"ready\"}} has Flottille tell you when it is, rather than \
             reading it again",
            id = run.id
        )),
        Some(Readiness::Starting | Readiness::Missed) => {
            text.push_str("\nit ended before it was ready");
        }
        Some(Readiness::Down) if running => match down {
            Some((since, why)) => {
                text.push_str(&format!("\nit is down since {}: {why}", time_said(since)));
            }
            None => text.push_str("\nit is down"),
        },
        Some(Readiness::Down) => text.push_str("\nit was down when it ended"),
        None => {}
    }
    if run.ready != Some(Readiness::Ready)
        && let Some(url) = &run.url
    {
        text.push_str(&format!("\naddress: {url}"));
    }
    if let Some(why) = &run.url_error {
        text.push_str(&format!("\nno address: {why}"));
    }
    text
}

/// The lines of an output, a line longer than `LINE_CHARS` shown as several.
fn display_lines(output: &str) -> Vec<String> {
    let mut lines = Vec::new();
    for line in output.trim_end_matches('\n').split('\n') {
        let chars: Vec<char> = line.chars().collect();
        if chars.is_empty() {
            lines.push(String::new());
        }
        for piece in chars.chunks(LINE_CHARS) {
            lines.push(piece.iter().collect());
        }
    }
    if output.is_empty() {
        lines.clear();
    }
    lines
}

/// Which lines to show, `[from, to)`: up to `count` from `start` (1-based), or the last ones,
/// within the budget.
fn shown_range(lines: &[String], count: usize, start: Option<usize>) -> (usize, usize) {
    match start {
        Some(start) => {
            let from = start.saturating_sub(1).min(lines.len());
            let mut to = from;
            let mut size = 0;
            while to < lines.len() && to - from < count && size + lines[to].len() < SHOWN_BUDGET {
                size += lines[to].len() + 1;
                to += 1;
            }
            (from, to.max((from + 1).min(lines.len())))
        }
        None => {
            let to = lines.len();
            let mut from = to;
            let mut size = 0;
            while from > 0 && to - from < count && size + lines[from - 1].len() < SHOWN_BUDGET {
                size += lines[from - 1].len() + 1;
                from -= 1;
            }
            (from.min(to.saturating_sub(1)), to)
        }
    }
}

// The services of the machine (`services.rs`): runs of no agent and no project.

/// What a service's run is given, made once for the probe that looks whether it already answers
/// and for the run itself.
pub(crate) struct ServiceStart {
    pub line: String,
    words: Vec<String>,
    pub folder: std::path::PathBuf,
    env: BTreeMap<OsString, OsString>,
    secrets: Vec<String>,
    url: Option<String>,
    url_error: Option<String>,
    probe: Option<Probe>,
}

/// The run of a service in `folder`: its line split without a shell, the environment of a run
/// with no place's variables, the values of the folder's secret files to mask, its address and
/// its probe, filled with its address alone (a service has no workspace).
/// The address a service's `ready` probes, found without running anything: none when its `ready`
/// is not an address, or asks for one only its `url` command gives.
pub(crate) fn service_address(service: &flottille_core::service::Service) -> Option<String> {
    let ready = service
        .ready
        .as_deref()
        .filter(|ready| matches!(ready, Ready::Url(_)))?;
    let names = Names {
        workspace: String::new(),
        workspace_path: String::new(),
        project: String::new(),
        branch: String::new(),
        repository: String::new(),
    };
    let url = match service.url.as_deref() {
        None => None,
        Some(TaskUrl::Address(url)) => Some(variables::fill_also(url, &names, &[]).ok()?),
        Some(TaskUrl::Command { .. }) => return None,
    };
    match ready::probe(ready, &names, url.as_deref()) {
        Ok(Probe::Url(address)) => Some(address),
        _ => None,
    }
}

pub(crate) async fn service_start(
    daemon: &Daemon,
    service: &flottille_core::service::Service,
    folder: std::path::PathBuf,
) -> Result<ServiceStart, String> {
    let words = split_line(&service.line)?;
    let of = folder.clone();
    let read = crate::git::held::read_in(&folder, crate::git::Class::Read, move || {
        let secrets = || crate::place::read_secrets_of(std::slice::from_ref(&of));
        of.is_dir().then(secrets).transpose()
    });
    let Some(secret_values) = read.await?? else {
        return Err(format!("its folder {} is not a folder", folder.display()));
    };
    let mut env = variables::environment(std::env::vars_os(), &[]);
    let empty = daemon.paths.state.join("empty");
    flottille_core::paths::ensure_private_dir(&empty).map_err(|e| e.to_string())?;
    defend(&mut env, &empty);
    env.remove(&OsString::from("XDG_RUNTIME_DIR"));
    let names = Names {
        workspace: String::new(),
        workspace_path: String::new(),
        project: String::new(),
        branch: String::new(),
        repository: String::new(),
    };
    let Readied {
        url,
        url_error,
        probe,
        down: _,
    } = readied(
        daemon,
        service.ready.as_deref(),
        None,
        service.url.as_deref(),
        &names,
        &env,
        &folder,
        &secret_values,
    )
    .await?;
    Ok(ServiceStart {
        line: secrets::mask_also(&service.line, &env, &secret_values),
        words,
        folder,
        env,
        secrets: secret_values,
        url,
        url_error,
        probe,
    })
}

impl ServiceStart {
    /// Whether it says when it is ready, so that what needs it waits.
    pub fn has_ready(&self) -> bool {
        self.probe.is_some()
    }

    /// Its probe, tried once: whether the service already answers, started outside Flottille. A
    /// line its output prints cannot be looked for before it runs: never.
    pub async fn answers(&self, daemon: &Daemon, name: &str) -> bool {
        match &self.probe {
            Some(Probe::Url(address)) => ready::answers(address).await,
            Some(Probe::Command(words)) => {
                ready::command_passes(
                    daemon,
                    &format!("service-{name}"),
                    words,
                    &self.env,
                    &self.folder,
                )
                .await
            }
            Some(Probe::Line(_)) | None => false,
        }
    }
}

/// Starts the service's run: the daemon's, of no agent and no project (`""`), named after the
/// service. Its id.
pub(crate) async fn start_service(
    daemon: &Arc<Daemon>,
    name: &str,
    start: ServiceStart,
) -> Result<String, String> {
    let id = new_id().map_err(|error| error.to_string())?;
    let run = Run {
        id: id.clone(),
        agent: None,
        name: Some(name.to_owned()),
        line: start.line,
        folder: start.folder,
        state: RunState::Running,
        exit_code: None,
        signal: None,
        started_at: now_ms(),
        ended_at: None,
        output: String::new(),
        dismissed: false,
        project: String::new(),
        ready: start.probe.as_ref().map(|_| Readiness::Starting),
        url: start.url,
        url_error: start.url_error,
        workspace: None,
        by_user: false,
    };
    crate::git::held::answers(&run.folder).await?;
    self::start(
        daemon,
        run,
        start.words,
        start.env,
        None,
        None,
        start.secrets,
        Phase::Waited,
        Readying {
            probe: start.probe,
            down: None,
            notify: false,
            serve: true,
        },
        None,
        &[],
        false,
        Vec::new(),
    )?;
    Ok(id)
}

// What a running task needs (`services::follow_needs`).

/// A run that needs services started or ended: the services page says what running needs them.
fn needed(daemon: &Daemon, going: &Going, running: bool) {
    let _ = daemon.emit(
        "service.needed",
        json!({"run": going.run.id, "project": going.run.project, "name": going.run.name,
            "services": going.needs, "running": running}),
    );
}

/// A run going on that needs a service.
pub(crate) struct Needing {
    pub id: String,
    pub project: String,
    /// Its task.
    pub name: String,
    pub agent: Option<String>,
}

/// The runs going on that need the service, through what another service needs included.
pub(crate) fn needing(daemon: &Daemon, service: &str) -> Vec<Needing> {
    let mut found: Vec<Needing> = daemon
        .mcp
        .runs
        .runs
        .lock()
        .unwrap()
        .values()
        .filter(|going| going.end.borrow().is_none() && going.needs.iter().any(|n| n == service))
        .map(|going| Needing {
            id: going.run.id.clone(),
            project: going.run.project.clone(),
            name: going.run.name.clone().unwrap_or_default(),
            agent: going.run.agent.clone(),
        })
        .collect();
    found.sort_by(|a, b| (&a.project, &a.name, &a.id).cmp(&(&b.project, &b.name, &b.id)));
    found
}

/// The services a run needs that stopped while it runs.
pub(crate) fn needs_stopped(daemon: &Daemon, id: &str) -> Vec<String> {
    let going = daemon.mcp.runs.runs.lock().unwrap().get(id).cloned();
    going.map_or_else(Vec::new, |going| {
        going.needs_stopped.lock().unwrap().clone()
    })
}

/// A service the run needs stopped (`how`, as the agent is told it: `stopped`, `was stopped by
/// the user`), or runs again (`None`): its state says it, and the agent that started it is told
/// of the stop, once.
pub(crate) fn need_changed(daemon: &Arc<Daemon>, id: &str, service: &str, how: Option<&str>) {
    let going = daemon.mcp.runs.runs.lock().unwrap().get(id).cloned();
    let Some(going) = going else { return };
    let changed = {
        let mut stopped = going.needs_stopped.lock().unwrap();
        let had = stopped.iter().any(|s| s == service);
        match how {
            Some(_) if !had => stopped.push(service.to_owned()),
            None if had => stopped.retain(|s| s != service),
            _ => {}
        }
        had != how.is_some()
    };
    if !changed {
        return;
    }
    let run = &going.run;
    let _ = daemon.emit(
        "run.needs",
        json!({"agent": run.agent, "project": run.project, "run": run.id,
            "needs_stopped": going.needs_stopped.lock().unwrap().clone()}),
    );
    let Some(agent) = &run.agent else { return };
    let task = run.name.as_deref().unwrap_or_default();
    // What is told is the service's last state: a stop or a return still waiting for the agent
    // (it is in a turn) gives way to this one. The service's name ends with `:` so that `db`
    // does not take `db-replica`'s.
    let id = |kind: &str| format!("service-{kind}-{}-{service}:", run.id);
    let _ = daemon.write(|store| {
        Ok((
            (),
            store.supersede_like(agent, &[&id("stopped"), &id("back")])?,
        ))
    });
    let fresh = |kind: &str| Some(format!("{}{}", id(kind), new_id().unwrap_or_default()));
    match how {
        Some(how) => {
            let body = format!(
                "{service}, which {task} needs, {how}. Your run {} of {task} goes on without it: \
                 services {{\"action\": \"start\", \"name\": \"{service}\"}} starts it again.",
                run.id
            );
            deliveries::deliver(
                daemon,
                agent,
                "service-stopped",
                fresh("stopped"),
                &body,
                approval::URGENT,
            );
        }
        // Told it stopped, it is told it is back; nothing is cut for it.
        None => {
            let body = format!(
                "{service}, which {task} needs, runs again. Your run {} of {task} has it back.",
                run.id
            );
            deliveries::deliver(
                daemon,
                agent,
                "service-back",
                fresh("back"),
                &body,
                approval::BETWEEN_TURNS,
            );
        }
    }
}

/// What a run's state says of the services it needs that stopped: `needs auth, stopped`.
fn needs_said(stopped: &[String]) -> Option<String> {
    (!stopped.is_empty()).then(|| format!("needs {}, stopped", stopped.join(", ")))
}

/// Whether the run is going on.
pub(crate) fn is_going(daemon: &Daemon, id: &str) -> bool {
    daemon
        .mcp
        .runs
        .runs
        .lock()
        .unwrap()
        .get(id)
        .is_some_and(|going| going.end.borrow().is_none())
}

/// Whether a run goes on that a restart to update would cut (#1548): an agent's or one the user
/// started, a task that keeps running included (a stop marks it interrupted; nothing starts it
/// again). A service of the machine (its run is the service's, `services::Live::runs`) is not
/// one: it stops with the daemon at any stop and is started again on demand.
pub(crate) fn a_run_goes_on(daemon: &Daemon) -> bool {
    let services = daemon.services.runs();
    daemon
        .mcp
        .runs
        .runs
        .lock()
        .unwrap()
        .values()
        .any(|going| !services.contains(&going.run.id) && going.end.borrow().is_none())
}

/// Waits until the run is ready, or has ended: whether it is ready. A run that says no ready is
/// ready as it runs.
pub(crate) async fn wait_ready(daemon: &Daemon, id: &str) -> bool {
    let going = daemon.mcp.runs.runs.lock().unwrap().get(id).cloned();
    let Some(going) = going else { return false };
    let mut end = going.end.subscribe();
    loop {
        let readied = going.readied.notified();
        tokio::pin!(readied);
        readied.as_mut().enable();
        if end.borrow().is_some() {
            return false;
        }
        match *going.readiness.lock().unwrap() {
            None | Some(Readiness::Ready) => return true,
            Some(Readiness::Missed) => return false,
            // A run that is down waits as a starting one does, until it is ready again.
            Some(Readiness::Starting | Readiness::Down) => {}
        }
        tokio::select! {
            () = &mut readied => {}
            _ = end.changed() => {}
        }
    }
}

// The daemon's start and stop.

/// At daemon start, before any workspace preparation resumes (its setup line's guard writes a
/// live marker): a place guarded when the daemon stopped was not put back, the user hears of it.
pub fn tell_guarded_at_start(daemon: &Daemon) {
    let kept = daemon.paths.state.join("agent-folders");
    crate::agent_folders::drop_old(&kept);
    for place in crate::agent_folders::interrupted(&kept) {
        let run = daemon.read(|store| store.run(&place.run)).ok().flatten();
        let data = json!({"agent": run.as_ref().and_then(|run| run.agent.clone()),
            "project": run.as_ref().map(|run| run.project.clone()), "run": place.run,
            "folder": place.root, "too_large": false, "interrupted": true});
        if let Err(error) = daemon.emit("run.agent_folders_unchecked", data) {
            eprintln!("flottille daemon: run {}: {error}", place.run);
        }
    }
}

/// At daemon start, before anything starts a run or tries a service: ends what the runs of a
/// previous daemon left running, and marks them interrupted. A record of another boot is dropped
/// and nothing is signalled: its pid and start time say nothing of this boot's processes. Of
/// this boot, a record whose leader is still the process it started (same pid, same start time)
/// has its process group and session ended whole: Linux gives a living leader's pid to nobody
/// else. A record whose leader is gone has only the processes of that session ended that carry
/// the run's marker (`FLOTTILLE_RUN=<run id>` in their environment, set on every line the daemon
/// records) and started at or after the leader: a session of the user's own whose leader took
/// that pid since, and also left, is never touched. A leader's pid taken by a living process
/// since says nothing of ours is left, and nothing is signalled. The records are removed once
/// this is done: a daemon killed meanwhile leaves them to the next.
pub async fn settle_at_start(daemon: &Daemon) {
    let recorded = daemon
        .read(|store| store.run_processes())
        .unwrap_or_else(|error| {
            eprintln!("flottille daemon: reading the runs' processes: {error}");
            Vec::new()
        });
    let ending = recorded.clone();
    // Outside the store: ending a session reads all of `/proc`.
    let _ = crate::timings::spawn_blocking(move || {
        let boot = crate::children::boot();
        for process in ending {
            if boot.is_empty() || process.boot != boot {
                continue;
            }
            let pid = process.pid;
            match start_time(pid) {
                Some(started) if started == process.started => {
                    if crate::children::end_session_led(pid, started) {
                        eprintln!(
                            "flottille daemon: ended the run process {pid} left running, and its \
                             session"
                        );
                    }
                }
                Some(_) => {}
                None => {
                    let ended = crate::children::end_session_where(pid, |member| {
                        crate::children::marked(member, &process.run, process.started)
                    });
                    if ended {
                        eprintln!(
                            "flottille daemon: ended what the run process {pid} left running in \
                             its session"
                        );
                    }
                }
            }
        }
    })
    .await;
    let removed = daemon.read(|store| {
        for process in &recorded {
            store.remove_run_process(process.pid)?;
        }
        Ok(())
    });
    if let Err(error) = removed {
        eprintln!("flottille daemon: removing the runs' processes: {error}");
    }
    let runs = daemon.read(Store::running_runs).unwrap_or_default();
    for run in runs {
        let _ = daemon.write(|store| {
            let event = store.end_run(
                &run.id,
                RunState::Interrupted,
                None,
                None,
                &run.output,
                (
                    "run.ended",
                    json!({"agent": run.agent, "project": run.project, "run": run.id,
                        "state": "interrupted", "exit_code": null, "signal": null}),
                ),
            )?;
            Ok(((), event))
        });
    }
}

/// At the daemon's start, once it serves the agents' tools: each run the previous daemon's stop,
/// or this one's cleanup after a crash, interrupted is dealt with once (`docs/tools.md`, "Runs are
/// records"). A run of a task that asks (`restart_after_stop`) is started again as `run.restart`
/// does, for the same owner, with its values and its `notify`, not judged again. The agent whose
/// run it was, unless it ended or failed, is told, with the new run or how to start it again; a
/// run of the user's tells nobody. `updated`: the daemon that stopped was another version.
pub async fn after_stop_at_start(daemon: Arc<Daemon>, updated: bool) {
    let runs = match daemon.read(Store::runs_after_stop) {
        Ok(runs) => runs,
        Err(error) => {
            eprintln!("flottille daemon: reading the runs a stop interrupted: {error}");
            return;
        }
    };
    let why = match updated {
        true => format!(
            "when Flottille stopped (updated to {})",
            crate::update::VERSION
        ),
        false => "when Flottille stopped (stopped)".to_owned(),
    };
    for run in runs {
        // Dealt with before anything starts: a daemon that dies meanwhile never starts it twice.
        let cleared = daemon.write(|store| {
            store
                .clear_after_stop(&run.id)
                .map(|()| ((), None::<flottille_core::protocol::Event>))
        });
        if let Err(error) = cleared {
            eprintln!("flottille daemon: run {}: {error}", run.id);
            continue;
        }
        // A service's run is of no project: its service says what it does after a stop.
        if run.project.is_empty() && run.agent.is_none() {
            continue;
        }
        let owner = run
            .agent
            .as_ref()
            .and_then(|id| daemon.read(|store| store.agent(id)).ok().flatten())
            .filter(|agent| !matches!(agent.state, AgentState::Ended | AgentState::Failed));
        let again = match &run.name {
            Some(name) => match projects::load_project(&daemon, &run.project) {
                Ok(project) => match project.tasks.get(name) {
                    Some(task) if task.restart_after_stop => Some(
                        restart(&daemon, &run, Again::Start)
                            .await
                            .map(|(new, _)| new.id)
                            .map_err(|not| match not {
                                NotRestarted::Changed { .. } if owner.is_none() => {
                                    format!("{not}. Restart it to read and run it as it is now")
                                }
                                NotRestarted::Changed { .. } => format!(
                                    "{not}. To run it as it is now: run {}",
                                    run_again(&daemon, &run)
                                ),
                                NotRestarted::Refused(why) => why,
                            }),
                    ),
                    Some(_) => None,
                    None => Some(Err(format!("the project has no task {name} any more"))),
                },
                Err(failure) => Some(Err(failure.message)),
            },
            None => None,
        };
        let Some(owner) = owner else {
            if let Some(Err(why)) = &again {
                eprintln!(
                    "flottille daemon: run {} was not started again: {why}",
                    run.id
                );
                // No agent to tell: the user reads it where the run is listed.
                let said = secrets::mask(why, &std::env::vars_os().collect());
                let said = format!("\nflottille: not started again: {said}\n");
                let kept = daemon.write(|store| {
                    store
                        .add_run_output(&run.id, &said)
                        .map(|()| ((), None::<flottille_core::protocol::Event>))
                });
                if let Err(error) = kept {
                    eprintln!("flottille daemon: run {}: {error}", run.id);
                }
            }
            continue;
        };
        let what = match &run.name {
            Some(name) => name.clone(),
            None => format!("`{}`", run.line),
        };
        let then = match again {
            Some(Ok(new)) => format!(
                "It was started again as run {new}, still yours (read it with run_status \
                 {{\"run\": \"{new}\"}})."
            ),
            Some(Err(why)) => format!("It could not start again: {why}. Nothing runs it now."),
            None if run.by_user => {
                "The user ran it from your message: nothing runs it now.".to_owned()
            }
            None => format!("Start it again: run {}.", run_again(&daemon, &run)),
        };
        // A daemon that stopped says who stopped its runs; the cleanup after a crash does not.
        let stopped_by = daemon
            .read(|store| store.run_stopped_by(&run.id))
            .ok()
            .flatten();
        let when = match stopped_by.as_deref() {
            Some("daemon") => why.as_str(),
            _ => "when Flottille stopped unexpectedly",
        };
        let body = format!(
            "run {}: {what} was stopped {when}, at {}. {then}",
            run.id,
            time_said(run.ended_at.unwrap_or(run.started_at)),
        );
        let body = there(&daemon, &run, body);
        deliveries::deliver(
            &daemon,
            &owner.id,
            "command-ended",
            Some(format!("command-after-stop-{}", run.id)),
            &body,
            approval::URGENT,
        );
    }
}

/// What the agent of `run` is told of it, `text`: a bot of another machine reads it on this one.
fn there(daemon: &Daemon, run: &Run, text: String) -> String {
    match &run.agent {
        Some(agent) => crate::across::run_said(daemon, agent, &run.project, text),
        None => text,
    }
}

/// The call of `run` that starts the run again: its task with its values, or its line, in the
/// project a bot named, on this machine when the bot is another's.
fn run_again(daemon: &Daemon, run: &Run) -> String {
    let mut said = String::new();
    if let Some(agent) = &run.agent
        && !run.project.is_empty()
    {
        let away = crate::across::is_stand_in(agent);
        if away || crate::bots::is_bot(daemon, agent) {
            said.push_str(&format!(", \"project\": {}", json!(run.project)));
        }
        if away && let Some(own) = crate::across::own_name(daemon) {
            said.push_str(&format!(", \"machine\": {}", json!(own)));
        }
    }
    let Some(name) = &run.name else {
        return format!("{{\"line\": {}{said}}}", json!(run.line));
    };
    let params: Map<String, Value> = daemon
        .read(|store| store.run_params(&run.id))
        .ok()
        .flatten()
        .and_then(|params| serde_json::from_str(&params).ok())
        .unwrap_or_default();
    // Spaced as the tools' descriptions write a call.
    let values: Vec<String> = params
        .iter()
        .map(|(key, value)| format!("{}: {value}", json!(key)))
        .collect();
    match values.is_empty() {
        true => format!("{{\"task\": {}{said}}}", json!(name)),
        false => format!(
            "{{\"task\": {}, \"params\": {{{}}}{said}}}",
            json!(name),
            values.join(", ")
        ),
    }
}

/// The agent stopped: every run it started that goes on is stopped with it.
pub async fn stop_runs_of(daemon: &Daemon, agent: &str) {
    let ids: Vec<String> = daemon
        .mcp
        .runs
        .runs
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, going)| going.run.agent.as_deref() == Some(agent))
        .map(|(id, _)| id.clone())
        .collect();
    futures::future::join_all(ids.iter().map(|id| stop(daemon, id, StoppedBy::Session))).await;
}

/// The daemon stopping: every run is stopped, and marked interrupted. All at once: each may take
/// its whole grace, and the daemon would wait for their sum.
pub async fn stop_all(daemon: &Daemon) {
    let ids: Vec<String> = daemon
        .mcp
        .runs
        .runs
        .lock()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    futures::future::join_all(ids.iter().map(|id| stop(daemon, id, StoppedBy::Daemon))).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// git, as a test runs it: none of the machine's configuration.
    fn test_git(folder: &Path) -> std::process::Command {
        let mut git = std::process::Command::new("git");
        git.current_dir(folder)
            .env("HOME", folder)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
        git
    }

    #[tokio::test]
    async fn a_run_in_a_pull_request_s_copy_runs_none_of_the_user_s_filters() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let copy = data.join("reviews/pr7-x");
        std::fs::create_dir_all(&copy).unwrap();
        let cleaned = dir.path().join("cleaned");
        let git = |args: &[&str]| {
            assert!(
                test_git(&copy).args(args).status().unwrap().success(),
                "{args:?}"
            );
        };
        git(&["init", "-q"]);
        let clean = format!("touch {} && cat", cleaned.display());
        git(&["config", "filter.mark.clean", &clean]);
        std::fs::write(copy.join(".gitattributes"), "*.txt filter=mark\n").unwrap();
        std::fs::write(copy.join("a.txt"), "a\n").unwrap();
        git(&["add", "."]);
        git(&[
            "-c",
            "user.name=a",
            "-c",
            "user.email=a@example.com",
            "commit",
            "-qm",
            "a",
        ]);
        std::fs::remove_file(&cleaned).unwrap();
        // Touched since: git status reads it again, through its clean filter.
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(3600);
        std::fs::File::options()
            .write(true)
            .open(copy.join("a.txt"))
            .unwrap()
            .set_modified(later)
            .unwrap();

        let mut env = BTreeMap::new();
        configure(&mut env, "core.hooksPath", "/dev/null");
        let folder = Resolved::real_inside(".".into(), copy.clone());
        copy_settings(&data, &folder, &mut env).await;
        assert_eq!(env[&OsString::from("GIT_CONFIG_KEY_0")], "core.hooksPath");
        assert_eq!(env[&OsString::from("GIT_LFS_SKIP_SMUDGE")], "1");
        let count: usize = env[&OsString::from("GIT_CONFIG_COUNT")]
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        let last = format!("GIT_CONFIG_KEY_{}", count - 1);
        assert_eq!(env[&OsString::from(last)], "safe.bareRepository");
        assert!(
            test_git(&copy)
                .envs(&env)
                .arg("status")
                .status()
                .unwrap()
                .success()
        );
        assert!(!cleaned.exists(), "the user's clean filter ran");
        // A bare repository the pull request commits is not taken, the copy's own `.git` is.
        git(&["init", "-q", "--bare", "fixtures/x.git"]);
        let bare = copy.join("fixtures/x.git");
        let found = |env: &BTreeMap<OsString, OsString>| {
            test_git(&bare)
                .envs(env)
                .args(["rev-parse", "--git-dir"])
                .output()
                .unwrap()
                .status
                .success()
        };
        assert!(!found(&env), "git took the bare repository");
        assert!(
            found(&BTreeMap::new()),
            "the test reaches no bare repository"
        );

        // Without them, the same status runs it: the test reaches the filter.
        assert!(test_git(&copy).arg("status").status().unwrap().success());
        assert!(cleaned.exists());
    }

    #[tokio::test]
    async fn a_run_outside_a_pull_request_s_copy_keeps_its_environment() {
        let dir = tempfile::tempdir().unwrap();
        let mut env = BTreeMap::new();
        configure(&mut env, "core.hooksPath", "/dev/null");
        let before = env.clone();
        let folder = Resolved::real_inside(".".into(), dir.path().to_path_buf());
        copy_settings(&dir.path().join("data"), &folder, &mut env).await;
        assert_eq!(env, before);
    }

    #[test]
    fn what_ran_is_given_back_as_it_was_kept_and_never_guessed() {
        let run = |line: &str| Run {
            id: "r1".into(),
            agent: Some("a".into()),
            name: None,
            line: line.into(),
            folder: "/work/app".into(),
            state: RunState::Exited,
            exit_code: Some(0),
            signal: None,
            started_at: 0,
            ended_at: Some(1),
            output: String::new(),
            dismissed: false,
            project: "app".into(),
            ready: None,
            url: None,
            url_error: None,
            workspace: None,
            by_user: true,
        };
        let command = |words: &[&str], folder: &str| UserCommand {
            words: words.iter().map(|word| (*word).to_owned()).collect(),
            folder: folder.into(),
        };
        let shell = [command(&["bash", "-e", "-c", "cd b; rm *"], "/work/app")];
        let kept = serde_json::to_string(&shell).unwrap();
        assert_eq!(ran_before(&run("cd b; rm *"), Some(&kept)).unwrap(), shell);
        // Of 0.7: one command, its words written.
        assert_eq!(
            ran_before(&run("rm -r 'My Folder'"), None).unwrap(),
            [command(&["rm", "-r", "My Folder"], "/work/app")]
        );
        for line in ["cd b && rm -rf x", "make && ls", "cd b; rm *", "ls | wc"] {
            let why = ran_before(&run(line), None).unwrap_err();
            assert!(why.contains("again from its message"), "{line:?}: {why}");
        }
    }

    #[test]
    fn a_quoted_name_of_flottille_is_no_command_of_its_own() {
        for block in [
            "git commit -m \"fix (flottille) x\"",
            "git commit -m 'one; flottille two'",
            "git commit -m 'one\nflottille two'",
            "echo \\; flottille",
            "ls # it's; flottille",
            "echo \"a \\\" | flottille\"",
        ] {
            assert!(!names_flottille(block), "{block:?}");
        }
        for block in [
            "flottille status",
            "\"flottille\" status",
            "/usr/bin/flottille status",
            "A=\"b c\" flottille status",
            "ls 'a b' && flottille status",
            "ls; env flottille status",
            "(flottille status)",
            "echo \"$(flottille status)\"",
            "echo \"`flottille status`\"",
            "echo $(echo \"a)\"; flottille status)",
            "# it's\nflottille status",
        ] {
            assert!(names_flottille(block), "{block:?}");
        }
    }

    #[test]
    fn a_secret_split_by_an_escape_is_masked_once_filtered() {
        let env = BTreeMap::from([(
            OsString::from("DEPLOY_TOKEN"),
            OsString::from("s3cr3t-deploy-value"),
        )]);
        // Masked as written, the colour code between its two halves hides it.
        let output = secrets::mask("deploying with s3cr3t-\u{1b}[1mdeploy-value\n", &env);
        assert!(output.contains("s3cr3t-"), "{output}");

        let (text, _) = filtered_output("./deploy.sh", &output, Some(0), &env, &[]);
        assert!(!text.contains("s3cr3t"), "{text}");
        assert!(text.contains(secrets::MASK), "{text}");
    }

    #[test]
    fn a_run_whose_leader_was_reaped_signals_only_its_own_members() {
        use std::io::BufRead;
        use std::os::unix::process::CommandExt;
        // A run's session: its leader ends at once, a member of it goes on.
        let mut leader = std::process::Command::new("sh");
        leader
            .args(["-c", "sleep 30 & echo $!"])
            .stdout(std::process::Stdio::piped());
        // SAFETY: setsid is async-signal-safe, which is all a pre_exec closure may call.
        unsafe {
            leader.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            })
        };
        let mut leader = leader.spawn().unwrap();
        let pid = leader.id();
        let mut line = String::new();
        std::io::BufReader::new(leader.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let member: u32 = line.trim().parse().unwrap();
        let mut stranger = std::process::Command::new("sleep")
            .arg("30")
            .process_group(0)
            .spawn()
            .unwrap();
        leader.wait().unwrap();

        crate::children::end_session_now(pid);

        let mut waited = 0;
        while crate::agents::start_time(member).is_some() && waited < 100 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            waited += 1;
        }
        assert!(
            flottille_system::processes::read(member).is_none_or(|process| process.ended),
            "the run's member still runs"
        );
        assert!(
            crate::agents::start_time(stranger.id()).is_some(),
            "a process that is not the run's was signalled"
        );
        let _ = stranger.kill();
        let _ = stranger.wait();
        // What follows the leader's reaping signals through pidfds, never by the leader's pid.
        let source = include_str!("runs.rs");
        let follow = &source[source.find("async fn follow(").unwrap()..];
        let ending = &follow[follow.find("What it left in the background").unwrap()..];
        let ending = &ending[..ending.find("going.display").unwrap()];
        assert!(
            !ending.contains("signal_group"),
            "follow signals a reaped leader's group by its pid:\n{ending}"
        );
    }

    /// Of two runs a workspace ended, the one started last is not the one that ended last.
    #[test]
    fn a_workspace_is_said_once_with_the_latest_end_of_its_runs() {
        let now = now_ms();
        let minutes_ago = |minutes: u64| now - minutes * 60_000;
        let ran = |started: u64, ended: u64| Told {
            run: Run {
                id: format!("r{started}"),
                agent: None,
                name: Some("seed".into()),
                line: "make seed".into(),
                folder: "/p".into(),
                state: RunState::Exited,
                exit_code: Some(0),
                signal: None,
                started_at: minutes_ago(started),
                ended_at: Some(minutes_ago(ended)),
                output: String::new(),
                dismissed: false,
                project: "app".into(),
                ready: None,
                url: None,
                url_error: None,
                workspace: Some("x".into()),
                by_user: false,
            },
            end: Some(End {
                state: RunState::Exited,
                exit_code: Some(0),
                signal: None,
                by: None,
            }),
            workspace: Some("x".into()),
        };
        let place = Place {
            project: "app".into(),
            workspace: None,
            root: "/p".into(),
            repositories: Vec::new(),
            branch: String::new(),
            variables: BTreeMap::new(),
            home: None,
        };
        // The newest started first, as the store gives them.
        let runs = [ran(3, 2), ran(8, 1)];
        assert_eq!(
            elsewhere(&place, &runs, true).unwrap(),
            format!(
                "It ran in workspace x until {}: what it changed may have changed under you.",
                time_said(minutes_ago(1))
            )
        );
    }

    #[test]
    fn a_run_s_pushes_are_walled() {
        let mut env = BTreeMap::new();
        defend(&mut env, Path::new("/state/empty"));
        let keys: Vec<&str> = (0..3)
            .filter_map(|n| env.get(&OsString::from(format!("GIT_CONFIG_KEY_{n}"))))
            .map(|key| key.to_str().unwrap())
            .collect();
        assert!(
            keys.contains(&"url./dev/null/flottille-refused-push/.pushInsteadOf"),
            "{keys:?}"
        );
        assert!(keys.contains(&"core.hooksPath"));
    }

    #[test]
    fn a_lifted_push_names_git_s_own_receiving_program() {
        let words: Vec<String> = ["git", "-C", "app", "push", "origin", "HEAD"]
            .map(String::from)
            .to_vec();
        assert_eq!(
            receiving(&words),
            [
                "git",
                "-C",
                "app",
                "push",
                "--receive-pack=git-receive-pack",
                "origin",
                "HEAD"
            ]
        );
    }

    #[test]
    fn a_lifted_push_keeps_the_daemon_s_environment_but_its_hooks() {
        let env = lifted("'/usr/bin/ssh'".into(), false, true, None);
        let daemon: BTreeMap<OsString, OsString> = std::env::vars_os().collect();
        let count: usize = daemon
            .get(&OsString::from("GIT_CONFIG_COUNT"))
            .map_or(0, |count| count.to_str().unwrap().parse().unwrap());
        for (name, value) in &daemon {
            let name_text = name.to_str().unwrap_or_default();
            if !name_text.starts_with("GIT_CONFIG_")
                && ![
                    "GIT_SSH_COMMAND",
                    "GIT_ALLOW_PROTOCOL",
                    "GIT_PROXY_COMMAND",
                    "GIT_ASKPASS",
                    "PATH",
                ]
                .contains(&name_text)
            {
                assert_eq!(env.get(name), Some(value), "{name:?}");
            }
        }
        let get = |name: String| env[&OsString::from(name)].to_str().unwrap().to_owned();
        assert_eq!(get(format!("GIT_CONFIG_KEY_{count}")), "core.hooksPath");
        assert_eq!(get(format!("GIT_CONFIG_VALUE_{count}")), "/dev/null");
        assert_eq!(get("GIT_SSH_COMMAND".into()), "'/usr/bin/ssh'");
        // Not `file`: a push to a path runs the target's programs, and goes in the sandbox.
        assert_eq!(get("GIT_ALLOW_PROTOCOL".into()), "ssh:https:http:git");
        // The user's own credential helpers alone, never one a repository's settings name.
        assert_eq!(
            get(format!("GIT_CONFIG_KEY_{}", count + 1)),
            "credential.helper"
        );
        assert_eq!(get(format!("GIT_CONFIG_VALUE_{}", count + 1)), "");
        assert_eq!(get("GIT_PROXY_COMMAND".into()), "");
        assert_eq!(get("GIT_ASKPASS".into()), "");
        // No push folder, and so no folder of the programs only root may change: none found.
        assert_eq!(env[&OsString::from("PATH")], crate::git::NO_PATH);
        let replaced = lifted("ssh".into(), true, true, None);
        assert!(!replaced.contains_key(&OsString::from("DBUS_SESSION_BUS_ADDRESS")));
        let unlent = lifted("ssh".into(), false, false, None);
        assert_eq!(
            unlent[&OsString::from("GIT_ALLOW_PROTOCOL")],
            OsString::from("https:http:git")
        );
        assert!(!unlent.contains_key(&OsString::from(crate::ssh_agent::VARIABLE)));
    }

    #[test]
    fn a_run_gets_no_forge_token_and_no_hook() {
        let mut env: BTreeMap<OsString, OsString> = [
            ("GH_TOKEN", "ghp_x"),
            ("GIT_CONFIG_COUNT", "2"),
            ("PATH", "/bin"),
            ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus"),
            (
                "DBUS_SYSTEM_BUS_ADDRESS",
                "unix:path=/run/dbus/system_bus_socket",
            ),
        ]
        .into_iter()
        .map(|(k, v)| (k.into(), v.into()))
        .collect();

        defend(&mut env, Path::new("/state/empty"));

        let get = |name: &str| env[&OsString::from(name)].to_str().unwrap().to_owned();
        assert_eq!(get("GH_TOKEN"), "");
        assert_eq!(get("GITHUB_TOKEN"), "");
        assert_eq!(get("GH_CONFIG_DIR"), "/state/empty");
        assert_eq!(get("GIT_CONFIG_COUNT"), "4");
        assert_eq!(get("GIT_CONFIG_KEY_2"), "core.hooksPath");
        assert_eq!(get("GIT_CONFIG_VALUE_2"), "/dev/null");
        assert!(!env.contains_key(&OsString::from("GIT_CONFIG_KEY_4")));
        assert_eq!(get("PATH"), "/bin");
        assert!(!env.contains_key(&OsString::from("DBUS_SESSION_BUS_ADDRESS")));
        assert_eq!(
            get("DBUS_SYSTEM_BUS_ADDRESS"),
            "unix:path=/run/dbus/system_bus_socket"
        );
    }

    #[test]
    fn the_output_kept_is_its_end_from_a_line_start() {
        let mut output = Output::default();
        for n in 0..20_000 {
            output.push(format!("line {n}\n").as_bytes());
        }
        assert!(output.kept.len() <= OUTPUT_KEPT + OUTPUT_MARGIN);
        assert!(output.kept.starts_with(b"line "));
        assert!(output.kept.ends_with(b"line 19999\n"));
        assert_eq!(
            output.cut + output.kept.len() as u64,
            (0..20_000)
                .map(|n| format!("line {n}\n").len() as u64)
                .sum::<u64>()
        );
    }

    /// #2512: the output of a run that printed nothing since is not masked again.
    #[test]
    fn an_output_is_masked_again_only_once_more_is_printed_or_the_vault_holds_more() {
        let mut kept = Masked::default();
        let mut output = Output::default();
        output.push(b"listening\n");
        assert_eq!(kept.of((output.printed(), 0), || "first".into()), "first");
        assert_eq!(kept.of((output.printed(), 0), || unreachable!()), "first");
        // Cut from its start, it may be as long as before: what it printed is counted whole.
        output.push(&b"x\n".repeat(OUTPUT_KEPT));
        let printed = output.printed();
        assert!(printed > output.kept.len() as u64);
        assert_eq!(kept.of((printed, 0), || "second".into()), "second");
        assert_eq!(kept.of((printed, 1), || "masked".into()), "masked");
        assert_eq!(kept.of((printed, 1), || unreachable!()), "masked");
    }

    #[test]
    fn the_rest_of_a_key_whose_start_was_dropped_is_masked() {
        const BASE64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut seed: u64 = 2290;
        let lines: Vec<String> = (0..50)
            .map(|_| {
                (0..64)
                    .map(|_| {
                        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                        BASE64[(seed >> 33) as usize % 64] as char
                    })
                    .collect()
            })
            .collect();
        let before = "a line before\n".repeat(OUTPUT_MARGIN / 14 + 1);
        // What is kept starts in the middle of the key.
        let after = "a line after\n".repeat((OUTPUT_KEPT - 25 * 65) / 13);
        let mut output = Output::default();
        output.push(
            format!(
                "{before}-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n{after}",
                lines.join("\n")
            )
            .as_bytes(),
        );
        let kept = String::from_utf8_lossy(&output.kept).into_owned();
        assert!(!kept.contains("BEGIN") && kept.contains(&lines[49]));

        let said = output.masked(&BTreeMap::new(), &[]);

        assert!(lines.iter().all(|line| !said.contains(line)), "{said}");
        assert_eq!(said, format!("[masked]\n{after}"));
    }

    #[test]
    fn the_start_of_a_long_line_s_output_never_holds_part_of_a_secret() {
        // One line longer than the margin: the 64 KiB kept start 20 bytes into the secret.
        let token = "ghp_fakefakefakefakefakefakefake0009";
        let value = "s3cr3t value with several words in it";
        for secret in [token, value] {
            let env = BTreeMap::from([("DEPLOY_SECRET".into(), value.into())]);
            let after = "a".repeat(OUTPUT_KEPT - (secret.len() - 20) - 1);
            let mut output = Output::default();
            output.push(format!("{} {secret} {after}", "b".repeat(OUTPUT_MARGIN)).as_bytes());

            let said = output.masked(&env, &[]);

            assert!(!said.contains(&secret[20..]), "{}", &said[..60]);
        }
    }

    #[test]
    fn long_lines_are_shown_as_several_and_the_tail_fits_the_budget() {
        let lines = display_lines(&"x".repeat(LINE_CHARS * 2 + 5));
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[2], "xxxxx");
        let many: Vec<String> = (0..100).map(|_| "y".repeat(LINE_CHARS)).collect();
        let (from, to) = shown_range(&many, 1000, None);
        assert_eq!(to, 100);
        assert!((to - from) * LINE_CHARS < SHOWN_BUDGET);
        assert_eq!(shown_range(&many, 5, Some(3)), (2, 7));
    }
}
