//! The daemon's side of an update (`docs/releases.md`, "Updating"): it checks the channel
//! `flottille update` follows, at its start and every 6 hours unless `updates.toml` says never,
//! downloads the latest build beside the binary when the user asks (`update.download`), and
//! restarts itself to apply it when the user asks, now or once idle. With Install when idle
//! (`check = "install"`) it downloads each new build as soon as it sees it and restarts once idle
//! by itself; otherwise nothing is downloaded or applied without the user's asking. The requests
//! go through `crate::update`, the code of `flottille update`, with the user's `curl`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use flottille_core::agent::AgentState;
use flottille_core::paths::Paths;
use serde_json::{Value, json};
use tokio::sync::watch;

use crate::daemon::Daemon;
use crate::projects::Failure;
use crate::update;
use flottille_core::store::Store;

/// How often the daemon checks, after the check at its start.
const EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// How often a restart asked for when idle looks whether something still runs.
const IDLE_POLL: Duration = Duration::from_millis(500);

/// How often the progress of a download is told, at most.
const PROGRESS_EVERY: Duration = Duration::from_secs(1);

/// What the start of this daemon refused of a staged build, said in the update's place.
static REFUSED: OnceLock<String> = OnceLock::new();

/// The build installed over the daemon's binary while it ran, when newer: read once, the first
/// time the binary is found replaced (`update::installed_over`).
static INSTALLED: OnceLock<Option<String>> = OnceLock::new();

/// The daemon is asked to start again from its binary once it stopped (`daemon::run`).
static RESTART: AtomicBool = AtomicBool::new(false);

/// What the start found staged and refused: kept to be said.
pub fn refused_at_start(why: String) {
    let _ = REFUSED.set(why);
}

/// Whether the daemon stopped to start again.
pub fn restart_asked() -> bool {
    RESTART.load(Ordering::SeqCst)
}

/// What the daemon knows of the update, beside what is on disk.
#[derive(Default)]
pub struct Live {
    state: Mutex<State>,
    /// The connections that hold the update back (`update.hold`): a window whose dialog is being
    /// filled.
    holds: std::sync::atomic::AtomicUsize,
}

/// A connection's hold on the update (`update.hold`): released by `update.release`, or when the
/// connection closes, whichever way.
pub struct Hold(Arc<Daemon>);

impl Hold {
    pub fn take(daemon: &Arc<Daemon>) -> Hold {
        daemon.updates.holds.fetch_add(1, Ordering::SeqCst);
        Hold(daemon.clone())
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.0.updates.holds.fetch_sub(1, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct State {
    /// The channel's latest build, when it is newer than this one.
    latest: Option<String>,
    /// The channel's latest build, when this build is newer than it.
    ahead_of: Option<String>,
    /// Why the next channel has no build now: its line was merged, and no other is open.
    no_next: Option<String>,
    /// Why the last check failed, said once in the update's place.
    failed: Option<String>,
    checking: bool,
    /// The bytes read, and of how many when known.
    downloading: Option<(u64, Option<u64>)>,
    /// The user cancelled the download that runs.
    cancelling: bool,
    /// Why the last download failed.
    download_failed: Option<String>,
    /// A restart asked for once idle.
    when_idle: bool,
    /// That restart is Install when idle's, which choosing another setting cancels; the user's
    /// own Restart when idle stays.
    by_install: bool,
    /// The wait for idle that runs: one at a time, an older one ends when it sees another.
    waiting: u64,
}

/// What the daemon does of the updates on its own (`updates.toml`'s `check`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    /// Checks, and leaves the download and the restart to the user: Check only.
    Automatically,
    /// Checks, downloads each new build as soon as it is seen and restarts once idle.
    Install,
    /// Makes no request at all.
    Never,
}

impl Check {
    fn of(value: &str) -> Option<Check> {
        match value {
            "automatically" => Some(Check::Automatically),
            "install" => Some(Check::Install),
            "never" => Some(Check::Never),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Check::Automatically => "automatically",
            Check::Install => "install",
            Check::Never => "never",
        }
    }
}

const CHECK_IS: &str = "check is \"automatically\", \"install\" or \"never\"";

/// The name of the value of all machines that is the check for updates.
pub const SHARED: &str = "update.check";

/// A value of the check for updates: `automatically`, `install` or `never`.
pub fn shared_check(value: &str) -> Result<Check, String> {
    Check::of(value).ok_or_else(|| CHECK_IS.to_owned())
}

/// What applies here: `updates.toml`'s `check` (`own_check`), else all machines' value, else
/// automatically.
pub(crate) fn check_of(paths: &Paths) -> Result<Check, String> {
    Ok(own_check(paths)?.unwrap_or_else(|| {
        flottille_core::all_machines::value(paths, SHARED)
            .and_then(|value| shared_check(&value).ok())
            .unwrap_or(Check::Automatically)
    }))
}

/// Whether the daemon checks on its own.
pub(crate) fn checks_automatically(paths: &Paths) -> Result<bool, String> {
    check_of(paths).map(|check| check != Check::Never)
}

/// `updates.toml`'s `check`, none while the file says nothing of it.
pub(crate) fn own_check(paths: &Paths) -> Result<Option<Check>, String> {
    let file = paths.config.join("updates.toml");
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("updates.toml: {error}")),
    };
    let document: toml_edit::DocumentMut = text
        .parse()
        .map_err(|e: toml_edit::TomlError| format!("updates.toml: {}", e.message()))?;
    match document
        .get("check")
        .map(|check| check.as_str().and_then(Check::of))
    {
        None => Ok(None),
        Some(Some(check)) => Ok(Some(check)),
        Some(None) => Err(format!("updates.toml: {CHECK_IS}")),
    }
}

