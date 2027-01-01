//! The daemon: one per user, behind a Unix socket speaking JSON lines (`docs/protocol.md`).

use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use flottille_core::paths::{Paths, ensure_private_dir};
use flottille_core::protocol::{Event, Message, Request, WatchParams, WorkspaceForge};
use flottille_core::store::Store;
use flottille_protocol::{PROTOCOL, code};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::unix::OwnedWriteHalf;
use tokio::net::{TcpListener, UnixListener, UnixStream};
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, mpsc, watch};
use tokio::task::JoinSet;

use crate::VERSION;
use crate::agents::{self, Live};
use crate::approvals;
use crate::children;
use crate::commands;
use crate::deliveries;
use crate::developer;
use crate::extensions;
use crate::forge;
use crate::inbox;
use crate::items;
use crate::judge;
use crate::locks::{Guard, Lock};
use crate::mcp;
use crate::projects::{self, Projects};
use crate::providers;
use crate::run_methods;
use crate::runs;
use crate::setup;
use crate::skills;
use crate::sweep;
use crate::tasks;
use crate::tickets;
use crate::tree;
use crate::watchdog;
use crate::workspaces;
use crate::{about, rules};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Events read from the store at once when a subscriber catches up.
const PAGE: usize = 500;
/// How long the connections have, once the daemon stops, to send what they still hold.
const GRACE: Duration = Duration::from_secs(2);
/// The user only, and the sticky bit: the XDG spec lets a cleanup of `$XDG_RUNTIME_DIR` remove files
/// untouched for 6 hours, except the ones with it, and a daemon's socket and lock are just that.
const RUNTIME_FILE: u32 = 0o1600;
/// How often the daemon checks that its socket is still the one at its path.
const SOCKET_CHECK: Duration = Duration::from_secs(2);
/// What a client an agent started is answered, whatever it asks.
const REFUSED_CLIENT: &str =
    "refused: this client was started by an agent; agents act only through their tools";
/// What a client of a program a run left open is told, which may be the user's: a terminal, an
/// editor.
const REFUSED_LEFT: &str = "refused: this client was started by an agent; agents act only through \
     their tools. It comes from a program a command of Flottille's opened: if you started it \
     yourself, do it from a terminal that you opened";
/// How long the processes a client descends from may take to be read: one stuck in the kernel may
/// hold a read of it, and is taken for the user's.
const READING: Duration = Duration::from_secs(2);
/// How long the start waits for the vault's values to be read (`vault::load`).
const VAULT_LOAD: Duration = Duration::from_secs(5);
/// How long a client may take nothing of what is written to it before it is let go: below the
/// watchdog's limit.
const CLIENT_WAIT: Duration = Duration::from_secs(20);
/// How long a request answered off the runtime's thread may take, its files and the system it asks
/// included, before its client is told it did not answer.
const SYSTEM_WAIT: Duration = Duration::from_secs(20);
/// The same for one that also runs programs (git, a provider's `--version`), each with a limit of
/// its own.
const PROGRAMS_WAIT: Duration = Duration::from_secs(120);
/// How long `daemon.status` waits for the sandbox's state before it says the last one it knew.
const SANDBOX_WAIT: Duration = Duration::from_secs(3);
/// The threads one method may hold at once: past it, what it reads is taken not to answer.
const ASIDE_MAX: usize = 16;
/// How long the threads that answer off the runtime's have to end when the daemon stops: one that
/// waits for a file that never answers goes with the process.
const ASIDE_GRACE: Duration = Duration::from_secs(10);
/// How long a refused client is answered before it is let go.
const REFUSED_FOR: Duration = Duration::from_secs(10);

tokio::task_local! {
    /// The member whose device signed the request being served, for a client of another
    /// machine: the events its serving emits name it (`docs/remote.md`, "Requests from another
    /// machine's clients").
    static ASKED_BY: Arc<Asked>;
    /// The composer command being run, by its delivery: what it writes says when it is done.
    static COMMAND: String;
}

/// A request a device of the user's signed, being served.
pub(crate) struct Asked {
    /// The member whose device signed it.
    pub device: String,
    /// The public key that signed it: what tells that device from another one given its name.
    pub key: flottille_link::PublicKey,
    /// The request as the device signed it, checked already: what a method that carries the
    /// user's consent further sends on (`vault.share`), for the next machine to check it again.
    pub signed: String,
    /// What marks it served in the store, with what it changes: a request another machine kept
    /// while this one was off, and may send again.
    pub served: Option<flottille_core::store::Served>,
}

/// The request a device signed that is being served, when it is one.
pub(crate) fn asked() -> Option<Arc<Asked>> {
    ASKED_BY.try_with(Arc::clone).ok()
}

/// `future`, the work of the composer command taken as `command`.
pub(crate) async fn doing<F: std::future::Future>(command: &str, future: F) -> F::Output {
    COMMAND.scope(command.to_owned(), future).await
}

/// [`as_asked_by`], what it serves named to the watchdog while the runtime's thread runs it.
async fn answering_for<F: std::future::Future>(
    watch: Arc<watchdog::Watch>,
    served: Arc<watchdog::Served>,
    asked_by: Option<Arc<Asked>>,
    future: F,
) -> F::Output {
    watch.serving(served, as_asked_by(asked_by, future)).await
}

/// `future` run as the member `asked_by` asked, when one did.
async fn as_asked_by<F: std::future::Future>(asked_by: Option<Arc<Asked>>, future: F) -> F::Output {
    match asked_by {
        Some(device) => ASKED_BY.scope(device, future).await,
        None => future.await,
    }
}

/// `future` done whole, whoever asked it going away meanwhile, as the member asked who did.
pub(crate) async fn uncut<T: Send + 'static>(
    future: impl std::future::Future<Output = T> + Send + 'static,
) -> T {
    match tokio::spawn(as_asked_by(asked(), future)).await {
        Ok(done) => done,
        Err(error) => match error.try_into_panic() {
            Ok(panic) => std::panic::resume_unwind(panic),
            // The runtime stops: nobody is answered any more.
            Err(_) => std::future::pending().await,
        },
    }
}

/// `data` naming `device` (`device`), unless it names one already.
fn naming(data: Value, device: &str) -> Value {
    match data {
        Value::Object(mut object) => {
            object
                .entry("device")
                .or_insert_with(|| Value::String(device.to_owned()));
            Value::Object(object)
        }
        other => other,
    }
}

/// The stack of the thread the daemon's runtime runs on: several times the deepest it was measured
/// to reach.
const STACK: usize = 64 * 1024 * 1024;

pub fn run(paths: &Paths) -> Result<()> {
    // What the daemon's descendants leave behind when their parent ends is taken in by the
    // daemon, not by init: a process an agent started stays its descendant, however it detached,
    // and so is recognised when it connects (`started_by_an_agent`).
    flottille_system::processes::adopt_orphans()?;
    ensure_private_dir(&paths.runtime)?;
    ensure_private_dir(&paths.state)?;
    let Some(_lock) = wait_for_lock(paths)? else {
        // What was asked for is there: a service that starts it is no failed unit.
        println!(
            "A Flottille daemon is already running (pid {}): this one is not needed.",
            crate::client::locked_by(paths)
        );
        return Ok(());
    };
    // A start whose program was read from the file an update has since replaced (a client
    // started it while a restart applied the build) would serve the old version from a file
    // that is gone: it starts again from the file at its path, which is the new one (#1782).
    if let Some(installed) = crate::program::replaced() {
        drop(_lock);
        return Err(start_again(paths, &installed));
    }
    // What the restart that stopped the daemon before could not start, said in the update's place.
    if let Ok(why) = std::fs::read_to_string(paths.restart_failed()) {
        let _ = std::fs::remove_file(paths.restart_failed());
        crate::updates::refused_at_start(why.trim().to_owned());
    }
    // Before anything else, holding the lock: no other daemon runs from the binary it replaces.
    match crate::update::apply_staged(paths) {
        crate::update::Staged::Nothing => {}
        crate::update::Staged::Refused(why) => {
            eprintln!("flottille daemon: {why}");
            crate::updates::refused_at_start(why);
        }
        // An update that was applied leaves this behind it: the log says it, the window does not.
        crate::update::Staged::Leftover(why) => eprintln!("flottille daemon: {why}"),
        crate::update::Staged::Applied(binary) => {
            eprintln!(
                "flottille daemon: the build staged is applied: starting again from {}",
                binary.display()
            );
            drop(_lock);
            return Err(start_again(paths, &binary));
        }
    }
    // This build is the one that runs now: what ran before it is what is new since.
    let updated = crate::whatsnew::record(paths);
    // What a daemon that died left: the display folders it made, which only a daemon holding the
    // lock makes, so none is this daemon's; it makes its own again.
    crate::display::clean(paths);
    // The folders of pushes a daemon that died left: none is in use.
    let _ = std::fs::remove_dir_all(paths.runtime.join("pushes"));
    // Before anything runs: where the SSH agent's socket is, which every run is kept from.
    crate::ssh_agent::find();
    crate::confine::find();
    // Before anything runs: the browsers' profiles, which every command it confines is kept out of.
    crate::browsers::find(paths)?;
    if let Some(gap) = crate::confine::gap() {
        eprintln!("flottille daemon: {gap}");
    }
    // Before anything runs: the git a push the gate let through runs, and the daemon's own,
    // never one planted later.
    crate::git::find_git();
    // Before any repository is read: the user's own credential helpers, the only ones it runs.
    crate::git::find_helpers();
    let machine_key = crate::remote::machine_key(paths)?;
    children::say_sessions_in(paths.sessions())?;
    let _store_lock = hold_store(paths)?;
    extensions::check_tools(extensions::ALL)?;
    playing_slow_disk();
    // A store a former build wrote may take a while to migrate: the clients waiting for the
    // daemon to listen are told, and wait.
    let opened = Store::open_saying(&paths.database(), || {
        if let Err(error) = std::fs::write(paths.updating(), format!("{}\n", std::process::id())) {
            eprintln!("flottille daemon: cannot say the store is being updated: {error}");
        }
        eprintln!("flottille daemon: updating the store");
        playing_slow_migration();
    });
    // Removed whatever came of it, and so is one a daemon that died while it migrated left.
    let _ = std::fs::remove_file(paths.updating());
    let mut store = opened?;
    extensions::migrate(&mut store)?;
    crate::accounts::name_first(&store)?;
    // Before anything starts an agent: what a daemon that died left running is its own to kill.
    agents::kill_orphans(&store);
    crate::claude::forget_bridges(paths);
    // The gate guards every account's folder: it reads them from this machine's folders.
    crate::accounts::init(paths);
    let projects = Projects::open(paths)?;
    // Before anything runs: what a push reads, which every run has read-only, never a folder runs
    // work in.
    crate::pushed::find(
        true,
        &work_folders(&projects, Some(&store)),
        Some(&paths.runtime.join("git-settings")),
    );
    // The runtime runs on a thread of the daemon's own, whose stack it sets: the main thread's is
    // whatever the user's `ulimit -s` says. Answering a held request reaches about 13.5 MB of
    // stack in a debug build and less than 3 MB in a release one (#1838).
    let served = std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("flottille-daemon".into())
            .stack_size(STACK)
            .spawn_scoped(scope, || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    // Requests are answered there too (`aside`).
                    .thread_stack_size(STACK / 4)
                    .build()
                    .map_err(|error| error.to_string())?;
                let served = runtime.block_on(serve(paths, store, projects, machine_key, updated));
                // Everything it held is let go before another daemon takes its place.
                runtime.shutdown_timeout(ASIDE_GRACE);
                // What failed is only said: its text crosses back to this thread.
                served.map_err(|error| error.to_string())
            })
            .map_err(|error| error.to_string())?
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
    .map_err(Into::into);
    // Nothing the daemon or its bridges started stays behind it.
    crate::codex_catalogue::end_asking(paths);
    // What the user's git settings held, which may say a token (`http.extraHeader`): nothing a
    // daemon that no longer runs needs, the next one copies them again.
    let _ = std::fs::remove_dir_all(paths.runtime.join("git-settings"));
    if served.is_ok() && crate::updates::restart_asked() {
        drop(_store_lock);
        drop(_lock);
        return Err(start_again(paths, &crate::update::binary()?));
    }
    served
}

