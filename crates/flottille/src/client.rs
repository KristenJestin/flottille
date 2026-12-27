//! The command line's side of the socket: connect, start the daemon when it is not running, ask.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::ErrorKind;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use flottille_client::{Answer, Connection};
use flottille_core::paths::{Paths, ensure_private_dir};
use flottille_core::protocol::{Event, WatchParams};
use flottille_protocol::pages::{self, Pages};
use serde_json::Value;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// How long a daemon ended by `daemon stop` has to let go of its lock, and one that waits for
/// another daemon to let go of the store is waited for.
const START_TIMEOUT: Duration = Duration::from_secs(10);
/// Past it, a daemon that holds its lock and does not listen yet is said to be starting.
const STARTING_AFTER: Duration = Duration::from_secs(3);
/// How long a client waits for a daemon that migrates its store, at most (`docs/cli.md`): past it,
/// the mark is no longer trusted, and the wait ends as any other.
pub(crate) const UPDATE_WAIT: Duration = Duration::from_secs(5 * 60);
pub(crate) const POLL: Duration = Duration::from_millis(25);
/// How long `daemon stop` waits for the daemon to answer, then to stop, before it ends it.
const STOP_WAIT: Duration = Duration::from_secs(30);

/// An error the daemon answered a request with: its code (`docs/protocol.md`) and its sentence.
#[derive(Debug)]
pub struct DaemonError {
    pub code: String,
    pub message: String,
    /// What the error carries beside its sentence.
    pub data: Option<Value>,
}

impl std::fmt::Display for DaemonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for DaemonError {}

pub struct Client {
    connection: Connection<UnixStream>,
}

/// The machine this command drives (`--machine`, `FLOTTILLE_MACHINE`), when not this one.
static AIMED: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Every request of this command goes to the machine `name`, signed with the device key.
pub fn aim(name: String) {
    let _ = AIMED.set(name);
}

/// The machine this command drives, when not this one.
pub fn aimed() -> Option<&'static str> {
    AIMED.get().map(String::as_str)
}

/// Whether this command starts no daemon (`--no-start`).
static NO_START: std::sync::OnceLock<()> = std::sync::OnceLock::new();

/// From now on this command reaches a daemon that runs, or fails with [`NotRunning`].
pub fn never_start() {
    let _ = NO_START.set(());
}

/// Whether this command starts no daemon.
pub fn never_starts() -> bool {
    NO_START.get().is_some()
}

/// No daemon runs, and `--no-start` starts none: the command ends with [`NotRunning::EXIT`].
#[derive(Debug)]
pub struct NotRunning;

impl NotRunning {
    /// An exit code of its own (`docs/cli.md`), so that a program knows it from a failure.
    pub const EXIT: u8 = 3;
}

impl std::fmt::Display for NotRunning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("no daemon is running, and --no-start starts none")
    }
}

impl std::error::Error for NotRunning {}

/// Why a watch ended: `error`, or [`NotRunning`] with `--no-start` once the daemon stopped, which
/// removes its socket before it closes its connections.
pub fn why_ended(paths: &Paths, error: Box<dyn std::error::Error>) -> Box<dyn std::error::Error> {
    if never_starts() && matches!(Client::connect(paths), Ok(None)) {
        return NotRunning.into();
    }
    error
}

impl Client {
    /// The running daemon, or `None` when there is none. Aimed at another machine, each request
    /// is signed with this device's key, which the daemon never holds, and carried by it
    /// (`docs/remote.md`, "Requests from another machine's clients").
    pub fn connect(paths: &Paths) -> Result<Option<Client>> {
        Client::connect_on(paths, aimed())
    }