/// The binary the daemon runs from, where a build is staged.
fn binary() -> Option<PathBuf> {
    update::binary().ok()
}

/// The newer build installed at the daemon's path while it ran, which a restart applies: none
/// while the binary is the one it runs from.
fn installed() -> Option<String> {
    crate::program::replaced()?;
    INSTALLED.get_or_init(update::installed_over).clone()
}

/// What a restart applies: the build staged, else a newer one installed over the daemon's binary.
fn waiting() -> Option<String> {
    binary()
        .and_then(|binary| update::staged(&binary))
        .or_else(installed)
}

/// This build's commit, as `--version` says it.
fn commit() -> Option<&'static str> {
    crate::VERSION
        .rsplit_once(", ")
        .map(|(_, commit)| commit.trim_end_matches(')'))
}

/// What `update.show` answers.
fn shown(daemon: &Daemon) -> Value {
    let paths = &daemon.paths;
    // Read before the state is locked: the first time, it runs the installed binary.
    let installed = installed();
    let state = daemon.updates.state.lock().unwrap();
    let staged = binary().and_then(|binary| update::staged(&binary));
    let (channel, branch) = update::followed_now(paths);
    let check = check_of(paths);
    let mut shown = json!({
        "version": update::VERSION,
        "full": crate::VERSION,
        "build_channel": update::CHANNEL,
        "commit": commit(),
        "channel": channel,
        "branch": branch,
        // A file that cannot be read means never: what the user wrote there is not overridden.
        "check": check.as_ref().map_or("never", |check| check.name()),
        "latest": state.latest,
        "ahead_of": state.ahead_of,
        "no_next": state.no_next,
        "failed": check.err().or_else(|| state.failed.clone()),
        "checking": state.checking,
        "staged": staged,
        "installed": installed,
        "downloading": state.downloading.map(|(done, total)| json!({"done": done, "total": total})),
        "download_failed": state.download_failed,
        "cannot_install": update::cannot_install(),
        "restart": state.when_idle.then_some("idle"),
        "holds": daemon.updates.holds.load(Ordering::SeqCst),
        "refused": REFUSED.get(),
        "stops": stops(daemon),
    });
    // A machine of before, which a test makes, says nothing of what it can install.
    if crate::link::local_as_before("update.download") {
        shown
            .as_object_mut()
            .map(|shown| shown.remove("cannot_install"));
    }
    shown
}