/// Plays a store whose migrations take longer than a command waits for a daemon to start (10 s):
/// in a test build, when the file `FLOTTILLE_TEST_SLOW_MIGRATION_FILE` names exists.
fn playing_slow_migration() {
    if cfg!(debug_assertions)
        && std::env::var_os("FLOTTILLE_TEST_SLOW_MIGRATION_FILE")
            .is_some_and(|file| std::path::Path::new(&file).exists())
    {
        std::thread::sleep(std::time::Duration::from_secs(12));
    }
}

/// Plays a disk that stalls as the store is opened: in a test build, for as long as the file
/// `FLOTTILLE_TEST_SLOW_DISK_FILE` names exists.
fn playing_slow_disk() {
    if cfg!(debug_assertions)
        && let Some(file) = std::env::var_os("FLOTTILLE_TEST_SLOW_DISK_FILE")
    {
        while std::path::Path::new(&file).exists() {
            std::thread::sleep(crate::client::POLL);
        }
    }
}

/// The folders runs work in, as the configuration and the store have them: each project's folder
/// and the folder its workspaces are made in, the default one for the projects to come, and each
/// workspace's own (one made before the folder of its project's workspaces moved).
pub fn work_folders(projects: &Projects, store: Option<&Store>) -> Vec<std::path::PathBuf> {
    let registry = projects.registry();
    let mut work = Vec::new();
    match registry.load_all() {
        Ok(loaded) => {
            for project in loaded.projects {
                work.push(project.folder);
                work.push(project.workspaces_root);
            }
        }
        Err(error) => eprintln!("flottille daemon: the projects: {error}"),
    }
    if let Ok(flottille_core::place::Place::Own(text)) = registry.place_read() {
        let home = flottille_core::place::home();
        work.extend(flottille_core::place::typed(&text, "", home.as_deref(), "path").ok());
    }
    if let Some(store) = store {
        match store.workspaces(None) {
            Ok(workspaces) => work.extend(workspaces.into_iter().map(|w| w.folder)),
            Err(error) => eprintln!("flottille daemon: the workspaces: {error}"),
        }
    }
    work
}

/// Becomes `<binary> daemon`, in this process: it never returns but with why it could not, which
/// is also left for the next daemon to say (`Paths::restart_failed`).
fn start_again(paths: &Paths, binary: &std::path::Path) -> Box<dyn std::error::Error> {
    use std::os::unix::process::CommandExt;
    let error = std::process::Command::new(binary).arg("daemon").exec();
    let why = format!(
        "the restart to update did not start again from {}: {error}",
        binary.display()
    );
    if let Err(error) = std::fs::write(paths.restart_failed(), format!("{why}\n")) {
        eprintln!("flottille daemon: cannot keep why the restart failed: {error}");
    }
    why.into()
}

/// The daemon's lock, or `None` when the daemon that holds it serves. A held lock alone is no such
/// daemon: one that starts or stops holds it, and so does an update while it replaces the binary
/// (`keep_from_starting`). It is waited for, as long as a store's migration may take.
fn wait_for_lock(paths: &Paths) -> Result<Option<File>> {
    let wait = crate::client::start_wait();
    let deadline = Instant::now() + wait;
    let mut said = false;
    loop {
        if let Some(lock) = take_lock(paths)? {
            return Ok(Some(lock));
        }
        if std::os::unix::net::UnixStream::connect(paths.socket()).is_ok() {
            return Ok(None);
        }
        if Instant::now() > deadline {
            return Err(format!(
                "another process holds the lock {} and no daemon answered in {} s: not started",
                paths.lock().display(),
                wait.as_secs()
            )
            .into());
        }
        if !said {
            said = true;
            eprintln!(
                "flottille daemon: waiting for the lock, held by a daemon that starts or stops, \
                 or by an update"
            );
        }
        std::thread::sleep(crate::client::POLL);
    }
}

/// The lock is held for the daemon's whole life: the kernel lets go of it when the process ends,
/// however it ends, so a daemon that died never blocks the next one. `None` when one holds it.
fn take_lock(paths: &Paths) -> Result<Option<File>> {
    let mut lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(paths.lock())?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Ok(None),
        Err(TryLockError::Error(error)) => return Err(error.into()),
    }
    lock.set_permissions(std::fs::Permissions::from_mode(RUNTIME_FILE))?;
    lock.set_len(0)?;
    writeln!(lock, "{}", std::process::id())?;
    Ok(Some(lock))
}

/// The daemon's lock, held so that no daemon starts while it is: `None` when one holds it already,
/// one that does not listen yet included. What replaces the binary holds it.
pub fn keep_from_starting(paths: &Paths) -> Result<Option<File>> {
    ensure_private_dir(&paths.runtime)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(paths.lock())?;
    match lock.try_lock() {
        Ok(()) => Ok(Some(lock)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
}

/// The runtime lock does not see a daemon whose runtime folder was removed: it may still be
/// stopping its agents, and settling or killing them under it would undo what it writes. The store
/// stays its until it exits; a daemon that died lets go of it as it does of the runtime lock.
fn hold_store(paths: &Paths) -> Result<File> {
    let mut lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(paths.store_lock())?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            let pid = std::fs::read_to_string(paths.store_lock()).unwrap_or_default();
            eprintln!(
                "flottille daemon: waiting for the daemon {} to stop, which still holds the store",
                pid.trim()
            );
            // The clients waiting for this one to listen are told why it does not.
            let mark = format!("{} {}\n", std::process::id(), pid.trim());
            if let Err(error) = std::fs::write(paths.held_up(), mark) {
                eprintln!("flottille daemon: cannot say it waits for another one: {error}");
            }
            let locked = lock.lock();
            let _ = std::fs::remove_file(paths.held_up());
            locked?;
        }
        Err(TryLockError::Error(error)) => return Err(error.into()),
    }
    lock.set_len(0)?;
    writeln!(lock, "{}", std::process::id())?;
    Ok(lock)
}

pub struct Daemon {
    pub paths: Paths,
    started: Instant,
    /// The stored events read as failing (`test.lose_events`, a test build only): what a watch
    /// whose catching up fails does is tested with it (#2143).
    events_unreadable: std::sync::atomic::AtomicBool,
    events: Lock<Events>,
    /// Taken before `events` when both are: the projects' methods emit under it.
    pub projects: Lock<Projects>,
    /// The workspaces being prepared or removed: one at a time for each.
    pub preparing: Lock<HashSet<i64>>,
    /// Those of `preparing` held by a removal: nothing starts in them until they are gone, and a
    /// refusal says they are being removed.
    pub removing_workspaces: Lock<HashSet<i64>>,
    /// Those of `removing_workspaces` whose removal waits for a disk that is not mounted: a removal
    /// asked again takes one from here, and ends the wait.
    pub waiting_removals: Lock<HashMap<i64, workspaces::Waiting>>,
    /// When it started, in milliseconds since the Unix epoch: a removal asked before it may be
    /// said in the words of an older Flottille.
    pub started_at: u64,
    /// Held while a removal decides which branches to delete and deletes them, one removal at a
    /// time: two removals each counting its branch as kept in the other's would delete both.
    pub landing: tokio::sync::Mutex<()>,
    /// Held while a launch from another machine recognises its project again and makes it: two
    /// launches of a new project at once make it once, the second taking the first's.
    pub making_projects: tokio::sync::Mutex<()>,
    /// Held while the notification centre is kept: the keeper and the sweep each read the events
    /// after the cursor, and two at once would each write what the other did not see.
    pub notifying: std::sync::Mutex<()>,
    /// What was last said of what each bot's task is doing: held while it is read and told, so that
    /// a change of the task and one of its cause at once are not told twice.
    pub doing: std::sync::Mutex<crate::task_doing::Told>,
    /// The work of the projects as last read (`project.work`).
    pub work: crate::project_work::Work,
    /// The projects being removed: no agent, workspace or command run starts in them until they
    /// are forgotten or the removal stopped (`projects::refuse_removing`).
    pub removing_projects: Lock<HashSet<String>>,
    /// The agents removing their own workspace, with its name and how many removals of it are
    /// under way: meanwhile they start nothing in it (`workspaces::being_removed`).
    pub removing: Lock<HashMap<String, (String, usize)>>,
    /// What the setup steps running write, by workspace and step: they are read while they run
    /// and kept in the store once they ended.
    pub step_outputs: Lock<HashMap<(i64, u32), Arc<workspaces::StepLive>>>,
    /// The agents that have a task, and so maybe a process.
    pub agents: Live,
    /// What the daemon keeps of its bots between their events (`bots`).
    pub bots: crate::bots::Bots,
    /// What the faces of its bots last played.
    pub reactions: crate::reactions::Reactions,
    /// The agents' MCP server: its tokens, and what its tools keep (reads, runs).
    pub mcp: mcp::Server,
    /// The services of the machine: their runs, and one start of each at a time.
    pub services: crate::services::Live,
    /// The deliveries pinned as notes on agents' next tool results.
    pub notes: deliveries::Notes,
    /// The agents waiting on their provider (overloaded, rate-limited): not stuck.
    pub waiting_provider: Lock<HashSet<String>>,
    /// What the outside services' status pages said, and the incidents open there.
    pub incidents: crate::incidents::Incidents,
    /// Whether the last `provider.judge_changed` chose no judge, once read from the store: kept
    /// with each one said since (`providers::judge_changed`).
    pub judge_chose_none: Lock<Option<bool>>,
    /// Where each agent's compaction by Flottille stands.
    pub compactions: crate::compaction::Live,
    /// What fills each agent's context, kept for its turns' rows (`filled`).
    pub filled: crate::filled::Live,
    /// The models each provider's agents listed last, with the version they were read from: the
    /// store's `provider_models`, read once at the start and kept with each list written since
    /// (`providers::learn`), so that naming a model never waits for the store.
    pub provider_models: Lock<HashMap<String, (Option<String>, Value)>>,
    /// The windows of the usage limits of each provider's account (the provider and
    /// `accounts::counted`), as the last session on it said them, and when (`providers::limited`): the
    /// store's `provider_accounts`, read once at the start and kept with each said since.
    pub provider_limits: Lock<crate::providers::AccountLimits>,
    /// The connections of all machines as last given to agents
    /// (`extensions::shared_connections_changed`).
    pub shared_connections: std::sync::Mutex<std::collections::BTreeSet<String>>,
    /// The slots launches took in each project's children cap, before their child exists.
    pub launching: Lock<HashMap<String, usize>>,
    /// The children whose launch waits for their session to open (`tree::launch`).
    pub opening: Lock<HashSet<String>>,
    /// What the forges said of each workspace, and who watches them.
    pub forges: forge::Forges,
    /// The tickets read in the last 30 s, for the next `tickets show` and the window's session
    /// link (`reads`).
    pub kept_tickets: crate::reads::Kept<crate::tickets::Ticket>,
    /// The searches of the tracker made in the last 30 s, by what they asked.
    pub kept_searches: crate::reads::Kept<crate::tickets::Found>,
    /// The rounds of the items, the windows connected (`docs/items.md`).
    pub items: items::Items,
    /// The state of the issues of the filed findings, read in the last 30 s.
    pub kept_issues: crate::reads::Kept<crate::finding_issues::State>,
    /// Whether a release's tag holds a commit (`<repository> <commit> <tag>`): it never changes,
    /// so what the forge said is kept for good.
    pub kept_contains: crate::finding_issues::Contained,
    /// The developer mode's log (`docs/developer.md`).
    pub developer: developer::Log,
    /// The timings Developer mode records (`docs/developer.md`, "Timings").
    pub timings: crate::timings::Timings,
    /// When the inactive sessions were last looked for (`inactive::check`); 0 before the first.
    pub inactive_checked: AtomicU64,
    /// When agents last went on after a usage limit, and when an account's limits were last read
    /// again for one (`quota::check`).
    pub quota_resumed: AtomicU64,
    pub quota_read: AtomicU64,
    /// When the memory was last cut (`memory_corrections::cut`); 0 before the first.
    pub memory_cut: AtomicU64,
    /// When the next run of a routine is due, as the store last said (`routines::check`): the
    /// one deadline of every routine, read by the sweep; 0 to read the store again, `u64::MAX`
    /// when none is due.
    pub routine_due: AtomicU64,
    /// What the reminders of what is unanswered keep between two sweeps.
    pub unanswered: crate::unanswered::State,
    /// What the user's phones were told through the hub (`phone`).
    pub phone: crate::phone::Phone,
    /// Where the vault's secrets are (`docs/vault.md`).
    pub vault: crate::vault::Keyring,
    /// What the extensions keep while the daemon runs.
    pub extensions: extensions::Live,
    /// What the watchdog reads: the requests that wait, and whether the runtime runs.
    pub watch: Arc<watchdog::Watch>,
    /// The turn of each change answered off the runtime's thread.
    turns: crate::turn::Turns,
    /// How many threads each method holds (`aside`).
    aside: Arc<std::sync::Mutex<HashMap<String, usize>>>,
    /// The sandbox's state as last read.
    sandbox: std::sync::Mutex<Option<Value>>,
    /// The link to the user's other machines, with remote on: none with remote off, the reason
    /// when it could not start. Remote is turned on and off while the daemon runs
    /// (`remote_config`), so it is read through [`Daemon::link`].
    remote: std::sync::RwLock<Option<std::result::Result<Arc<crate::link::Remote>, String>>>,
    /// What the daemon knows of an update of Flottille (`updates`).
    pub updates: crate::updates::Live,
    /// What is new since the version last run (`whatsnew`).
    pub whatsnew: crate::whatsnew::Live,
    /// The windows connected, and whether each is focused and which session it shows (#1002).
    pub presence: crate::presence::Presences,
    /// What rings: the sounds and the desktop's notifications (#1002).
    pub rings: crate::rings::Rings,
    /// The pictures and texts of messages sent in chunks, waiting for their messages (`uploads`).
    pub uploads: crate::uploads::Uploads,
    /// Becomes true when the daemon stops.
    stopping: watch::Sender<bool>,
    /// Becomes true once the daemon is done: the MCP server ends then, after the bots' last
    /// compaction (`stopping` comes before it).
    closed: watch::Sender<bool>,
    /// Becomes true when the daemon is asked to stop: its bots compact first, while all the rest
    /// still runs, then it stops (`stopping`).
    asked_to_stop: watch::Sender<bool>,
}