    /// [`Client::connect`], each request carried to the machine `machine` when one is named, as
    /// `--machine` does: a bot's memory is asked of the bot's machine (`docs/cli.md`, "The
    /// memory").
    pub fn connect_on(paths: &Paths, machine: Option<&str>) -> Result<Option<Client>> {
        match UnixStream::connect(paths.socket()) {
            Ok(stream) => {
                let mut connection = Connection::new(stream);
                if let Some(machine) = machine {
                    let key = crate::remote_command::device_key(paths)?;
                    let machine = machine.to_owned();
                    connection = connection.signing(Box::new(move |request| {
                        let signed = flottille_link::Request::sign(
                            &key,
                            &request.id,
                            &machine,
                            &request.method,
                            &request.params,
                            std::time::SystemTime::now(),
                        )
                        .map_err(|error| std::io::Error::other(error.to_string()))?;
                        serde_json::to_value(signed).map_err(std::io::Error::other)
                    }));
                }
                Ok(Some(Client { connection }))
            }
            // No socket, or one left by a daemon that died: nobody is listening.
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::NotFound | ErrorKind::ConnectionRefused
                ) =>
            {
                Ok(None)
            }
            Err(error) => Err(format!(
                "cannot reach the daemon at {}: {error}",
                paths.socket().display()
            )
            .into()),
        }
    }

    /// The running daemon, started when there is none, unless `--no-start` ([`NotRunning`]). One
    /// that is alive and does not listen yet (it migrates its store, or its disk is slow) is
    /// waited for, said once on the standard error.
    pub fn connect_or_start(paths: &Paths) -> Result<Client> {
        let mut said = Vec::new();
        Client::connect_or_start_while(paths, |waiting| {
            if !said.contains(&waiting) {
                said.push(waiting);
                eprintln!("{}", waiting.said());
            }
            Ok(())
        })
    }

    /// [`Client::connect_or_start`], calling `waits` each time it finds why the daemon is waited
    /// for: its error ends the wait (the window's, which says so and tries again).
    pub fn connect_or_start_while(
        paths: &Paths,
        mut waits: impl FnMut(Waiting) -> Result<()>,
    ) -> Result<Client> {
        let began = Instant::now();
        let limit = start_wait();
        // Since when the daemon only starts: neither finishing nor migrating its store.
        let mut starting = began;
        let mut held_up = None;
        let mut started: Option<Started> = None;
        loop {
            if let Some(client) = Client::connect(paths)? {
                return Ok(client);
            }
            let held = lock_held(paths);
            if held && let Some(started) = started.as_mut() {
                started.gate = None;
            }
            // One that starts, or that stops, holds its lock: which of the two is waited for.
            if never_starts() && (finishing(paths) || !held) {
                return Err(NotRunning.into());
            }
            if finishing(paths) {
                // Its bots compact before it goes, for their cap at most: then it is started.
                waits(Waiting::Finishing)?;
                starting = Instant::now();
            } else if store_updating(paths) {
                if began.elapsed() >= UPDATE_WAIT {
                    return Err(format!(
                        "the daemon's update of the store took more than {} minutes; its log is {}",
                        UPDATE_WAIT.as_secs() / 60,
                        paths.log().display()
                    )
                    .into());
                }
                waits(Waiting::Store)?;
                // A migration takes as long as the store is large: the wait for the daemon to
                // listen starts once it is done.
                starting = Instant::now();
            } else if let Some(other) = held_up_by(paths) {
                // It is not slow: nothing moves until the other one goes.
                waits(Waiting::Another)?;
                if held_up.get_or_insert_with(Instant::now).elapsed() > START_TIMEOUT {
                    if never_starts() {
                        return Err(NotRunning.into());
                    }
                    return Err(format!(
                        "the daemon did not start: it waits for another one (pid {other}) to \
                         stop, which still holds the store; its log is {}",
                        paths.log().display()
                    )
                    .into());
                }
                starting = Instant::now();
            } else if held {
                // A daemon is starting, or stopping, and holds its lock before it listens: another
                // one would only refuse to run. Alive, it is slow, not dead: it is waited for.
                if starting.elapsed() >= STARTING_AFTER {
                    waits(Waiting::Starting)?;
                }
            } else {
                match started.as_mut().map(|started| started.daemon.try_wait()) {
                    // It has not taken its lock yet.
                    Some(Ok(None)) => {}
                    Some(Ok(Some(status))) if !status.success() => {
                        return Err(started.unwrap().why_ended(paths, status).into());
                    }
                    Some(Err(error)) => return Err(error.into()),
                    // None was started, or it ended well: another one served, and stopped since.
                    None | Some(Ok(Some(_))) => {
                        // Its gate is let go before it is taken again.
                        drop(started.take());
                        // `None`: another command is starting one, waited for as any other.
                        started = start_daemon_once(paths)?;
                    }
                }
            }
            if starting.elapsed() > limit {
                // Its lock held all this time by a daemon that does not listen: it stops, slowly.
                if never_starts() {
                    return Err(NotRunning.into());
                }
                return Err(never_answered(paths, limit).into());
            }
            std::thread::sleep(POLL);
        }
    }

    /// The connection itself, for a client that speaks the protocol on its own (the window).
    pub fn into_stream(self) -> UnixStream {
        self.connection.into_stream()
    }

    /// Sends a request and returns its result.
    pub fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        answered(self.connection.ask(method, params)?)
    }

    /// A list read whole, page by page; what a daemon of before cannot give of it is said on the
    /// standard error.
    pub fn whole(&mut self, method: &str, params: Value) -> Result<Value> {
        let mut pages = Pages::new(method, params);
        loop {
            match self.connection.ask(method, pages.params())? {
                Ok(answer) => {
                    if !pages.add(answer) {
                        break;
                    }
                }
                Err(error) if pages.refused(&error.message) => {}
                Err(error) => return answered(Err(error)),
            }
        }
        let read = pages.read();
        if read["more"] == true {
            eprintln!("flottille: {}", pages::cut(method));
        }
        Ok(read)
    }

    /// Subscribes to the events (`events.watch`).
    pub fn watch(&mut self, params: WatchParams) -> Result<Value> {
        answered(self.connection.watch(params)?)
    }

    /// This client, which watches already, as a watch resumed with `params` ([`Resuming`]).
    pub fn resuming(self, paths: &Paths, params: WatchParams) -> Resuming<'_> {
        Resuming {
            paths,
            client: self,
            resumed: params.after,
            params,
        }
    }

    /// Sends a request without waiting for its answer: its id.
    pub fn send(&mut self, method: &str, params: Value) -> Result<String> {
        Ok(self.connection.send(method, params)?)
    }

    /// The next event of a subscription, `None` when the daemon closed the connection.
    pub fn next_event(&mut self) -> Result<Option<Event>> {
        self.next_event_saying(&mut std::io::stderr())
    }

    /// [`Client::next_event`], an event passed because it cannot be read said on `said` (#2143).
    fn next_event_saying(&mut self, said: &mut impl std::io::Write) -> Result<Option<Event>> {
        let next = match self.connection.next_event(None) {
            Err(flottille_client::Error::Closed) => Ok(None),
            next => Ok(next?),
        };
        self.say_passed(said);
        next
    }

    /// The next event of a subscription, `None` when none came within `wait`.
    pub fn next_event_within(&mut self, wait: Duration) -> Result<Option<Event>> {
        let next = self.connection.next_event(Some(wait));
        self.say_passed(&mut std::io::stderr());
        Ok(next?)
    }

    /// Each event the connection passed, a line of `said`.
    fn say_passed(&mut self, said: &mut impl std::io::Write) {
        for passed in self.connection.passed() {
            let _ = writeln!(said, "flottille: {passed}");
        }
    }
}