/// The sessions a restart stops: each whose agent, or one of its sub-agents, has a process,
/// whatever its state (a session waiting for its user keeps its process until it is released).
fn stops(daemon: &Daemon) -> Vec<Value> {
    let alive = daemon.agents.with_process();
    if alive.is_empty() {
        return Vec::new();
    }
    let Ok(agents) = daemon.read(Store::agents) else {
        return Vec::new();
    };
    let by_id: std::collections::HashMap<&str, &flottille_core::agent::Agent> = agents
        .iter()
        .map(|agent| (agent.id.as_str(), agent))
        .collect();
    let mut roots: Vec<&flottille_core::agent::Agent> = Vec::new();
    for id in &alive {
        let mut agent = by_id.get(id.as_str()).copied();
        while let Some(parent) = agent.and_then(|a| a.parent_here()) {
            match by_id.get(parent) {
                Some(found) => agent = Some(found),
                None => break,
            }
        }
        if let Some(root) = agent.filter(|root| !roots.iter().any(|r| r.id == root.id)) {
            roots.push(root);
        }
    }
    roots.sort_by_key(|root| root.created_at);
    roots
        .iter()
        .map(|root| json!({"id": root.id, "title": root.title, "project": root.project}))
        .collect()
}

/// Drops this machine's own `check`: all machines' applies again.
pub(crate) fn forget_check(paths: &Paths) -> Result<(), String> {
    let file = paths.config.join("updates.toml");
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(format!("updates.toml: {error}")),
    };
    let mut document: toml_edit::DocumentMut = text
        .parse()
        .map_err(|e: toml_edit::TomlError| format!("updates.toml: {}", e.message()))?;
    document.remove("check");
    crate::providers::write_in_place(&file, &document.to_string())
        .map_err(|e| format!("updates.toml: {e}"))
}

pub(crate) fn changed(daemon: &Daemon) {
    if let Err(error) = daemon.emit("update.changed", shown(daemon)) {
        eprintln!("flottille daemon: update.changed was not stored: {error}");
    }
}

/// Checks at the start, then every `EVERY`, while `updates.toml` does not say never; ends with
/// the daemon.
pub async fn watch(daemon: Arc<Daemon>, mut stopping: watch::Receiver<bool>) {
    loop {
        if checks_automatically(&daemon.paths).unwrap_or(false) {
            check(&daemon).await;
        }
        tokio::select! {
            _ = tokio::time::sleep(EVERY) => {}
            _ = stopping.wait_for(|stopping| *stopping) => return,
        }
    }
}

/// One check of the channel, off the daemon's workers. A result is kept only for the channel
/// still chosen when it ends: when another was chosen meanwhile, it is dropped, and the chosen
/// one is checked in its turn (a check that runs is not told to stop: it is not restarted, it is
/// followed by another, which the choice's own request found running and left to this loop).
async fn check(daemon: &Arc<Daemon>) {
    if begins_check(daemon) {
        look(daemon).await;
    }
}

/// Marks a check as going on; false when one is already.
fn begins_check(daemon: &Daemon) -> bool {
    !std::mem::replace(&mut daemon.updates.state.lock().unwrap().checking, true)
}

/// The check `begins_check` marked.
async fn look(daemon: &Arc<Daemon>) {
    changed(daemon);
    loop {
        let paths = daemon.paths.clone();
        let followed = update::followed_now(&paths);
        let found = crate::timings::spawn_blocking(move || {
            update::checked(&paths).map_err(|error| error.to_string())
        })
        .await
        .unwrap_or_else(|error| Err(error.to_string()));
        {
            let mut state = daemon.updates.state.lock().unwrap();
            // Compared under the lock the choice's reset takes: no result of a channel left is
            // stored after the reset, and none is shown.
            if update::followed_now(&daemon.paths) != followed {
                continue;
            }
            state.checking = false;
            match found {
                Ok(found) => {
                    state.latest = found.latest.map(|version| version.to_string());
                    state.ahead_of = found.ahead_of.map(|version| version.to_string());
                    state.no_next = found.no_next;
                    state.failed = None;
                }
                Err(why) => {
                    if state.failed.is_none() {
                        eprintln!("flottille daemon: the check for an update failed: {why}");
                    }
                    state.failed = Some(why);
                }
            }
        }
        break;
    }
    changed(daemon);
    install_if_asked(daemon);
}

/// With Install when idle, what was seen is downloaded, and a build staged is applied once idle.
fn install_if_asked(daemon: &Arc<Daemon>) {
    if check_of(&daemon.paths) != Ok(Check::Install) {
        return;
    }
    let staged = waiting();
    let latest = daemon.updates.state.lock().unwrap().latest.clone();
    match (staged, latest) {
        (Some(staged), latest) if latest.as_ref().is_none_or(|latest| *latest == staged) => {
            restart_when_idle(daemon, true);
        }
        (_, Some(_)) => {
            start_download(daemon);
        }
        _ => {}
    }
}