/// The store held, and since when when the request holding it is measured.
struct Stored<'a> {
    guard: Guard<'a, Events>,
    since: Option<Instant>,
}

impl Drop for Stored<'_> {
    fn drop(&mut self) {
        if let Some(since) = self.since {
            crate::timings::add(crate::timings::Part::LockHeld, since.elapsed());
        }
    }
}

impl std::ops::Deref for Stored<'_> {
    type Target = Events;
    fn deref(&self) -> &Events {
        &self.guard
    }
}

impl std::ops::DerefMut for Stored<'_> {
    fn deref_mut(&mut self) -> &mut Events {
        &mut self.guard
    }
}

struct Events {
    store: Store,
    /// Gone once the daemon stops: subscribers then end after the last event.
    bus: Option<broadcast::Sender<Event>>,
    /// What the sessions said and did, not written yet (agent, name, data, activity): written
    /// together when the daemon's loop turns, and before anything else reads or writes the store.
    said: Vec<(String, String, Value, bool)>,
}

/// A subscriber's place in the stream: every event after `last`, from the store then live.
struct Subscription {
    live: broadcast::Receiver<Event>,
    last: u64,
}

/// Starts the link with `key`, where `daemon.toml` says it listens, and keeps it as the daemon's
/// (or, when it could not start, why). Called at the daemon's start with remote on, and when the
/// user turns remote on.
pub(crate) fn start_link(
    daemon: &Arc<Daemon>,
    key: flottille_link::MachineKey,
) -> std::result::Result<(), String> {
    // Held weakly: the daemon holds the link, which must not hold the daemon.
    let emitting = Arc::downgrade(daemon);
    let emit: crate::link::Emit = Arc::new(move |name: &str, data: Value| {
        let Some(daemon) = emitting.upgrade() else {
            return;
        };
        // Values of all machines taken from the hub: each setting says its own change too.
        if name == "settings.shared_changed" {
            let changed: Vec<String> =
                serde_json::from_value(data["names"].clone()).unwrap_or_default();
            crate::all_settings::applied(&daemon, &changed);
            return;
        }
        // Values of all machines the hub does not keep: this machine's own from now on.
        if name == crate::hub_session::KEPT_HERE {
            let values = serde_json::from_value(data["values"].clone()).unwrap_or_default();
            crate::all_settings::kept_here(&daemon, values);
            return;
        }
        if let Err(error) = daemon.emit(name, data) {
            eprintln!("flottille daemon: the event {name} was not stored: {error}");
        }
    });
    let link = crate::link::start(
        &daemon.paths,
        key,
        daemon.stopping.subscribe(),
        emit,
        Arc::downgrade(daemon),
    );
    daemon.set_link(Some(link.clone()));
    link.map(|_| ())
}

impl Daemon {
    /// The link to the other machines: none while remote is off, the reason when it could not
    /// start.
    pub fn link(&self) -> Option<std::result::Result<Arc<crate::link::Remote>, String>> {
        self.remote.read().unwrap().clone()
    }

    pub(crate) fn set_link(
        &self,
        link: Option<std::result::Result<Arc<crate::link::Remote>, String>>,
    ) {
        *self.remote.write().unwrap() = link;
    }

    /// A daemon over its store and projects, its tools served on `port`.
    pub fn new(
        paths: &Paths,
        store: Store,
        projects: Projects,
        port: u16,
        bus: Option<broadcast::Sender<Event>>,
    ) -> Daemon {
        let provider_models = store.all_provider_models().unwrap_or_else(|error| {
            eprintln!("flottille daemon: reading the providers' models: {error}");
            HashMap::new()
        });
        let provider_limits = crate::providers::limits_kept(&store);
        Daemon {
            paths: paths.clone(),
            started: Instant::now(),
            events_unreadable: std::sync::atomic::AtomicBool::new(false),
            events: Lock::named(
                "store",
                Events {
                    store,
                    bus,
                    said: Vec::new(),
                },
            ),
            projects: Lock::named("projects", projects),
            preparing: Lock::named("preparing", HashSet::new()),
            removing_workspaces: Lock::named("removing_workspaces", HashSet::new()),
            waiting_removals: Lock::named("waiting_removals", HashMap::new()),
            started_at: flottille_core::store::now_ms(),
            landing: tokio::sync::Mutex::new(()),
            making_projects: tokio::sync::Mutex::new(()),
            notifying: std::sync::Mutex::new(()),
            doing: Default::default(),
            work: Default::default(),
            removing_projects: Lock::named("removing_projects", HashSet::new()),
            removing: Lock::named("removing", HashMap::new()),
            step_outputs: Lock::named("step_outputs", HashMap::new()),
            agents: Live::default(),
            bots: Default::default(),
            reactions: Default::default(),
            mcp: mcp::Server::new(port),
            services: crate::services::Live::default(),
            notes: deliveries::Notes::default(),
            waiting_provider: Lock::named("waiting_provider", HashSet::new()),
            incidents: crate::incidents::Incidents::default(),
            judge_chose_none: Lock::named("judge_chose_none", None),
            compactions: crate::compaction::Live::default(),
            filled: crate::filled::Live::default(),
            provider_models: Lock::named("provider_models", provider_models),
            provider_limits: Lock::named("provider_limits", provider_limits),
            shared_connections: std::sync::Mutex::new(extensions::shared_connection_names(paths)),
            launching: Lock::named("launching", HashMap::new()),
            opening: Lock::named("opening", HashSet::new()),
            forges: forge::Forges::default(),
            kept_tickets: crate::reads::Kept::default(),
            kept_searches: crate::reads::Kept::default(),
            items: items::Items::default(),
            kept_issues: crate::reads::Kept::default(),
            kept_contains: std::sync::Mutex::default(),
            developer: developer::Log::open(paths),
            timings: crate::timings::Timings::new(paths, developer::timings(paths)),
            inactive_checked: AtomicU64::new(0),
            quota_resumed: AtomicU64::new(0),
            quota_read: AtomicU64::new(0),
            memory_cut: AtomicU64::new(0),
            routine_due: AtomicU64::new(0),
            unanswered: Default::default(),
            phone: crate::phone::Phone::default(),
            vault: crate::vault::Keyring::open(paths),
            extensions: extensions::Live::default(),
            watch: Arc::default(),
            turns: Default::default(),
            aside: Arc::default(),
            sandbox: std::sync::Mutex::default(),
            remote: std::sync::RwLock::new(None),
            updates: crate::updates::Live::default(),
            whatsnew: crate::whatsnew::Live::default(),
            presence: crate::presence::Presences::open(paths),
            rings: crate::rings::Rings::new(paths),
            uploads: crate::uploads::Uploads::default(),
            stopping: watch::Sender::new(false),
            asked_to_stop: watch::Sender::new(false),
            closed: watch::Sender::new(false),
        }
    }

    /// Asks the daemon to stop, as `daemon.stop` does.
    pub fn stop(&self) {
        self.asked_to_stop.send_replace(true);
    }

    /// Becomes true when the daemon stops.
    pub fn stopping(&self) -> watch::Receiver<bool> {
        self.stopping.subscribe()
    }

    /// Whether the daemon stops: only the bots that compact before it goes are served.
    pub fn is_stopping(&self) -> bool {
        *self.stopping.borrow()
    }

    /// Stores the event and hands it to the subscribers under one lock, so that they see the
    /// events in the order of their numbers.
    #[track_caller]
    pub fn emit(&self, name: &str, data: Value) -> Result<Event> {
        let data = match ASKED_BY.try_with(Arc::clone) {
            Ok(asked) => naming(data, &asked.device),
            Err(_) => data,
        };
        let events = self.stored();
        let event = self.in_store(|| events.store.append_event(name, data))?;
        self.developer.event(&event);
        if let Some(bus) = &events.bus {
            let _ = bus.send(event.clone());
        }
        Ok(event)
    }

    /// The events from now on, as they come; `None` once the daemon stops.
    #[track_caller]
    pub fn live(&self) -> Option<broadcast::Receiver<Event>> {
        Some(self.events.lock().unwrap().bus.as_ref()?.subscribe())
    }

    /// Reads the store.
    #[track_caller]
    pub fn read<T>(
        &self,
        read: impl FnOnce(&Store) -> flottille_core::Result<T>,
    ) -> flottille_core::Result<T> {
        let events = self.stored();
        self.in_store(|| read(&events.store))
    }

    /// Writes the store, the change and its event (when it has one), then hands the event to the
    /// subscribers, under the same lock as `emit`: no other read or write of the daemon comes
    /// between what `write` reads and what it writes. The lock is not an SQL transaction: each
    /// statement is committed as it runs, and several are whole only in a store method that opens
    /// a transaction of its own.
    #[track_caller]
    pub fn write<T, E: Into<Option<Event>>>(
        &self,
        write: impl FnOnce(&mut Store) -> flottille_core::Result<(T, E)>,
    ) -> flottille_core::Result<T> {
        self.written(true, write)
    }

    /// `write`, the event left out of the developer log when a line of it says more already. The
    /// subscribers see it all the same.
    #[track_caller]
    pub fn write_unlogged<T, E: Into<Option<Event>>>(
        &self,
        write: impl FnOnce(&mut Store) -> flottille_core::Result<(T, E)>,
    ) -> flottille_core::Result<T> {
        self.written(false, write)
    }

    #[track_caller]
    fn written<T, E: Into<Option<Event>>>(
        &self,
        logged: bool,
        write: impl FnOnce(&mut Store) -> flottille_core::Result<(T, E)>,
    ) -> flottille_core::Result<T> {
        let mut events = self.stored();
        let (value, event) = self.in_store(|| write(&mut events.store))?;
        self.publish_beside(&mut events);
        if let Some(event) = event.into() {
            if logged {
                self.developer.event(&event);
            }
            if let Some(bus) = &events.bus {
                let _ = bus.send(event);
            }
        }
        Ok(value)
    }

    /// Hands the subscribers what a change wrote beside the event it returned, which comes after.
    fn publish_beside(&self, events: &mut Events) {
        for event in events.store.beside() {
            self.developer.event(&event);
            if let Some(bus) = &events.bus {
                let _ = bus.send(event);
            }
        }
    }

    /// Writes the store as `write` does, for a change with several events.
    #[track_caller]
    pub fn write_all<T>(
        &self,
        write: impl FnOnce(&mut Store) -> flottille_core::Result<(T, Vec<Event>)>,
    ) -> flottille_core::Result<T> {
        let mut events = self.stored();
        let (value, written) = self.in_store(|| write(&mut events.store))?;
        self.publish_beside(&mut events);
        for event in &written {
            self.developer.event(event);
        }
        if let Some(bus) = &events.bus {
            for event in written {
                let _ = bus.send(event);
            }
        }
        Ok(value)
    }