/// A watch that goes on after its last event when the daemon let it go while it read nothing
/// (a terminal held, a pager not scrolled). It ends with the daemon, which it never starts.
pub struct Resuming<'a> {
    paths: &'a Paths,
    client: Client,
    params: WatchParams,
    /// The event it was last resumed after: a watch that gave nothing since is not resumed again.
    resumed: Option<u64>,
}

impl Resuming<'_> {
    /// The next event, `None` once the watch ended.
    pub fn next_event(&mut self) -> Result<Option<Event>> {
        loop {
            if let Some(event) = self.client.next_event()? {
                self.params.after = Some(event.seq);
                return Ok(Some(event));
            }
            if self.params.after == self.resumed {
                return Ok(None);
            }
            let Some(client) = Client::connect(self.paths)? else {
                return Ok(None);
            };
            self.client = client;
            self.client.watch(self.params.clone())?;
            self.resumed = self.params.after;
        }
    }
}

/// The result of an answer; the error the daemon answered with as a [`DaemonError`].
fn answered(answer: Answer) -> Result<Value> {
    answer.map_err(|error| {
        DaemonError {
            code: error.code,
            message: error.message,
            data: error.data,
        }
        .into()
    })
}

fn is_timeout(error: &(dyn std::error::Error + 'static)) -> bool {
    matches!(
        error.downcast_ref::<flottille_client::Error>(),
        Some(flottille_client::Error::TimedOut)
    )
}

/// Whether the running daemon is migrating its store: the mark names the pid the daemon holding
/// the lock wrote in it, and the lock is held. A mark a daemon that died left, its pid taken since
/// by any other process, is no daemon's.
fn store_updating(paths: &Paths) -> bool {
    let Ok(marked) = std::fs::read_to_string(paths.updating()) else {
        return false;
    };
    let marked = marked.trim();
    !marked.is_empty() && marked == locked_by(paths) && lock_held(paths)
}

/// Whether the daemon holding the lock is finishing: it stops, and lets its bots compact before it
/// goes (`Paths::finishing`). A mark a daemon that died left is no daemon's, as for the store.
fn finishing(paths: &Paths) -> bool {
    let Ok(marked) = std::fs::read_to_string(paths.finishing()) else {
        return false;
    };
    let marked = marked.trim();
    !marked.is_empty() && marked == locked_by(paths) && lock_held(paths)
}

/// The pid of the daemon that still holds the store, while the one holding the lock waits for it
/// (`Paths::held_up`): its mark holds its own pid, then the other's.
fn held_up_by(paths: &Paths) -> Option<String> {
    let marked = std::fs::read_to_string(paths.held_up()).ok()?;
    let (pid, other) = marked.trim().split_once(' ')?;
    (pid == locked_by(paths) && lock_held(paths)).then(|| other.to_owned())
}

/// How long a lock held by a daemon that does not answer is waited for, by a client and by
/// another daemon: far more than a slow disk takes, and never for ever.
pub(crate) fn start_wait() -> Duration {
    std::env::var("FLOTTILLE_START_WAIT_MS")
        .ok()
        .and_then(|ms| ms.parse().ok())
        .map_or(UPDATE_WAIT, Duration::from_millis)
}

fn never_answered(paths: &Paths, limit: Duration) -> String {
    format!(
        "the daemon is starting, but did not answer within {} s; its log is {}",
        limit.as_secs(),
        paths.log().display()
    )
}

/// How the window connects: a daemon it would wait for is not waited for here, the window says it
/// in its top bar and tries again, until the daemon was starting for [`start_wait`].
pub fn for_the_window(paths: Paths) -> flottille_window::link::Connect {
    use flottille_window::link::{Finishing, StoreUpdating};
    // Since when its tries, one after another, find the daemon starting.
    let since: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
    std::sync::Arc::new(move || {
        let mut starting = false;
        let connected = Client::connect_or_start_while(&paths, |waiting| match waiting {
            Waiting::Store => Err(StoreUpdating.into()),
            Waiting::Finishing => Err(Finishing.into()),
            Waiting::Another => Ok(()),
            Waiting::Starting => {
                starting = true;
                let since = *since.lock().unwrap().get_or_insert_with(Instant::now);
                match since.elapsed() < start_wait() {
                    true => Err(Finishing.into()),
                    false => Err(never_answered(&paths, start_wait()).into()),
                }
            }
        });
        if !starting {
            *since.lock().unwrap() = None;
        }
        connected.map(Client::into_stream).map_err(|error| {
            match error.downcast::<StoreUpdating>() {
                Ok(updating) => std::io::Error::other(*updating),
                Err(error) => match error.downcast::<Finishing>() {
                    Ok(finishing) => std::io::Error::other(*finishing),
                    Err(error) => std::io::Error::other(error.to_string()),
                },
            }
        })
    })
}

/// Why a client waits for the daemon rather than reach it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waiting {
    /// It migrates its store before it listens.
    Store,
    /// It stops, and lets its bots compact before it goes: a new one starts once it went.
    Finishing,
    /// It holds its lock and does not listen yet: its disk may be slow.
    Starting,
    /// It waits for another daemon, which still holds the store, to stop.
    Another,
}