/// Starts downloading the latest build, unless a download runs.
fn start_download(daemon: &Arc<Daemon>) {
    {
        let mut state = daemon.updates.state.lock().unwrap();
        if state.downloading.is_some() {
            return;
        }
        state.downloading = Some((0, None));
        state.cancelling = false;
        state.download_failed = None;
    }
    changed(daemon);
    tokio::spawn(download(daemon.clone()));
}

/// Asks the restart once idle, once: `by_install` when Install when idle asks it. The user's ask
/// wins over Install's, which a change of the setting would cancel.
fn restart_when_idle(daemon: &Arc<Daemon>, by_install: bool) {
    let waiting = {
        let mut state = daemon.updates.state.lock().unwrap();
        let already = std::mem::replace(&mut state.when_idle, true);
        state.by_install = by_install && (!already || state.by_install);
        (!already).then(|| {
            state.waiting += 1;
            state.waiting
        })
    };
    if let Some(waiting) = waiting {
        tokio::spawn(when_idle(daemon.clone(), waiting, daemon.stopping()));
    }
    changed(daemon);
}

/// Downloads and stages the latest build, off the daemon's workers, its progress told.
async fn download(daemon: Arc<Daemon>) {
    let paths = daemon.paths.clone();
    let telling = daemon.clone();
    let told = Mutex::new(std::time::Instant::now());
    let staged = crate::timings::spawn_blocking(move || {
        update::stage(
            &paths,
            &|done, total| {
                telling.updates.state.lock().unwrap().downloading = Some((done, total));
                let mut told = told.lock().unwrap();
                if told.elapsed() >= PROGRESS_EVERY {
                    *told = std::time::Instant::now();
                    changed(&telling);
                }
            },
            &|| telling.updates.state.lock().unwrap().cancelling,
        )
        .map_err(|error| error.to_string())
    })
    .await
    .unwrap_or_else(|error| Err(error.to_string()));
    let done = staged.is_ok();
    {
        let mut state = daemon.updates.state.lock().unwrap();
        state.downloading = None;
        // A download the user cancelled did not fail, whatever stopped it.
        state.download_failed = staged.err().filter(|_| !state.cancelling);
        state.cancelling = false;
    }
    changed(&daemon);
    // A download that failed waits for the next check, not tried again at once.
    if done {
        install_if_asked(&daemon);
    }
}

/// Whether a restart would cut something: an agent's turn, a run (an agent's or the user's, not a
/// service), a review starting or running, a setup step or a workspace being made, a download, or
/// a dialog being filled (a connection's hold). A session that only waits for its user, its
/// process kept, does not count: it is resumed after the restart as after any.
fn busy(daemon: &Daemon) -> Result<bool, Failure> {
    let agents = daemon
        .read(Store::agents)
        .map_err(|error| Failure::new("unavailable", error.to_string()))?;
    // One that waits for a disk may wait for days, and waits again after the restart.
    let preparing = daemon.preparing.lock().unwrap().clone();
    let preparing = preparing
        .into_iter()
        .any(|id| !crate::workspaces::waits(daemon, id));
    Ok(agents
        .iter()
        .any(|agent| matches!(agent.state, AgentState::Starting | AgentState::Working))
        || crate::runs::a_run_goes_on(daemon)
        || crate::extensions::a_review_goes_on(daemon)
        || daemon.updates.holds.load(Ordering::SeqCst) > 0
        || !daemon.step_outputs.lock().unwrap().is_empty()
        || preparing
        || daemon.updates.state.lock().unwrap().downloading.is_some())
}

/// Stops the daemon to start it again from its binary, which applies what is staged.
pub(crate) fn restart(daemon: &Daemon) {
    eprintln!("flottille daemon: restarting to apply the build staged");
    RESTART.store(true, Ordering::SeqCst);
    daemon.stop();
}