    /// An event of what a session says or does, written with those that come before the daemon's
    /// loop turns again: a stream costs a commit, so an `fsync`, for each turn, not for each of
    /// its pieces, and another client waits one commit, not a backlog of them. Measured on a busy
    /// disk, one commit a piece put the pieces seconds behind, and `agent.list` with them (#903).
    ///
    /// A read that finds the queue full commits it, `fsync` included: the lock report then names
    /// that reader as the one who held the store, not the stream.
    pub fn say(self: &Arc<Self>, agent: &str, name: &str, mut data: Value, activity: bool) {
        crate::compaction::hush(self, agent, &mut data);
        let mut events = self.events.lock().unwrap();
        events
            .said
            .push((agent.to_owned(), name.to_owned(), data, activity));
        // A queue of more than one entry always has its flush task scheduled: the first entry
        // scheduled it, and only a commit empties the queue.
        if events.said.len() > 1 {
            return;
        }
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => {
                let daemon = Arc::clone(self);
                runtime.spawn(async move { drop(daemon.stored()) });
            }
            Err(_) => self.write_said(&mut events),
        }
    }

    /// The store, what the sessions said written first: nothing reads or writes it before what
    /// was said before.
    #[track_caller]
    fn stored(&self) -> Stored<'_> {
        // Measured for a request being served while timings are recorded: what it waited for the
        // lock, and how long it held it.
        let asked = (self.timings.on() && crate::timings::measuring()).then(Instant::now);
        let mut events = self.events.lock().unwrap();
        let since = asked.map(|asked| {
            let taken = Instant::now();
            crate::timings::add(crate::timings::Part::LockWait, taken - asked);
            taken
        });
        self.write_said(&mut events);
        Stored {
            guard: events,
            since,
        }
    }

    /// `query`, its time added to the store's of the request being served, which what it writes
    /// marks served when it is served once.
    fn in_store<T>(&self, query: impl FnOnce() -> T) -> T {
        let asked = asked();
        let served = asked.as_ref().and_then(|asked| asked.served.as_ref());
        let command = COMMAND.try_with(String::clone).ok();
        let query = || flottille_core::store::doing(command.as_deref(), query);
        let query = || flottille_core::store::serving(served, query);
        if !self.timings.on() {
            return query();
        }
        let began = Instant::now();
        let value = query();
        crate::timings::add(crate::timings::Part::Store, began.elapsed());
        value
    }

    /// The lengths of the queues: what the sessions said not written yet, and the events not
    /// read yet by the slowest subscriber.
    pub fn queues(&self) -> (usize, usize) {
        let events = self.events.lock().unwrap();
        (
            events.said.len(),
            events.bus.as_ref().map_or(0, |bus| bus.len()),
        )
    }

    fn write_said(&self, events: &mut Events) {
        if events.said.is_empty() {
            return;
        }
        let said = std::mem::take(&mut events.said);
        let (store, bus) = (&mut events.store, &events.bus);
        let publish = |event: Event| {
            self.developer.event(&event);
            if let Some(bus) = bus {
                let _ = bus.send(event);
            }
        };
        match store.append_agent_events(&said) {
            Ok(written) => written.into_iter().for_each(publish),
            Err(error) => {
                // One piece the store refuses must not take the others with it: each on its own,
                // and only the refused one is lost.
                let mut lost = Vec::new();
                for (agent, name, data, activity) in said {
                    match store.append_agent_event(&agent, &name, data, activity) {
                        Ok(event) => publish(event),
                        Err(_) => lost.push(agent),
                    }
                }
                lost.sort();
                let count = lost.len();
                lost.dedup();
                eprintln!(
                    "flottille daemon: what the sessions said: {error}; written one by one, \
                     {count} lost (agents {})",
                    lost.join(", ")
                );
            }
        }
    }

    /// Holds the store's lock for `held`, on the calling thread, which does nothing else
    /// meanwhile: a daemon stuck as a deadlock leaves it, for the tests of the watchdog and of
    /// `daemon stop` (`sweep::call`, `test.hold`).
    pub fn hold_store(&self, held: Duration) {
        let _store = self.events.lock().unwrap();
        std::thread::sleep(held);
    }

    /// Takes the store's lock again while it holds it, as the deadlock of #2102 did: for the
    /// tests of the watchdog, which ends such a daemon.
    pub fn deadlock(&self) {
        let _store = self.events.lock().unwrap();
        let _again = self.events.lock().unwrap();
    }

    /// `hold_store`, saying on `holding` once the lock is held.
    pub fn hold_store_then(&self, held: Duration, holding: tokio::sync::oneshot::Sender<()>) {
        let _store = self.events.lock().unwrap();
        let _ = holding.send(());
        std::thread::sleep(held);
    }

    fn subscribe(&self, after: Option<u64>) -> Result<Subscription> {
        let events = self.stored();
        let bus = events.bus.as_ref().ok_or("Flottille is stopping")?;
        // Subscribed before the store is read: an event stored meanwhile comes both ways and the
        // number drops the second copy, none falls between the two.
        let live = bus.subscribe();
        let last = match after {
            Some(after) => after,
            None => events.store.last_seq()?,
        };
        Ok(Subscription { live, last })
    }

    fn events_after(&self, after: u64) -> Result<Vec<Event>> {
        if self.events_unreadable.load(Ordering::SeqCst) {
            return Err("the events could not be read (test.lose_events)".into());
        }
        Ok(self.stored().store.events_after(after, PAGE)?)
    }

    /// From now on the stored events read as failing, as a store that cannot be read does.
    pub fn lose_events(&self) {
        self.events_unreadable.store(true, Ordering::SeqCst);
    }
}

/// The file (device, inode) the socket path leads to now.
fn socket_identity(socket: &std::path::Path) -> std::io::Result<(u64, u64)> {
    let metadata = std::fs::symlink_metadata(socket)?;
    Ok((metadata.dev(), metadata.ino()))
}

/// What the socket path leads to, against the socket the daemon bound.
#[derive(Debug, PartialEq)]
enum Socket {
    Ours,
    /// Absent, or another file now: nobody can reach this daemon.
    Gone,
    /// Not known: one failed `lstat` is no reason to stop the user's agents.
    Unknown,
}

fn judge(seen: std::io::Result<(u64, u64)>, ours: (u64, u64)) -> Socket {
    match seen {
        Ok(identity) if identity == ours => Socket::Ours,
        Ok(_) => Socket::Gone,
        Err(error) if error.kind() == ErrorKind::NotFound => Socket::Gone,
        Err(_) => Socket::Unknown,
    }
}

async fn serve(
    paths: &Paths,
    store: Store,
    projects: Projects,
    machine_key: Option<flottille_link::MachineKey>,
    updated: bool,
) -> Result<()> {
    let socket = paths.socket();
    // Holding the lock, a socket already there is one a dead daemon left.
    match std::fs::remove_file(&socket) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
        _ => {}
    }
    let listener = UnixListener::bind(&socket)?;
    std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(RUNTIME_FILE))?;
    let ours = socket_identity(&socket)?;
    // This machine only, on a port of the system's choosing.
    let tools = TcpListener::bind(("127.0.0.1", 0)).await?;
    let (bus, _) = broadcast::channel(1024);
    let daemon = Arc::new(Daemon::new(
        paths,
        store,
        projects,
        tools.local_addr()?.port(),
        Some(bus),
    ));
    watchdog::start(&daemon.watch, paths.sessions())?;
    let working = Arc::downgrade(&daemon);
    crate::pushed::work_is(Box::new(move || {
        let Some(daemon) = working.upgrade() else {
            return Vec::new();
        };
        let projects = daemon.projects.lock().unwrap().clone();
        let work = daemon.read(|store| Ok(work_folders(&projects, Some(store))));
        work.unwrap_or_default()
    }));
    // Before any git runs where an agent writes: what each such folder is a copy of.
    let holder = Arc::downgrade(&daemon);
    crate::git::held::find(Box::new(move |dir| match holder.upgrade() {
        Some(daemon) => crate::workspaces::copy_of(&daemon, dir),
        None => Ok(None),
    }));
    // What came in chunks to a daemon that stopped waits for no message any more.
    crate::uploads::clear(&daemon);
    // Read before anything is served: a command taken from here is this daemon's, not one cut.
    let cut = daemon.read(|store| store.begun_commands())?;
    if let Some(key) = machine_key
        && let Err(why) = start_link(&daemon, key)
    {
        eprintln!("flottille daemon: the link is not up: {why}");
    }
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut child_ended = signal(SignalKind::child())?;
    let mut stop_requested = daemon.asked_to_stop.subscribe();
    // A runtime folder removed under the daemon leaves nobody able to reach it, or to ask it to
    // stop: it ends itself.
    let mut socket_check =
        tokio::time::interval_at(tokio::time::Instant::now() + SOCKET_CHECK, SOCKET_CHECK);
    daemon.emit(
        "daemon.started",
        json!({"version": VERSION, "pid": std::process::id()}),
    )?;
    eprintln!(
        "flottille daemon {VERSION} listening on {}",
        socket.display()
    );
    // The vault's values are masked before an agent can say one; a keyring that waits for the
    // user to unlock it holds the start back a little, then goes on on its own.
    let loading = daemon.clone();
    let loading = tokio::spawn(async move { crate::vault::load(&loading).await });
    let _ = tokio::time::timeout(VAULT_LOAD, loading).await;
    // What a daemon that died left running is ended before anything tries a service or starts a
    // run: a resumed setup step would find a leftover server answering, and take it for one
    // started outside Flottille.
    runs::settle_at_start(&daemon).await;
    runs::tell_guarded_at_start(&daemon);
    // Before any launch comes: a project whose removal was cut may have no folder.
    crate::travelled::remove_left(&daemon);
    // Before a setup is resumed or a brief sent: an allowed launch of another machine cut while it
    // was set up never starts.
    crate::launches::interrupted_at_start(&daemon);
    workspaces::resume_at_start(&daemon);
    agents::settle_at_start(&daemon);
    // Before a bot's process starts: a bot of before ran in a project's checkout.
    crate::bots::settle(&daemon);
    crate::bots::settle_accounts(&daemon);
    crate::bots::give_own_faces(&daemon);
    crate::bots::move_faces(&daemon);
    crate::bot_face::keep_all(&daemon);
    tree::brief_at_start(&daemon);
    crate::subscriptions::resume_at_start(&daemon);
    crate::bot_handoff::settle_at_start(&daemon);
    approvals::settle_at_start(&daemon);
    approvals::reword_at_start(&daemon);
    projects::migrate_files(&daemon);
    // The drafts whose session or project went while no daemon ran, and their pictures.
    let sweeping = daemon.clone();
    let _ = crate::timings::spawn_blocking(move || crate::drafts::sweep_orphans(&sweeping)).await;
    // Before the agents' tools are served: a call would start a connection's server.
    extensions::close_left_at_start(&daemon).await;
    let picking = daemon.clone();
    // Files written: off the daemon's workers.
    let _ = crate::timings::spawn_blocking(move || providers::pick_judge(&picking)).await;
    tokio::spawn(mcp::serve(daemon.clone(), tools, daemon.closed.subscribe()));
    // Once the tools are served: what they launch is an agent's, which reaches them.
    tokio::spawn(extensions::resume_commands(daemon.clone(), cut));
    // Once the tools are served: a run started again is an agent's, which reaches them.
    tokio::spawn(runs::after_stop_at_start(daemon.clone(), updated));
    tokio::spawn(sweep::run(daemon.clone(), daemon.stopping.subscribe()));
    tokio::spawn(crate::timings::sample(daemon.clone()));
    crate::incidents::resume(&daemon);
    tokio::spawn(crate::notifications::run(
        daemon.clone(),
        daemon.stopping.subscribe(),
    ));
    tokio::spawn(crate::memory::run(
        daemon.clone(),
        daemon.stopping.subscribe(),
    ));
    tokio::spawn(crate::memory_writer::run(
        daemon.clone(),
        daemon.stopping.subscribe(),
    ));
    tokio::spawn(crate::blocked::run(
        daemon.clone(),
        daemon.stopping.subscribe(),
    ));
    tokio::spawn(crate::task_doing::run(
        daemon.clone(),
        daemon.stopping.subscribe(),
    ));
    tokio::spawn(crate::project_work::run(
        daemon.clone(),
        daemon.stopping.subscribe(),
    ));
    tokio::spawn(crate::subject::run(
        daemon.clone(),
        daemon.stopping.subscribe(),
    ));
    tokio::spawn(crate::updates::watch(
        daemon.clone(),
        daemon.stopping.subscribe(),
    ));
    tokio::spawn(crate::whatsnew::watch(daemon.clone()));
    tokio::spawn(crate::bots::run(
        daemon.clone(),
        daemon.stopping.subscribe(),
    ));
    crate::models::check(&daemon);
    crate::inactive::check(&daemon);
    crate::quota::check(&daemon);
    crate::routines::check(&daemon);
    crate::unanswered::check(&daemon);
    crate::listens::refresh(&daemon);

    let mut connections = JoinSet::new();
    let reason = loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => match started_by_an_agent(&stream, std::process::id()) {
                    Some(pid) => {
                        eprintln!(
                            "flottille daemon: refused a client started by an agent (pid {pid})"
                        );
                        connections.spawn(refuse(stream, REFUSED_CLIENT));
                    }
                    None => {
                        connections.spawn(welcome(daemon.clone(), stream));
                    }
                },
                Err(error) => eprintln!("flottille daemon: accept: {error}"),
            },
            Some(_) = connections.join_next(), if !connections.is_empty() => {}
            _ = stop_requested.wait_for(|stopping| *stopping) => break "request",
            _ = child_ended.recv() => children::reap_strays(),
            _ = socket_check.tick() => {
                if judge(socket_identity(&socket), ours) == Socket::Gone {
                    break "socket";
                }
                // `/proc`'s list of children may miss one that changed while it was read.
                children::reap_strays();
            }
            _ = terminate.recv() => break "signal",
            _ = interrupt.recv() => break "signal",
        }
    };

    drop(listener);
    // Not the socket of another daemon that took the path since.
    if judge(socket_identity(&socket), ours) == Socket::Ours {
        std::fs::remove_file(&socket)?;
    }
    // The bots that compact before it goes (`docs/bots.md`, "Its compaction"): everything else
    // stops first, and a client that finds the daemon meanwhile waits for it, told why.
    let bots = crate::compaction::bot::picked_at_stop(&daemon);
    if !bots.is_empty() {
        mark_finishing(&daemon.paths);
    }
    if let Some(Ok(remote)) = daemon.link() {
        remote.close().await;
    }
    // Nothing more is taken: the connections, the sweep, the routines and the hub's session end,
    // and the MCP server serves those bots alone.
    daemon.stopping.send_replace(true);
    crate::listens::stopping().await;
    workspaces::stop_waiting(&daemon);
    agents::stop_all_but(&daemon, &bots).await;
    runs::stop_all(&daemon).await;
    extensions::stop_all(&daemon).await;
    // Said once what it ran ended (`run.ended` comes before it).
    daemon.emit("daemon.stopping", json!({"reason": reason}))?;
    // A second signal ends the wait at once.
    crate::compaction::bot::at_stop(&daemon, &bots, async {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
    })
    .await;
    agents::stop_all(&daemon).await;
    wind_down(&daemon, &mut connections).await?;
    let _ = std::fs::remove_file(daemon.paths.finishing());
    eprintln!("flottille daemon stopped ({reason})");
    Ok(())
}