impl Waiting {
    /// What a command says of it, once.
    pub fn said(self) -> &'static str {
        match self {
            Waiting::Store => "Updating the store…",
            Waiting::Finishing => "Flottille is finishing, starting in a moment…",
            Waiting::Starting => "Flottille is starting…",
            Waiting::Another => "Waiting for another Flottille to stop, which holds the store…",
        }
    }
}

/// Whether a daemon holds its lock: a shared lock is refused while it does, and let go at once.
fn lock_held(paths: &Paths) -> bool {
    File::open(paths.lock())
        .is_ok_and(|lock| matches!(lock.try_lock_shared(), Err(TryLockError::WouldBlock)))
}

/// A daemon this command started.
struct Started {
    daemon: Child,
    /// The hold on `Paths::starting`, kept until the daemon holds its lock or ended without.
    gate: Option<File>,
    /// Where what it writes begins in the daemon's log.
    log_from: u64,
}

impl Started {
    /// Why it ended before it listened: the sentence it ended with, else the panic's, else how it
    /// ended.
    fn why_ended(&self, paths: &Paths, status: ExitStatus) -> String {
        let log = std::fs::read(paths.log()).unwrap_or_default();
        let from = usize::try_from(self.log_from).unwrap_or(usize::MAX);
        let wrote = String::from_utf8_lossy(log.get(from..).unwrap_or_default()).into_owned();
        format!(
            "the daemon did not start: {}; its log is {}",
            last_words(&wrote).unwrap_or_else(|| status.to_string()),
            paths.log().display()
        )
    }
}