/// Restarts once idle (`busy`), unless the daemon stops first.
async fn when_idle(daemon: Arc<Daemon>, waiting: u64, mut stopping: watch::Receiver<bool>) {
    loop {
        // Cancelled (another setting was chosen while Install's restart waited), or asked again
        // since: the newer wait goes on alone.
        {
            let state = daemon.updates.state.lock().unwrap();
            if !state.when_idle || state.waiting != waiting {
                return;
            }
        }
        if busy(&daemon).is_ok_and(|busy| !busy) {
            restart(&daemon);
            return;
        }
        tokio::select! {
            _ = tokio::time::sleep(IDLE_POLL) => {}
            _ = stopping.wait_for(|stopping| *stopping) => return,
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    /// `automatically`, `install` or `never`.
    check: Option<String>,
    /// `stable` or `beta`: the others are `flottille update --channel`'s, alpha with its branch.
    channel: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Restart {
    when: String,
}

/// Answers an `update.*` request of the user: `update.show`, `update.set`, `update.check`,
/// `update.download`, `update.cancel`, `update.restart`, `update.hold`, `update.release` (the
/// connection's hold is taken and let go by the daemon's connection, which ends it with itself).
/// No tool of an agent reaches them.
pub fn call(daemon: &Arc<Daemon>, method: &str, params: Value) -> Result<Value, Failure> {
    match method {
        "update.show" | "update.hold" | "update.release" => {}
        "update.set" => {
            let Set { check, channel } = serde_json::from_value(params)?;
            if check.is_none() && channel.is_none() {
                return Err(Failure::new(
                    "invalid-params",
                    "set the check or the channel",
                ));
            }
            if check
                .as_deref()
                .is_some_and(|check| Check::of(check).is_none())
            {
                return Err(Failure::new("invalid-params", CHECK_IS));
            }
            if channel
                .as_deref()
                .is_some_and(|channel| !matches!(channel, "stable" | "beta" | "next"))
            {
                return Err(Failure::new(
                    "invalid-params",
                    "channel is \"stable\", \"beta\" or \"next\": an alpha is chosen with \
                     `flottille update --channel alpha --branch <name>`",
                ));
            }
            let paths = &daemon.paths;
            if let Some(check) = &check {
                std::fs::create_dir_all(&paths.config).map_err(|e| {
                    Failure::new("unavailable", format!("{}: {e}", paths.config.display()))
                })?;
                crate::providers::write_in_place(
                    &paths.config.join("updates.toml"),
                    &format!("check = \"{check}\"\n"),
                )
                .map_err(|e| Failure::new("unavailable", format!("updates.toml: {e}")))?;
                if check != "install" {
                    let mut state = daemon.updates.state.lock().unwrap();
                    if state.by_install {
                        state.when_idle = false;
                        state.by_install = false;
                    }
                }
            }
            if let Some(channel) = &channel {
                update::choose(paths, channel)
                    .map_err(|e| Failure::new("unavailable", format!("the channel: {e}")))?;
                // What was found belongs to the channel left: the check of the new one says it.
                let mut state = daemon.updates.state.lock().unwrap();
                state.latest = None;
                state.ahead_of = None;
                state.no_next = None;
                state.failed = None;
            }
            // A channel chosen is checked at once, the check's setting aside.
            if channel.is_some() || matches!(check.as_deref(), Some("automatically" | "install")) {
                let checking = daemon.clone();
                tokio::spawn(async move { self::check(&checking).await });
            }
            changed(daemon);
        }
        "update.check" => {
            // Marked before the answer, which says it: who asked waits for its end.
            if begins_check(daemon) {
                let checking = daemon.clone();
                tokio::spawn(async move { look(&checking).await });
            }
        }
        "update.download" => start_download(daemon),
        "update.cancel" => {
            {
                let mut state = daemon.updates.state.lock().unwrap();
                // Nothing to cancel is remembered for no download to come.
                state.cancelling = state.downloading.is_some();
            }
            changed(daemon);
        }
        "update.restart" => {
            let Restart { when } = serde_json::from_value(params)?;
            if waiting().is_none() {
                return Err(Failure::new(
                    "nothing-staged",
                    "no build is staged: Download it first",
                ));
            }
            match when.as_str() {
                "now" => restart(daemon),
                "idle" => restart_when_idle(daemon, false),
                _ => {
                    return Err(Failure::new(
                        "invalid-params",
                        "when is \"now\" or \"idle\"",
                    ));
                }
            }
        }
        method => {
            return Err(Failure::new(
                "unknown-method",
                format!("unknown method `{method}`"),
            ));
        }
    }
    Ok(shown(daemon))
}