/// There, with the daemon's pid, while it lets its bots compact before it goes: a client waits for
/// it rather than give up (`Client::connect_or_start_while`).
fn mark_finishing(paths: &Paths) {
    if let Err(error) = std::fs::write(paths.finishing(), format!("{}\n", std::process::id())) {
        eprintln!("flottille daemon: cannot mark that it is finishing: {error}");
    }
}

/// Tells the subscribers and the connections the daemon stops, waits for them `GRACE` at most,
/// and commits what the sessions said meanwhile.
async fn wind_down(daemon: &Arc<Daemon>, connections: &mut JoinSet<()>) -> Result<()> {
    daemon.events.lock().unwrap().bus = None;
    daemon.stopping.send_replace(true);
    daemon.closed.send_replace(true);
    let _ = tokio::time::timeout(GRACE, async {
        while connections.join_next().await.is_some() {}
    })
    .await;
    // What was said while they ended: the flush task may never run, the runtime ends with this.
    drop(daemon.stored());
    Ok(())
}

/// The pid of a client that descends from the daemon, `daemon_pid`. Everything the daemon starts is an agent,
/// a command of one, or a program of the daemon's own (git, a forge's command line, a provider's
/// `--version`), and none of them is a client of the daemon: such a client was started by an
/// agent. A client whose ancestry cannot be read is refused too.
fn started_by_an_agent(stream: &UnixStream, daemon_pid: u32) -> Option<u32> {
    let pid = client_of(stream);
    children::descends_from(pid, daemon_pid).then_some(pid)
}

/// The pid of the client of `stream`, 0 when it is not known.
fn client_of(stream: &UnixStream) -> u32 {
    stream
        .peer_cred()
        .ok()
        .and_then(|credentials| credentials.pid())
        .and_then(|pid| u32::try_from(pid).ok())
        .unwrap_or(0)
}

/// Serves a client that does not descend from this daemon, unless it comes from what a run of a
/// daemon before it left open (`children::left_by_a_run`), read off the runtime's thread.
async fn welcome(daemon: Arc<Daemon>, stream: UnixStream) {
    let pid = client_of(&stream);
    let state = daemon.paths.state.clone();
    let reading = crate::timings::spawn_blocking(move || children::left_by_a_run(pid, &state));
    if let Ok(Ok(true)) = tokio::time::timeout(READING, reading).await {
        eprintln!("flottille daemon: refused a client of what a run left open (pid {pid})");
        return refuse(stream, REFUSED_LEFT).await;
    }
    connection(daemon, stream).await;
}

/// Answers each request of a refused client with the refusal `why`, until it leaves or `REFUSED_FOR`
/// ends: nothing it sends is done, and it reads why rather than a closed connection.
async fn refuse(stream: UnixStream, why: &str) {
    let (read, mut write) = stream.into_split();
    let mut lines = BufReader::new(read).lines();
    let _ = tokio::time::timeout(REFUSED_FOR, async {
        while let Ok(Some(line)) = lines.next_line().await {
            let id = serde_json::from_str::<Value>(&line)
                .ok()
                .and_then(|request| request.get("id")?.as_str().map(str::to_owned));
            let answer = Message::error(id, "refused", why);
            let mut line = serde_json::to_vec(&answer).expect("a message is always JSON");
            line.push(b'\n');
            if write.write_all(&line).await.is_err() {
                break;
            }
        }
    })
    .await;
}