/// What a daemon that failed said last: `main` ends with `flottille: <why>`, a panic with its
/// message under the line that says where.
fn last_words(wrote: &str) -> Option<String> {
    let name = concat!(env!("CARGO_PKG_NAME"), ": ");
    let lines: Vec<&str> = wrote.lines().collect();
    let said = lines.iter().rposition(|line| line.starts_with(name));
    let why = match said {
        Some(at) => lines[at..].join(" ")[name.len()..].to_owned(),
        None => {
            let at = lines
                .iter()
                .rposition(|line| line.contains(" panicked at "))?;
            (*lines.get(at + 1)?).to_owned()
        }
    };
    Some(why.trim().to_owned()).filter(|why| !why.is_empty())
}

/// [`start_daemon`], by one client at a time: the one that holds `Paths::starting` starts it and
/// keeps the hold until it holds its lock (or ended without), so that clients that start at once
/// start one daemon. `None` when another client is starting one, or one listens or holds its lock
/// already.
fn start_daemon_once(paths: &Paths) -> Result<Option<Started>> {
    let gate = (|| -> Result<File> {
        ensure_private_dir(&paths.runtime)?;
        Ok(OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(paths.starting())?)
    })()
    .ok();
    if let Some(gate) = &gate {
        match gate.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Ok(None),
            // A gate that cannot be taken is no reason not to start the daemon.
            Err(TryLockError::Error(_)) => {}
        }
    }
    // What the client that held the gate before started may hold its lock by now.
    if lock_held(paths) || UnixStream::connect(paths.socket()).is_ok() {
        return Ok(None);
    }
    let (daemon, log_from) = start_daemon(paths)?;
    Ok(Some(Started {
        daemon,
        gate,
        log_from,
    }))
}

/// Starts `flottille daemon` in its own session, detached from this terminal, its output in the
/// daemon's log, whose length before it is given with it.
fn start_daemon(paths: &Paths) -> Result<(Child, u64)> {
    ensure_private_dir(&paths.state)?;
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(paths.log())?;
    let log_from = log.metadata()?.len();
    let mut command = Command::new(program_to_start(std::env::current_exe()?));
    command
        .arg("daemon")
        // The daemon is this machine's own and drives no other: a shell that exported the
        // variable must not stop it from starting.
        .env_remove("FLOTTILLE_MACHINE")
        // Started from a run, it is no server of that run's, to be ended when the run is stopped.
        .env_remove(crate::children::MARKER)
        .env_remove(crate::children::OWNER)
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    // SAFETY: setsid is async-signal-safe, which is all a pre_exec closure may call.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    Ok((command.spawn()?, log_from))
}

/// The program a daemon is started from: this one, or, when it was replaced while it ran
/// (`flottille update`, `install.sh`), the new file at its path. Linux then names the running
/// one `<path> (deleted)`, which cannot be started.
pub(crate) fn program_to_start(exe: PathBuf) -> PathBuf {
    match exe
        .to_str()
        .and_then(|path| path.strip_suffix(" (deleted)"))
    {
        Some(path) if std::path::Path::new(path).exists() => PathBuf::from(path),
        _ => exe,
    }
}

/// The process id the daemon holding the lock wrote in it; empty when there is none.
pub fn locked_by(paths: &Paths) -> String {
    std::fs::read_to_string(paths.lock())
        .unwrap_or_default()
        .trim()
        .to_owned()
}

/// How `daemon stop` ended the daemon.
pub enum Stopped {
    /// It stopped as it was asked.
    Asked,
    /// It did not, for the reason said: it was ended, with the processes it ran, counted.
    Ended(String, usize),
}

/// Asks the daemon `client` reaches to stop and waits for it. Its refusal is the error; a daemon
/// that does not answer within `STOP_WAIT` is ended at once; one that answered compacts its bots
/// first when it says so, for their cap at most, then stops its agents one after another, up
/// to `STOPPING_EACH` each, so it is given that much more for each process it runs. Past it, it
/// and the processes it ran are ended (`end`), its agents' bridges included, which a stuck daemon
/// leaves unable to end on their own.
pub fn stop(paths: &Paths, mut client: Client) -> Result<Stopped> {
    let pid = locked_by(paths);
    // The daemon keeps its runtime folder from what it runs (`docs/vault.md`): a client that may
    // not read the lock was started for an agent.
    let kept_out = std::fs::File::open(paths.lock())
        .is_err_and(|error| error.kind() == std::io::ErrorKind::PermissionDenied);
    // Opened before it is asked: the pid it held may be taken by another process once it ends.
    let daemon = pid
        .parse()
        .ok()
        .and_then(|pid| Daemon::open(pid, paths.sessions()));
    let wait = std::env::var("FLOTTILLE_STOP_WAIT_MS")
        .ok()
        .and_then(|ms| ms.parse().ok())
        .map_or(STOP_WAIT, Duration::from_millis);
    let asked = client
        .connection
        .ask_within("daemon.stop", Value::Null, wait)
        .map_err(Into::into)
        .and_then(answered);
    drop(client);
    // A daemon that closed the connection as it stopped is waited for all the same.
    let (asked, deadline) = match asked {
        // It answered and refused (a client an agent started): it runs, and is not to be ended.
        Err(error) if error.is::<DaemonError>() => return Err(error),
        // A stuck daemon cannot refuse a client an agent started: the client refuses itself. One
        // whose ancestry cannot be read counts as one (`descends_from`), and so does one kept out
        // of the lock.
        Err(error) if is_timeout(error.as_ref()) => {
            if kept_out
                || daemon.as_ref().is_some_and(|daemon| {
                    crate::children::descends_from(std::process::id(), daemon.0.pid)
                })
                || crate::children::left_by_a_run(std::process::id(), &paths.state)
            {
                return Err(STARTED_BY_AN_AGENT.into());
            }
            (
                Err(format!("it did not answer daemon.stop within {} s", wait.as_secs()).into()),
                Instant::now(),
            )
        }
        asked => {
            let running = daemon.as_ref().map_or(0, |daemon| daemon.tree().len());
            let running = u32::try_from(running).unwrap_or(u32::MAX);
            // Its bots compact first, together, for the cap at most.
            let compacting = match &asked {
                Ok(answer) if answer["compacting"] == true => crate::compaction::bot::stop_cap(),
                _ => Duration::ZERO,
            };
            (
                asked,
                Instant::now() + wait + compacting + STOPPING_EACH * running,
            )
        }
    };
    let why = match wait_until(paths, &pid, deadline) {
        Ok(()) => return Ok(Stopped::Asked),
        Err(still) => asked.err().unwrap_or(still),
    };
    let Some(daemon) = daemon else {
        return Err(
            format!("the daemon's lock names no process ({pid:?}): it was not ended").into(),
        );
    };
    let ended = daemon.end();
    wait_until(paths, &pid, Instant::now() + START_TIMEOUT)?;
    Ok(Stopped::Ended(why.to_string(), ended))
}

/// Why `daemon stop` does not end a daemon that does not answer, from a client an agent started.
const STARTED_BY_AN_AGENT: &str =
    "refused: this client was started by an agent; it does not end the daemon";

/// How long a stopping daemon may take for each process it runs: an agent's task is waited for
/// twice its grace (`agents::stop_all`), a run's for its grace (`runs`).
const STOPPING_EACH: Duration = Duration::from_secs(5);
/// How long the processes of a daemon being ended have to go on `SIGTERM` before `SIGKILL`: a git
/// killed outright leaves its `index.lock`.
const TERM_GRACE: Duration = Duration::from_secs(2);

/// A process, through a pidfd: signalled through it, never one that took its pid since.
struct Process {
    pid: u32,
    fd: libc::c_int,
}

impl Process {
    fn open(pid: u32) -> Option<Process> {
        // SAFETY: pidfd_open takes a pid and flags and returns a descriptor or -1.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) };
        (fd >= 0).then_some(Process {
            pid,
            fd: fd as libc::c_int,
        })
    }

    fn signal(&self, signal: libc::c_int) {
        // SAFETY: the descriptor is a pidfd of ours; no siginfo is passed.
        unsafe {
            libc::syscall(
                libc::SYS_pidfd_send_signal,
                self.fd,
                signal,
                std::ptr::null::<libc::siginfo_t>(),
                0,
            )
        };
    }

    /// Whether it ended: its pidfd reads as ready then.
    fn ended(&self) -> bool {
        let mut poll = libc::pollfd {
            fd: self.fd,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one pollfd, valid for the call.
        unsafe { libc::poll(&mut poll, 1, 0) == 1 }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: the descriptor is ours and closed once.
        unsafe { libc::close(self.fd) };
    }
}

/// The daemon being stopped, and the file where it says the sessions it started
/// (`Paths::sessions`).
struct Daemon(Process, PathBuf);

impl Daemon {
    fn open(pid: u32, sessions: PathBuf) -> Option<Daemon> {
        Process::open(pid).map(|process| Daemon(process, sessions))
    }