/// A request a device signed, checked, served on `stream` as one of a local client's: what its
/// serving emits names its member, `asked.device`.
/// Boxed, its type named: a connection carries requests that end up here.
pub(crate) fn served_for(
    daemon: Arc<Daemon>,
    stream: UnixStream,
    asked: Asked,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> {
    Box::pin(ASKED_BY.scope(Arc::new(asked), connection(daemon, stream)))
}

/// Writes `line` to a client, `TimedOut` once it took nothing for `wait`: a slow client that still
/// reads is waited for, one that reads no more is not.
async fn write_line(
    write: &mut OwnedWriteHalf,
    line: &[u8],
    wait: Duration,
) -> std::io::Result<()> {
    let mut left = line;
    while !left.is_empty() {
        let written = tokio::time::timeout(wait, write.write(left)).await??;
        if written == 0 {
            return Err(ErrorKind::WriteZero.into());
        }
        left = &left[written..];
    }
    Ok(())
}

async fn connection(daemon: Arc<Daemon>, stream: UnixStream) {
    let asked_by = ASKED_BY.try_with(Arc::clone).ok();
    // Which client this is, read once timings are recorded (`timings::client_of`).
    let peer = stream
        .peer_cred()
        .ok()
        .and_then(|credentials| credentials.pid())
        .and_then(|pid| u32::try_from(pid).ok());
    let mut client: Option<&'static str> = None;
    let named = Arc::new(watchdog::Client {
        pid: peer,
        device: asked_by.as_ref().map(|asked| asked.device.clone()),
    });
    // The last method it asked: the log says it when the client is let go.
    let mut last_asked = String::new();
    daemon.timings.connections.fetch_add(1, Ordering::Relaxed);
    // A watch carried to another machine whose link dropped ends the connection: its client
    // resumes it after the last event it saw.
    let (dropped, mut watch_dropped) = mpsc::channel::<()>(1);
    let (read, mut write) = stream.into_split();
    let (out, mut outgoing) = mpsc::channel::<Message>(256);
    let timed = daemon.clone();
    let wait = crate::test_time::tuned("FLOTTILLE_TEST_CLIENT_WAIT_MS", CLIENT_WAIT);
    // Whether it ended because the client stopped reading.
    let writer = tokio::spawn(async move {
        while let Some(message) = outgoing.recv().await {
            let mut line = serde_json::to_vec(&message).expect("a message is always JSON");
            line.push(b'\n');
            if let Some(event) = &message.event
                && timed.timings.on()
            {
                timed.timings.event(&event.name, line.len());
            }
            if let Err(error) = write_line(&mut write, &line, wait).await {
                return error.kind() == ErrorKind::TimedOut;
            }
        }
        false
    });

    let mut lines = BufReader::new(read).lines();
    let mut stopping = daemon.stopping.subscribe();
    let mut subscriptions = JoinSet::new();
    // The requests carried to a machine: ended with the connection, so that a watch carried does
    // not outlive its client (its stream to the other machine closes, and that machine ends its
    // subscription).
    let mut carried = JoinSet::new();
    // The workspaces this connection watches: their forges are read again while it stays open.
    let mut watched: HashMap<(String, String), forge::Watch> = HashMap::new();
    // Held while this connection is a window's.
    let mut window: Option<items::Window> = None;
    // This connection's presence, once it said it: dropped with the connection.
    let mut presence: Option<crate::presence::Hold> = None;
    // This connection's hold on the update (`update.hold`): let go with it.
    let mut update_hold: Option<crate::updates::Hold> = None;
    let client_left = loop {
        let line = tokio::select! {
            line = lines.next_line() => line,
            _ = stopping.wait_for(|stopping| *stopping) => break false,
            _ = watch_dropped.recv() => break true,
            // Nothing can be written to it any more: it stopped reading, or it left.
            _ = out.closed() => break true,
            Some(_) = carried.join_next(), if !carried.is_empty() => continue,
            // A watch that ended while its client stays (its events could not be read) ends the
            // connection: a client never waits on a watch that sends nothing more, it watches
            // again after its last event (#2143).
            Some(_) = subscriptions.join_next(), if !subscriptions.is_empty() => break true,
        };
        let Ok(Some(line)) = line else { break true };
        // A request a client signed for a machine it names (`docs/remote.md`, "Requests from
        // another machine's clients"): carried, never served here as it is. Never on a
        // connection serving another machine's client, which carries one request of its own.
        if asked_by.is_none()
            && line.contains("\"machine\"")
            && let Ok(Value::Object(request)) = serde_json::from_str::<Value>(&line)
            && request.contains_key("machine")
        {
            let request = Value::Object(request);
            if let Some(method) = request["signed"]["method"].as_str()
                && flottille_protocol::class(method).is_some()
            {
                method.clone_into(&mut last_asked);
            }
            let timed = (daemon.timings.on() && request["signed"]["method"] != "events.watch")
                .then(|| {
                    let method = request["signed"]["method"].as_str().unwrap_or_default();
                    let client =
                        *client.get_or_insert_with(|| crate::timings::client_of(peer, false));
                    crate::timings::Request::begin(method, client, crate::timings::hop_of(&request))
                });
            let (daemon, out, dropped) = (daemon.clone(), out.clone(), dropped.clone());
            carried.spawn(async move {
                let timings = daemon.clone();
                let carried = crate::link::forward(daemon, request, out).await;
                if let Some(timed) = timed {
                    timings
                        .timings
                        .request(timed.carried(), &Message::default());
                }
                if carried {
                    // Full: it is said already.
                    let _ = dropped.try_send(());
                }
            });
            continue;
        }
        let request = match serde_json::from_str::<Request>(&line) {
            Ok(request) => request,
            Err(error) => {
                let _ = out
                    .send(Message::error(None, "invalid-request", error.to_string()))
                    .await;
                continue;
            }
        };
        // Whatever module its prefix leads to, a method the catalogue leaves out is unknown: the
        // daemon answers no method without a class (`docs/remote.md`, "Roles").
        if flottille_protocol::class(&request.method).is_none() {
            let answer = match flottille_protocol::gone(&request.method) {
                Some(why) => crate::projects::Failure::refused(why).answer(Some(request.id)),
                None => {
                    let message = format!("unknown method `{}`", request.method);
                    Message::error(Some(request.id), code::UNKNOWN_METHOD, message)
                }
            };
            let _ = out.send(answer).await;
            continue;
        }
        request.method.clone_into(&mut last_asked);
        // A window's presence belongs to the connection that tells it: it goes with it.
        if request.method == "presence.set" {
            let answer = match serde_json::from_value::<crate::presence::Presence>(request.params) {
                Ok(said) => {
                    match &presence {
                        Some(hold) => hold.set(said),
                        None => presence = Some(crate::presence::Hold::new(&daemon, said)),
                    }
                    Message::result(request.id, serde_json::json!({}))
                }
                Err(error) => crate::projects::Failure::new("invalid-params", error.to_string())
                    .answer(Some(request.id)),
            };
            if out.send(answer).await.is_err() {
                break true;
            }
            continue;
        }
        let timed = daemon.timings.on().then(|| {
            let client =
                *client.get_or_insert_with(|| crate::timings::client_of(peer, asked_by.is_some()));
            let hop = asked_by.as_ref().and_then(|asked| {
                crate::timings::hop_of(&serde_json::from_str(&asked.signed).unwrap_or_default())
            });
            crate::timings::Request::begin(&request.method, client, hop)
        });
        match request.method.as_str() {
            // A `local` method, which a request carried from another machine is refused: such a
            // request takes no hold.
            "update.hold" if update_hold.is_none() && asked_by.is_none() => {
                update_hold = Some(crate::updates::Hold::take(&daemon));
            }
            "update.release" => update_hold = None,
            _ => {}
        }
        if request.method == "workspace.forge"
            && let Ok(asked) = serde_json::from_value::<WorkspaceForge>(request.params.clone())
            && asked.watch
            && !watched.contains_key(&(asked.project.clone(), asked.name.clone()))
            && let Ok(Some(workspace)) =
                daemon.read(|store| store.workspace(&asked.project, &asked.name))
        {
            let watch = forge::watch(&daemon, &workspace);
            watched.insert((asked.project, asked.name), watch);
        }
        if request.method == "events.watch"
            && let Ok(WatchParams {
                forge: Some([project, name]),
                ..
            }) = serde_json::from_value::<WatchParams>(request.params.clone())
            && !watched.contains_key(&(project.clone(), name.clone()))
            && let Ok(Some(workspace)) = daemon.read(|store| store.workspace(&project, &name))
        {
            let watch = forge::watch(&daemon, &workspace);
            watched.insert((project, name), watch);
        }
        if request.method == "events.watch"
            && window.is_none()
            && let Ok(asked) = serde_json::from_value::<WatchParams>(request.params.clone())
            && asked.client.as_deref() == Some("window")
        {
            window = Some(items::window(&daemon));
        }
        // They run git or a provider's `--version`, wait on an agent's task or start what an
        // approval allows: answered by a task of their own, the connection goes on.
        if [
            "workspace.",
            "agent.",
            "bot.",
            "approval.",
            "draft.",
            "test.",
            "provider.",
            "run.",
            "service.",
            "items.",
            "done.",
            "vault.",
            "follow.",
            "key.",
            "remote.",
            "tunnel.",
            "whatsnew.",
            "signin.",
            "client.",
        ]
        .iter()
        .any(|prefix| request.method.starts_with(prefix))
            || [
                "project.show",
                "project.detect",
                "project.add",
                "project.place",
                "project.create",
                "project.remove",
                "project.removal",
                "project.repositories",
                "project.add_repository",
                "project.remove_repository",
                "project.settings",
                "project.programs",
                "project.set_settings",
                "project.ticket",
                "project.commit_checks",
                "project.set_commit_checks",
                "project.progress",
                "project.work",
                "task.run",
                "routine.run",
                "developer.report_issues",
                // They read from git whether each entry is stale.
                "memory.list",
                "memory.show",
            ]
            .contains(&request.method.as_str())
            || extensions::answers(&request.method)
        {
            let (daemon, out) = (daemon.clone(), out.clone());
            let (asked, method) = (request.id.clone(), request.method.clone());
            let watch = daemon.watch.clone();
            let served = watchdog::Served::request(&method, &named);
            let member = asked_by.clone();
            tokio::spawn(answering_for(watch, served, asked_by.clone(), async move {
                let timings = daemon.clone();
                let serving = async move {
                    let answer = if request.method.starts_with("agent.") {
                        agents::call(daemon, &request.method, request.params).await
                    } else if request.method.starts_with("bot.") {
                        crate::bots::call(daemon, &request.method, request.params).await
                    } else if request.method.starts_with("approval.") {
                        approvals::call(daemon, &request.method, request.params).await
                    } else if request.method.starts_with("draft.") {
                        crate::drafts::answer(daemon, &request.method, request.params).await
                    } else if request.method.starts_with("run.") {
                        run_methods::call(daemon, &request.method, request.params).await
                    } else if request.method.starts_with("service.") {
                        crate::services::call(daemon, &request.method, request.params).await
                    } else if request.method.starts_with("vault.") {
                        crate::vault::call(daemon, &request.method, request.params).await
                    } else if request.method.starts_with("follow.") {
                        crate::follows::call(daemon, &request.method, request.params).await
                    } else if request.method.starts_with("key.") {
                        crate::feature_keys::call(daemon, &request.method, request.params).await
                    } else if request.method.starts_with("remote.") {
                        crate::link::call(daemon, &request.method, request.params).await
                    } else if request.method.starts_with("tunnel.") {
                        crate::tunnel::call(daemon, &request.method, request.params).await
                    } else if request.method.starts_with("signin.") {
                        crate::sign_in::call(daemon, &request.method, request.params).await
                    } else if request.method.starts_with("whatsnew.") {
                        crate::whatsnew::call(daemon, &request.method, request.params).await
                    } else if request.method.starts_with("items.") {
                        items::call(daemon, &request.method, request.params).await
                    } else if request.method.starts_with("done.") {
                        crate::done::call(daemon, &request.method, request.params).await
                    } else if request.method.starts_with("provider.") {
                        providers::call(daemon, &request.method, request.params).await
                    } else if request.method.starts_with("client.") {
                        crate::phone::call(&daemon, &request.method, request.params)
                    } else if request.method.starts_with("test.") {
                        sweep::call(daemon, &request.method, request.params).await
                    } else if request.method == "project.show" {
                        projects::show(daemon, request.params).await
                    } else if request.method == "project.detect" {
                        crate::project_start::detect(daemon, request.params).await
                    } else if request.method == "project.add" {
                        crate::project_start::add(daemon, request.params).await
                    } else if request.method == "project.place" {
                        crate::project_start::place(daemon, request.params).await
                    } else if request.method == "project.create" {
                        crate::project_start::create(daemon, request.params).await
                    } else if request.method == "project.remove" {
                        projects::remove(daemon, request.params).await
                    } else if request.method == "project.removal" {
                        projects::removal(daemon, request.params).await
                    } else if request.method == "project.repositories" {
                        projects::repositories(daemon, request.params).await
                    } else if request.method == "project.add_repository" {
                        projects::add_repository(daemon, request.params).await
                    } else if request.method == "project.remove_repository" {
                        projects::remove_repository(daemon, request.params).await
                    } else if request.method == "project.settings" {
                        projects::settings(daemon, request.params).await
                    } else if request.method == "project.programs" {
                        projects::programs(daemon, request.params).await
                    } else if request.method == "project.set_settings" {
                        projects::set_settings(daemon, request.params).await
                    } else if request.method == "project.ticket" {
                        tickets::preview(daemon, request.params).await
                    } else if request.method == "project.commit_checks" {
                        // It reads files of the repositories, which may be slow to read.
                        projects::commit_checks(&daemon, request.params)
                    } else if request.method == "project.set_commit_checks" {
                        projects::set_commit_checks(&daemon, request.params)
                    } else if request.method == "project.progress" {
                        tickets::progress::call(daemon, request.params).await
                    } else if request.method == "project.work" {
                        crate::project_work::call(daemon, request.params).await
                    } else if request.method == "task.run" {
                        tasks::run(&daemon, request.params).await
                    } else if request.method == "routine.run" {
                        crate::routines::run(&daemon, request.params).await
                    } else if request.method == "developer.report_issues" {
                        crate::finding_issues::call(daemon, request.params).await
                    } else if request.method.starts_with("memory.") {
                        crate::memory::read(daemon, &request.method, request.params).await
                    } else if extensions::answers(&request.method) {
                        extensions::call(daemon, &request.method, request.params).await
                    } else {
                        workspaces::call(daemon, &request.method, request.params).await
                    };
                    match answer {
                        Ok(result) => Message::result(request.id, result),
                        Err(failure) => failure.answer(Some(request.id)),
                    }
                };
                // A handler that panics still answers: its client never waits on an answer
                // that cannot come. The log names the method, never what it was asked (#2143).
                let answering = async {
                    if settings_with_programs(&method) {
                        return programs_aside(&timings, &method, member, serving).await;
                    }
                    futures::FutureExt::catch_unwind(std::panic::AssertUnwindSafe(serving))
                        .await
                        .map_err(|_| None)
                };
                let answering = crate::timings::Request::scope(timed.as_ref(), answering);
                let answer = match answering.await {
                    Ok(answer) => answer,
                    Err(Some(why)) => Message::error(Some(asked), "unavailable", why),
                    Err(None) => {
                        eprintln!("flottille daemon: answering {method} failed: it panicked");
                        Message::error(
                            Some(asked),
                            code::INTERNAL,
                            format!("Flottille failed while answering {method}"),
                        )
                    }
                };
                if let Some(timed) = timed {
                    timings.timings.request(timed, &answer);
                }
                let _ = out.send(answer).await;
            }));
            continue;
        }
        // Only these count for the watchdog: one answered by a task of its own may wait on work
        // outside (git, a setup step, an agent) for as long as it takes.
        let served = watchdog::Served::request(&request.method, &named);
        let waiting;
        let (answer, subscription) = if on_the_runtime(&request.method) {
            // Read before: the check of the sandbox asks the system.
            let sandbox = match request.method == "daemon.status" {
                true => sandbox(&daemon).await,
                false => Value::Null,
            };
            waiting = daemon.watch.asked(&request.method, &named);
            let _serving = daemon.watch.serves(&served);
            crate::timings::Request::sync_scope(timed.as_ref(), || {
                handle(&daemon, request, sandbox)
            })
        } else {
            let method = request.method.clone();
            let answer = aside(&daemon, request, asked_by.clone());
            let answer = crate::timings::Request::scope(timed.as_ref(), answer).await;
            waiting = daemon.watch.asked(&method, &named);
            (answer, None)
        };
        if let Some(timed) = timed {
            daemon.timings.request(timed, &answer);
        }
        let sent = out.send(answer).await;
        drop(waiting);
        if sent.is_err() {
            break true;
        }
        // Started after the answer is queued, so the client reads the answer first.
        if let Some(subscription) = subscription {
            subscriptions.spawn(forward(daemon.clone(), subscription, out.clone()));
        }
    };

    carried.abort_all();
    // A client that left reads nothing more; a stopping daemon lets subscribers send the rest.
    if client_left {
        subscriptions.abort_all();
    }
    while subscriptions.join_next().await.is_some() {}
    drop(window);
    drop(presence);
    drop(out);
    if writer.await.unwrap_or(false) {
        eprintln!(
            "flottille daemon: a client stopped reading for {}, its connection is closed: {named}, \
             which last asked {last_asked}",
            crate::locks::seconds(wait)
        );
    }
    daemon.timings.connections.fetch_sub(1, Ordering::Relaxed);
}

/// Whether `handle` answers `method` on the runtime's thread: what acts on the sessions as they
/// are now, between two of the runtime's tasks, and asks the store alone. Every other one reads or
/// writes files, which a disk or a network that does not answer holds for ever (`aside`).
fn on_the_runtime(method: &str) -> bool {
    matches!(
        method,
        "daemon.status"
            | "daemon.stop"
            | "events.watch"
            | "notifications.unshown"
            | "notifications.list"
            | "notifications.read"
            | "notifications.status"
            | "routine.add"
            | "routine.edit"
            | "routine.pause"
            | "routine.resume"
            | "routine.remove"
            | "routine.open"
            | "update.hold"
            | "update.release"
    ) || ["subscription.", "wake.", "exception.", "leave.", "inbox."]
        .iter()
        .any(|prefix| method.starts_with(prefix))
}

/// Whether `method`, answered by a task of its own, reads or writes the settings and runs
/// programs, and touches no session: played off the runtime's thread whole.
fn settings_with_programs(method: &str) -> bool {
    method.starts_with("provider.")
        || matches!(
            method,
            "project.show"
                | "project.repositories"
                | "project.add_repository"
                | "project.remove_repository"
                | "project.settings"
                | "project.programs"
                | "project.set_settings"
                | "project.commit_checks"
                | "project.set_commit_checks"
        )
}

/// Whether `method` changes nothing though a viewer may not ask it: it takes no turn.
fn only_reads(method: &str) -> bool {
    flottille_protocol::class(method) == Some(flottille_protocol::Class::Read)
        || matches!(
            method,
            "project.folders"
                | "project.detect"
                | "project.place"
                | "project.hidden"
                | "window.get"
        )
}

/// A thread a method holds, let go with it.
struct Held {
    held: Arc<std::sync::Mutex<HashMap<String, usize>>>,
    method: String,
}

impl Held {
    /// `None` when `method` holds `ASIDE_MAX` already: what they read does not answer, and one
    /// more would only wait with them.
    fn take(daemon: &Daemon, method: &str) -> Option<Held> {
        let mut held = daemon.aside.lock().unwrap();
        let count = held.entry(method.to_owned()).or_default();
        if *count >= ASIDE_MAX {
            return None;
        }
        *count += 1;
        Some(Held {
            held: daemon.aside.clone(),
            method: method.to_owned(),
        })
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let mut held = self.held.lock().unwrap();
        if let Some(count) = held.get_mut(&self.method) {
            *count -= 1;
            if *count == 0 {
                held.remove(&self.method);
            }
        }
    }
}

/// `serve` on a blocking thread, given `wait`: a file or a program that does not answer leaves
/// that thread waiting, never the daemon. `Err(None)` when it panicked, else why there is no
/// answer. `in_turn`, it waits for the change before it (`turn`), which may go on after its own
/// client was told it did not answer.
async fn off_the_runtime<T: Send + 'static>(
    daemon: &Daemon,
    method: &str,
    wait: Duration,
    in_turn: bool,
    serve: impl FnOnce() -> T + Send + 'static,
) -> std::result::Result<T, Option<String>> {
    let late = |after: &str| {
        format!(
            "{method} did not answer within {}: a file or a program of the system it waits for \
             does not answer{after}",
            crate::locks::seconds(wait)
        )
    };
    let Some(held) = Held::take(daemon, method) else {
        return Err(Some(late(
            ", and neither did those asked before it: it was not tried",
        )));
    };
    let asking = Arc::new(crate::turn::Asking::default());
    let answering = async {
        let turn = match in_turn {
            true => Some(daemon.turns.take(method, &asking).await),
            false => None,
        };
        let asking = asking.clone();
        crate::timings::spawn_blocking(move || {
            let _held = held;
            crate::turn::played(asking, turn, serve)
        })
        .await
    };
    match tokio::time::timeout(wait, answering).await {
        Ok(answer) => answer.map_err(|_| None),
        Err(_) => {
            asking.lost.store(true, Ordering::SeqCst);
            // It never had its turn, or lost it to another while it read a folder.
            if asking.waits.load(Ordering::SeqCst) {
                let holder = daemon.turns.holder();
                let holder = holder.as_deref().unwrap_or("another change");
                let why = format!(
                    "{method} did not get its turn within {}: {holder} is still being done, and \
                     what it waits for does not answer. Nothing was changed",
                    crate::locks::seconds(wait)
                );
                eprintln!("flottille daemon: {why}");
                return Err(Some(why));
            }
            eprintln!(
                "flottille daemon: {method} did not answer within {}: its client is told",
                crate::locks::seconds(wait)
            );
            Err(Some(late(match only_reads(method) {
                true => "",
                false => ". It may have been done: look before you ask it again",
            })))
        }
    }
}