    /// The leaders of the sessions the daemon started that still run, the leader itself or a
    /// process it left in it: never one that took the pid of one since, nor a child of its that
    /// leads a session it did not start.
    fn leaders(&self) -> Vec<u32> {
        let said = std::fs::read_to_string(&self.1).unwrap_or_default();
        said.lines()
            .filter_map(|line| {
                let (pid, at) = line.split_once(' ')?;
                let (pid, at) = (pid.parse().ok()?, at.parse().ok()?);
                crate::children::session_lives(pid, at).then_some(pid)
            })
            .collect()
    }

    /// The processes below the daemon that are its own: those of its session (its agents and
    /// their groups) and of the sessions it started (runs, setup steps, probes). As their
    /// subreaper it holds more: a helper something it ran left detached in a session of its own
    /// (an ssh control master, an agent of gpg, git's credential cache), even one handed to it as
    /// its child, may serve the user's terminals too, and is never its to end.
    fn tree(&self) -> Vec<u32> {
        let daemon = self.0.pid;
        let leaders = self.leaders();
        let mut tree = Vec::new();
        let mut next = vec![daemon];
        while let Some(pid) = next.pop() {
            // A detached helper's own children are left with it.
            for child in children_of(pid) {
                if session(child).is_some_and(|session| owned(daemon, &leaders, session)) {
                    tree.push(child);
                    next.push(child);
                }
            }
        }
        tree
    }

    /// Ends the daemon and its processes (`tree`): `SIGTERM`, then `SIGKILL` to those left after
    /// `TERM_GRACE`, each through a pidfd opened, then checked to name a process still in one of
    /// its sessions, so that a pid taken since by another process is never signalled. How many
    /// processes it ran.
    fn end(self) -> usize {
        let daemon = self.0.pid;
        let leaders = self.leaders();
        let processes: Vec<Process> = self
            .tree()
            .into_iter()
            .filter_map(Process::open)
            .filter(|process| {
                session(process.pid).is_some_and(|session| owned(daemon, &leaders, session))
            })
            .collect();
        let all: Vec<&Process> = std::iter::once(&self.0).chain(&processes).collect();
        for process in &all {
            process.signal(libc::SIGTERM);
        }
        let deadline = Instant::now() + TERM_GRACE;
        while Instant::now() < deadline && !all.iter().all(|process| process.ended()) {
            std::thread::sleep(POLL);
        }
        // The daemon last: it may be the one ending itself (`end_itself`).
        for process in all.iter().rev().filter(|process| !process.ended()) {
            process.signal(libc::SIGKILL);
        }
        processes.len()
    }
}

/// The daemon ends itself and the processes it ran, as `daemon stop` ends one that does not
/// answer: its watchdog, once it waits for itself (`watchdog`). `sessions` is `Paths::sessions`.
pub fn end_itself(sessions: PathBuf) {
    if let Some(daemon) = Daemon::open(std::process::id(), sessions) {
        daemon.end();
    }
}

/// Whether a process of `session` is the daemon's own: its session, or one it started.
fn owned(daemon: u32, leaders: &[u32], session: u32) -> bool {
    session == daemon || leaders.contains(&session)
}

/// The session of `pid`, while it runs.
fn session(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The command name, field 2, is in parentheses and may hold spaces.
    let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    if matches!(fields.first()?.chars().next()?, 'Z' | 'X') {
        return None;
    }
    fields.get(3)?.parse().ok()
}

/// The children of `pid`, of every thread of it.
fn children_of(pid: u32) -> Vec<u32> {
    let Ok(tasks) = std::fs::read_dir(format!("/proc/{pid}/task")) else {
        return Vec::new();
    };
    tasks
        .flatten()
        .filter_map(|task| std::fs::read_to_string(task.path().join("children")).ok())
        .flat_map(|children| {
            children
                .split_whitespace()
                .filter_map(|child| child.parse().ok())
                .collect::<Vec<u32>>()
        })
        .collect()
}

/// Waits until the daemon `pid` (`locked_by`, read before it was asked to stop) has let go of its
/// lock, so that the next command starts a new one; an error past `deadline`.
fn wait_until(paths: &Paths, pid: &str, deadline: Instant) -> Result<()> {
    let lock = match File::open(paths.lock()) {
        Ok(lock) => lock,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    while lock.try_lock().is_err() {
        // A client that connected meanwhile (a window reconnecting) may have started a daemon,
        // which took the lock as soon as it was free: the stopped one is gone.
        if locked_by(paths) != pid {
            return Ok(());
        }
        if Instant::now() > deadline {
            return Err("it is still running".into());
        }
        std::thread::sleep(POLL);
    }
    lock.unlock()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};

    use super::*;

    #[test]
    fn a_watch_says_an_event_it_passes_and_goes_on() {
        let (ours, mut daemon) = UnixStream::pair().unwrap();
        let mut client = Client {
            connection: Connection::new(ours),
        };
        use std::io::Write;
        writeln!(
            daemon,
            r#"{{"event": {{"seq": 7, "at": 0, "name": 3, "data": {{}}}}}}"#
        )
        .unwrap();
        writeln!(
            daemon,
            r#"{{"event": {{"seq": 8, "at": 0, "name": "agent.told", "data": {{}}}}}}"#
        )
        .unwrap();

        let mut said = Vec::new();
        let next = client.next_event_saying(&mut said).unwrap();
        assert_eq!(next.map(|event| event.seq), Some(8));
        let said = String::from_utf8(said).unwrap();
        assert!(
            said.starts_with("flottille: the event 7 cannot be read"),
            "{said}"
        );
    }

    #[test]
    fn a_daemon_is_started_from_the_new_binary_when_this_one_was_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("flottille");
        let deleted = dir.path().join("flottille (deleted)");

        // Replaced: the path holds the new binary again.
        std::fs::write(&path, "").unwrap();
        assert_eq!(program_to_start(deleted.clone()), path);
        // Removed, nothing at the path: the name is kept, and its start fails saying it.
        std::fs::remove_file(&path).unwrap();
        assert_eq!(program_to_start(deleted.clone()), deleted);
        // Not replaced.
        assert_eq!(program_to_start(path.clone()), path);
    }

    #[test]
    fn daemon_stop_ends_a_run_whose_session_leader_exited() {
        // A run whose command ends and leaves a process in its session.
        let mut command = Command::new("sh");
        command
            .args(["-c", "sleep 600 & echo $!; read _"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        // SAFETY: setsid is async-signal-safe, which is all a pre_exec closure may call.
        unsafe {
            command.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        let mut leader = command.spawn().unwrap();
        let mut line = String::new();
        BufReader::new(leader.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let left: i32 = line.trim().parse().unwrap();
        let at = crate::agents::start_time(leader.id()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("daemon.sessions");
        // And a line whose pid another process took since.
        let own = std::process::id();
        std::fs::write(&file, format!("{} {at}\n{own} 0\n", leader.id())).unwrap();
        let daemon = Daemon::open(own, file).unwrap();
        drop(leader.stdin.take());
        leader.wait().unwrap();

        let leaders = daemon.leaders();
        // SAFETY: kill has no memory precondition; the process is the test's own sleep.
        unsafe { libc::kill(left, libc::SIGKILL) };
        assert_eq!(leaders, vec![leader.id()]);
        // Once nothing runs in it, it is gone.
        let deadline = Instant::now() + Duration::from_secs(5);
        while !daemon.leaders().is_empty() {
            assert!(Instant::now() < deadline, "{:?}", daemon.leaders());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The window does not wait for a daemon that is slow to start: it is told to say it and to
    /// try again, and why once that lasted too long.
    #[test]
    fn the_window_is_told_of_a_daemon_slow_to_start() {
        let dir = tempfile::tempdir().unwrap();
        let folder = |name: &str| dir.path().join(name);
        let paths = Paths {
            runtime: folder("runtime"),
            state: folder("state"),
            config: folder("config"),
            data: folder("data"),
        };
        ensure_private_dir(&paths.runtime).unwrap();
        std::fs::write(paths.lock(), format!("{}\n", std::process::id())).unwrap();
        let lock = File::open(paths.lock()).unwrap();
        lock.try_lock().unwrap();

        let error = for_the_window(paths.clone())().unwrap_err();

        assert!(
            error
                .get_ref()
                .is_some_and(|inner| inner.is::<flottille_window::link::Finishing>()),
            "{error}"
        );
        assert!(!paths.log().exists(), "it started another daemon");
    }

    #[test]
    fn what_a_daemon_that_failed_said_last_is_read_in_its_log() {
        let failed = "flottille daemon: updating the store\nflottille: file is not a database\n";
        assert_eq!(
            last_words(failed).as_deref(),
            Some("file is not a database")
        );
        let panicked = "\nthread 'main' (7) panicked at src/daemon.rs:1:2:\nno room left\n\
                        note: run with `RUST_BACKTRACE=1`\n";
        assert_eq!(last_words(panicked).as_deref(), Some("no room left"));
        assert_eq!(last_words("flottille daemon: listening\n"), None);
    }
}