/// `request` answered by `handle` off the runtime's thread.
async fn aside(daemon: &Arc<Daemon>, request: Request, asked_by: Option<Arc<Asked>>) -> Message {
    let (id, method) = (request.id.clone(), request.method.clone());
    let wait = crate::test_time::tuned("FLOTTILLE_TEST_SYSTEM_WAIT_MS", SYSTEM_WAIT);
    let served = daemon.clone();
    let serve = move || {
        let handle = || handle(&served, request, Value::Null).0;
        match asked_by {
            Some(asked) => ASKED_BY.sync_scope(asked, handle),
            None => handle(),
        }
    };
    match off_the_runtime(daemon, &method, wait, !only_reads(&method), serve).await {
        Ok(answer) => answer,
        Err(Some(why)) => Message::error(Some(id), "unavailable", why),
        Err(None) => {
            eprintln!("flottille daemon: answering {method} failed: it panicked");
            Message::error(
                Some(id),
                code::INTERNAL,
                format!("Flottille failed while answering {method}"),
            )
        }
    }
}

/// `serve`, a change or a read an agent's tool makes as the request `method` does, answered as that
/// request is: off the runtime's thread, in its turn when it changes something.
pub(crate) async fn aside_as(
    daemon: &Arc<Daemon>,
    method: &str,
    serve: impl FnOnce(&Arc<Daemon>) -> std::result::Result<Value, projects::Failure> + Send + 'static,
) -> std::result::Result<Value, projects::Failure> {
    let wait = crate::test_time::tuned("FLOTTILLE_TEST_SYSTEM_WAIT_MS", SYSTEM_WAIT);
    let (served, asked_by) = (daemon.clone(), ASKED_BY.try_with(Arc::clone).ok());
    let serve = move || match asked_by {
        Some(asked) => ASKED_BY.sync_scope(asked, || serve(&served)),
        None => serve(&served),
    };
    let answer = off_the_runtime(daemon, method, wait, !only_reads(method), serve).await;
    answer.unwrap_or_else(|why| {
        let panicked = || format!("Flottille failed while answering {method}");
        Err(projects::Failure::new(
            "unavailable",
            why.unwrap_or_else(panicked),
        ))
    })
}

/// `serving`, which reads files and runs programs, played whole off the runtime's thread, which
/// still drives its timers and its processes.
async fn programs_aside<T: Send + 'static>(
    daemon: &Daemon,
    method: &str,
    asked_by: Option<Arc<Asked>>,
    serving: impl std::future::Future<Output = T> + Send + 'static,
) -> std::result::Result<T, Option<String>> {
    let runtime = tokio::runtime::Handle::current();
    let wait = crate::test_time::tuned("FLOTTILLE_TEST_SYSTEM_WAIT_MS", PROGRAMS_WAIT);
    off_the_runtime(daemon, method, wait, false, move || {
        let serve = || runtime.block_on(serving);
        match asked_by {
            Some(asked) => ASKED_BY.sync_scope(asked, serve),
            None => serve(),
        }
    })
    .await
}

/// The sandbox's state for `daemon.status`, read off the runtime's thread: it walks the user's
/// `ssh` configuration. One that does not come is the last one read, which says so.
async fn sandbox(daemon: &Arc<Daemon>) -> Value {
    let wait = crate::test_time::tuned("FLOTTILLE_TEST_SYSTEM_WAIT_MS", SANDBOX_WAIT);
    let read = off_the_runtime(
        daemon,
        "daemon.status",
        wait,
        false,
        crate::confine::sandbox,
    )
    .await;
    let mut last = daemon.sandbox.lock().unwrap();
    match read {
        Ok(read) => last.insert(read).clone(),
        Err(_) => {
            let mut known = last.clone().unwrap_or_else(|| json!({}));
            let mut warnings = known["warnings"].as_array().cloned().unwrap_or_default();
            warnings.push(json!(
                "the state of the sandbox could not be read: a file of the system does not \
                 answer; the last one known is said"
            ));
            known["warnings"] = json!(warnings);
            known
        }
    }
}

/// Answers a request; `sandbox` is what `daemon.status` says of it.
fn handle(
    daemon: &Arc<Daemon>,
    request: Request,
    sandbox: Value,
) -> (Message, Option<Subscription>) {
    let id = request.id;
    match request.method.as_str() {
        "daemon.status" => (
            match status(daemon, sandbox) {
                Ok(status) => Message::result(id, status),
                Err(error) => Message::error(Some(id), "unavailable", error.to_string()),
            },
            None,
        ),
        "daemon.stop" => {
            // Said so that `daemon stop` waits for them.
            let compacting = !crate::compaction::bot::picked_at_stop(daemon).is_empty();
            daemon.stop();
            (
                Message::result(id, json!({"stopping": true, "compacting": compacting})),
                None,
            )
        }
        "events.watch" => {
            let params = match request.params {
                Value::Null => Ok(WatchParams::default()),
                params => serde_json::from_value::<WatchParams>(params),
            };
            match params {
                Err(error) => (
                    Message::error(Some(id), "invalid-params", error.to_string()),
                    None,
                ),
                Ok(params) => match daemon.subscribe(params.after) {
                    Ok(subscription) => (
                        Message::result(id, json!({"after": subscription.last})),
                        Some(subscription),
                    ),
                    Err(error) => (
                        Message::error(Some(id), "unavailable", error.to_string()),
                        None,
                    ),
                },
            }
        }
        method if method.starts_with("subscription.") => (
            match crate::subscriptions::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method if method.starts_with("wake.") => (
            match crate::subscriptions::user_wake(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method if method.starts_with("exception.") => (
            match crate::exceptions::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method if method.starts_with("leave.") => (
            match crate::leaves::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        "notifications.unshown" => (
            match crate::rings::unshown_asked(daemon, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method if method.starts_with("notifications.") => (
            match crate::notifications::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method if method.starts_with("usage.") => (
            match crate::usage::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method if method.starts_with("inbox.") => (
            match inbox::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method if method.starts_with("appearance.") => (
            match crate::appearance::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method if method.starts_with("window.") => (
            match crate::drafts::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method if method.starts_with("memory.") => (
            match crate::memory::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method if method.starts_with("routine.") => (
            match crate::routines::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method if method.starts_with("settings.") => (
            match crate::all_settings::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method if method.starts_with("sessions.") => (
            match crate::inactive::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method if method.starts_with("tool_results.") => (
            match crate::results::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method if method.starts_with("travelled_folder.") => (
            match crate::travelled_folder::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method if method.starts_with("workspaces_folder.") => (
            match crate::workspaces_folder::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method if method.starts_with("update.") => (
            match crate::updates::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method if method.starts_with("developer.") => (
            match developer::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method if method.starts_with("compaction.") => (
            match crate::compaction::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method if method.starts_with("judge.") => (
            match judge::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method if method.starts_with("about.") => (
            match about::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method if method.starts_with("rules.") => (
            match rules::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        "project.set_conventions" => (
            match projects::set_conventions(daemon, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        "project.set_message_checks" => (
            match projects::set_message_checks(daemon, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        "project.list" => (
            match projects::list(daemon, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        // The window's own state of this machine, kept beside the sidebar's: no project file.
        method if matches!(method, "project.hide" | "project.unhide" | "project.hidden") => (
            match crate::drafts::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method if method.starts_with("project.") => (
            match projects::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method if method.starts_with("skill.") => (
            match skills::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method if method.starts_with("command.") => (
            match commands::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method if method.starts_with("task.") => (
            match tasks::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method if method.starts_with("setup.") => (
            match setup::call(daemon, method, request.params) {
                Ok(result) => Message::result(id, result),
                Err(failure) => failure.answer(Some(id)),
            },
            None,
        ),
        method => (
            Message::error(
                Some(id),
                "unknown-method",
                format!("unknown method `{method}`"),
            ),
            None,
        ),
    }
}

fn status(daemon: &Daemon, sandbox: Value) -> flottille_core::Result<Value> {
    let (running, failed) = daemon.read(Store::running_and_failed)?;
    Ok(json!({
        "version": VERSION,
        "protocol": PROTOCOL,
        "pid": std::process::id(),
        "uptime_s": daemon.started.elapsed().as_secs(),
        "agents": {
            "running": running,
            "waiting_for_user": approvals::waiting_for_user(daemon)?,
            "failed": failed,
        },
        "sandbox": sandbox,
        "github": forge::budget::status(),
    }))
}

async fn forward(daemon: Arc<Daemon>, subscription: Subscription, out: mpsc::Sender<Message>) {
    daemon.timings.subscriptions.fetch_add(1, Ordering::Relaxed);
    send_events(&daemon, subscription, out).await;
    daemon.timings.subscriptions.fetch_sub(1, Ordering::Relaxed);
}

async fn send_events(daemon: &Daemon, mut subscription: Subscription, out: mpsc::Sender<Message>) {
    loop {
        loop {
            let page = match daemon.events_after(subscription.last) {
                Ok(page) => page,
                Err(error) => {
                    eprintln!("flottille daemon: reading events: {error}");
                    return;
                }
            };
            if page.is_empty() {
                break;
            }
            for event in page {
                subscription.last = event.seq;
                // A bot's compaction is never shown.
                if crate::compaction::is_quiet(&event) {
                    continue;
                }
                if out.send(Message::event(event)).await.is_err() {
                    return;
                }
            }
        }
        loop {
            match subscription.live.recv().await {
                Ok(event) if event.seq <= subscription.last => {}
                Ok(event) => {
                    subscription.last = event.seq;
                    if crate::compaction::is_quiet(&event) {
                        continue;
                    }
                    if out.send(Message::event(event)).await.is_err() {
                        return;
                    }
                }
                // A subscriber too slow for the bus catches up from the store.
                Err(RecvError::Lagged(_)) => break,
                Err(RecvError::Closed) => return,
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use flottille_core::agent::{Agent, AgentState, Choices, GateMode};

    use super::*;

    const OURS: (u64, u64) = (1, 2);

    /// A client whose credentials the kernel gives as this process's: the two ends of a pair are
    /// made here. The refusal of a client started by an agent is reached without any run of one,
    /// which Landlock may keep from the socket where the kernel has it.
    #[tokio::test]
    async fn a_client_that_descends_from_the_daemon_is_refused_and_told_why() {
        let (client, served) = UnixStream::pair().unwrap();
        // The daemon is this process's parent: this process, the client, descends from it.
        let daemon = std::os::unix::process::parent_id();
        assert_eq!(
            started_by_an_agent(&served, daemon),
            Some(std::process::id())
        );
        // Its own descendant too: a client is no stranger to itself.
        assert_eq!(
            started_by_an_agent(&served, std::process::id()),
            Some(std::process::id())
        );

        let refusing = tokio::spawn(refuse(served, REFUSED_CLIENT));
        let (read, mut write) = client.into_split();
        write
            .write_all(b"{\"id\":\"1\",\"method\":\"project.list\"}\n")
            .await
            .unwrap();
        let line = BufReader::new(read)
            .lines()
            .next_line()
            .await
            .unwrap()
            .unwrap();
        let answer: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(answer["id"], "1");
        assert_eq!(answer["error"]["code"], "refused");
        assert_eq!(answer["error"]["message"], REFUSED_CLIENT);
        drop(write);
        refusing.await.unwrap();
    }

    #[tokio::test]
    async fn a_client_that_does_not_descend_from_the_daemon_is_served() {
        let (_client, served) = UnixStream::pair().unwrap();
        // A process of its own is the daemon here: this one is not its descendant.
        let mut daemon = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let stranger = started_by_an_agent(&served, daemon.id());
        let _ = daemon.kill();
        let _ = daemon.wait();
        assert_eq!(stranger, None);
    }

    #[test]
    fn only_a_socket_path_that_is_not_found_or_leads_elsewhere_is_gone() {
        let error = |kind| Err(std::io::Error::from(kind));

        assert_eq!(judge(Ok(OURS), OURS), Socket::Ours);
        assert_eq!(judge(Ok((1, 3)), OURS), Socket::Gone);
        assert_eq!(judge(error(ErrorKind::NotFound), OURS), Socket::Gone);
        // A transient error skips the tick.
        assert_eq!(
            judge(error(ErrorKind::PermissionDenied), OURS),
            Socket::Unknown
        );
        assert_eq!(judge(error(ErrorKind::Interrupted), OURS), Socket::Unknown);
    }

    pub(crate) fn an_agent(id: &str) -> Agent {
        Agent {
            id: id.into(),
            provider: "claude".into(),
            role: "lead".into(),
            project: "app".into(),
            workspace: None,
            folder: "/app".into(),
            state: AgentState::Starting,
            state_reason: None,
            created_at: 1_792_843_730_808,
            updated_at: 1_792_843_730_808,
            active_at: None,
            exchanged_at: None,
            ended_at: None,
            chosen: Choices::default(),
            taken: Choices::default(),
            pending: Choices::default(),
            native_id: None,
            agent_version: None,
            instructions: String::new(),
            tools: Vec::new(),
            parent: None,
            depth: 0,
            epoch: 0,
            title: None,
            brief: None,
            reported_at: None,
            quiet_turns: 0,
            waiting_on_answer: false,
            reopens: false,
            images: None,
            gate_mode: GateMode::Auto,
            pinned: false,
            launched_by: None,
            led: false,
            detached_from: None,
            routine: None,
            titled_by: None,
            account: None,
            other_accounts: Default::default(),
        }
    }

    /// A daemon on a throwaway store with the agent `a`, and its bus when `bus` says so.
    pub(crate) fn a_daemon(dir: &std::path::Path, bus: bool) -> Arc<Daemon> {
        let paths = Paths {
            runtime: dir.join("runtime"),
            state: dir.join("state"),
            config: dir.join("config"),
            data: dir.join("data"),
        };
        let mut store = Store::open_in_memory().unwrap();
        store
            .create_agent(&an_agent("a"), ("agent.created", json!({})))
            .unwrap();
        let projects = Projects::open(&paths).unwrap();
        Arc::new(Daemon::new(
            &paths,
            store,
            projects,
            0,
            bus.then(|| broadcast::channel(1024).0),
        ))
    }

    fn piece(text: &str) -> Value {
        json!({"text": text})
    }

    /// The texts of the agent's messages, in the store, without going through the queue.
    fn stored_texts(daemon: &Daemon, agent: &str) -> Vec<String> {
        let events = daemon.events.lock().unwrap();
        events
            .store
            .agent_events(agent, 0, 100)
            .unwrap()
            .into_iter()
            .filter(|event| event.name == "agent.message")
            .map(|event| event.data["text"].as_str().unwrap().to_owned())
            .collect()
    }

    #[tokio::test(flavor = "current_thread")]
    async fn the_pieces_said_are_read_in_order_and_watched_once() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path(), true);
        let mut live = daemon.live().unwrap();
        const PIECES: usize = 25;
        for n in 0..PIECES {
            daemon.say("a", "agent.message", piece(&n.to_string()), true);
        }

        // Read after write: nothing waited for the flush task.
        let read = daemon
            .read(|store| store.agent_events("a", 0, 100))
            .unwrap()
            .into_iter()
            .filter(|event| event.name == "agent.message")
            .collect::<Vec<_>>();
        let texts: Vec<String> = read
            .iter()
            .map(|event| event.data["text"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            texts,
            (0..PIECES).map(|n| n.to_string()).collect::<Vec<_>>()
        );
        assert!(read.windows(2).all(|pair| pair[0].seq < pair[1].seq));

        // An event after them (any, the scan of tests/protocol.rs knows this one) is numbered after them.
        let emitted = daemon.emit("rules.changed", json!({})).unwrap();
        assert!(emitted.seq > read.last().unwrap().seq);

        // A subscriber from the start sees each event once: the store's pages and the bus's
        // events together, as `forward` reads them.
        let subscription = daemon.subscribe(Some(0)).unwrap();
        let mut seen: Vec<u64> = Vec::new();
        let mut last = subscription.last;
        loop {
            let page = daemon.events_after(last).unwrap();
            if page.is_empty() {
                break;
            }
            for event in page {
                last = event.seq;
                seen.push(event.seq);
            }
        }
        let mut from_the_bus = subscription.live;
        while let Ok(event) = from_the_bus.try_recv() {
            if event.seq > last {
                last = event.seq;
                seen.push(event.seq);
            }
        }
        let mut sorted = seen.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(seen, sorted, "each event once, in order");
        assert_eq!(*seen.last().unwrap(), emitted.seq);
        // What the first subscriber of the bus got: the same events, once each.
        let mut heard = Vec::new();
        while let Ok(event) = live.try_recv() {
            heard.push(event.seq);
        }
        assert_eq!(heard.len(), PIECES + 1);
        assert!(heard.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn one_piece_the_store_refuses_loses_only_that_piece() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path(), true);
        let mut live = daemon.live().unwrap();
        daemon.say("a", "agent.message", piece("first"), true);
        // An agent the store does not know: its row breaks the batch's foreign key.
        daemon.say("nobody", "agent.message", piece("lost"), true);
        daemon.say("a", "agent.message", piece("last"), true);

        daemon.read(|_| Ok(())).unwrap();

        assert_eq!(stored_texts(&daemon, "a"), ["first", "last"]);
        let mut heard = Vec::new();
        while let Ok(event) = live.try_recv() {
            heard.push(event.data["text"].as_str().unwrap_or_default().to_owned());
        }
        assert_eq!(
            heard,
            ["first", "last"],
            "the subscribers hear what was kept"
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_piece_said_after_the_daemon_began_to_stop_is_stored_when_it_has_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path(), true);
        let mut connections = JoinSet::new();

        // Said while the daemon winds down, its flush task not run before the runtime ends: the
        // queue holds it, as `say` leaves it, and nothing else reads the store after.
        let saying = daemon.clone();
        let mut stopping = daemon.stopping.subscribe();
        connections.spawn(async move {
            let _ = stopping.wait_for(|stopping| *stopping).await;
            saying.events.lock().unwrap().said.push((
                "a".into(),
                "agent.message".into(),
                piece("the last word"),
                true,
            ));
        });

        wind_down(&daemon, &mut connections).await.unwrap();

        assert_eq!(stored_texts(&daemon, "a"), ["the last word"]);
    }

    /// `daemon.status` (#1745), which the window asks every 15 s: 1,000 ended agents beside the
    /// live ones, a request the user holds and roots asking the user, all counted in a bounded
    /// number of store accesses, not one or more per agent, request or question.
    #[test]
    fn daemon_status_makes_a_bounded_number_of_store_calls_with_1000_ended_agents() {
        let dir = tempfile::tempdir().unwrap();
        let daemon = a_daemon(dir.path(), false);
        daemon
            .write(|store| {
                let mut add =
                    |agent: Agent| store.create_agent(&agent, ("agent.created", json!({})));
                for n in 0..1_000 {
                    add(Agent {
                        state: AgentState::Ended,
                        ..an_agent(&format!("e{n:04}"))
                    })?;
                }
                add(Agent {
                    state: AgentState::Failed,
                    ..an_agent("f")
                })?;
                for id in ["w1", "w2", "w3"] {
                    add(Agent {
                        state: AgentState::Idle,
                        waiting_on_answer: true,
                        ..an_agent(id)
                    })?;
                }
                // A led root whose question went to its pilot: no wait of the user's.
                add(Agent {
                    state: AgentState::Idle,
                    waiting_on_answer: true,
                    ..an_agent("p")
                })?;
                add(Agent {
                    state: AgentState::Working,
                    ..an_agent("r")
                })?;
                add(Agent {
                    state: AgentState::Working,
                    role: "worker".into(),
                    parent: Some("r".into()),
                    depth: 1,
                    ..an_agent("c")
                })?;
                store.append_agent_event("p", "agent.asked", json!({"to": "pilot"}), false)?;
                store.ask(&approvals::tests::a_first_message("c", "w1", "toolu_01"))?;
                Ok(((), None::<Event>))
            })
            .unwrap();

        let began = std::time::Instant::now();
        let (status, accesses) =
            crate::tree::tests::store_accesses(&daemon, || status(&daemon, Value::Null).unwrap());
        println!(
            "daemon.status: {accesses} store accesses, {:.1} ms",
            began.elapsed().as_secs_f64() * 1000.0
        );
        assert_eq!(
            status["agents"],
            json!({"running": 3, "waiting_for_user": 4, "failed": 1})
        );
        assert!(accesses <= 2, "{accesses} store accesses");
    }
}
