//! The daemon's timings (`docs/developer.md`, "Timings"): while Developer mode records them, one
//! line per request it answers (its waits for the store's lock, its time in the store, on another
//! machine or a forge, the answer's size), per event it sends, and every 10 s what it holds open.
//! Off, a request costs one atomic read; on, the parts are added up in atomics of the request's
//! own and the line is written by a thread of its own, never under a lock of the daemon's.

use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use flottille_core::paths::Paths;
use flottille_core::protocol::Message;
use flottille_core::timings::{Writer, ms};
use serde_json::{Value, json};

use crate::daemon::Daemon;

/// How often what the daemon holds open is written.
const SAMPLE_EVERY: Duration = Duration::from_secs(10);

pub struct Timings {
    on: AtomicBool,
    file: PathBuf,
    writer: Writer,
    /// The clients' connections open now.
    pub connections: AtomicUsize,
    /// The subscriptions to the events open now.
    pub subscriptions: AtomicUsize,
}

impl Timings {
    pub fn new(paths: &Paths, on: bool) -> Timings {
        Timings {
            on: AtomicBool::new(on),
            file: file(paths),
            writer: Writer::default(),
            connections: AtomicUsize::new(0),
            subscriptions: AtomicUsize::new(0),
        }
    }

    /// Whether lines are written: what a caller asks before it measures anything.
    pub fn on(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }

    pub fn set(&self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
    }

    /// One line, unless the recording was turned off meanwhile.
    pub fn write(&self, kind: &str, fields: Value) {
        if self.on() {
            self.writer.line(&self.file, kind, fields);
        }
    }

    /// The line of a request answered `answer`.
    pub fn request(&self, request: Request, answer: &Message) {
        if !self.on() {
            return;
        }
        let mut bytes = Counted(0);
        let _ = serde_json::to_writer(&mut bytes, answer);
        let part = |part: &AtomicU64| ms(Duration::from_micros(part.load(Ordering::Relaxed)));
        let measure = &request.measure;
        self.write(
            "request",
            json!({
                "method": request.method,
                "client": request.client,
                "hop": request.hop,
                "lock_wait_ms": part(&measure.lock_wait),
                "lock_held_ms": part(&measure.lock_held),
                "store_ms": part(&measure.store),
                "store_accesses": measure.store_accesses.load(Ordering::Relaxed),
                "machine_ms": part(&measure.machine),
                "forge_ms": part(&measure.forge),
                "bytes": bytes.0,
                "total_ms": ms(request.began.elapsed()),
                "failed": answer.error.is_some(),
            }),
        );
    }

    /// The line of an event sent to a client, `bytes` long.
    pub fn event(&self, name: &str, bytes: usize) {
        self.write("event", json!({"name": name, "bytes": bytes}));
    }
}

/// `$XDG_STATE_HOME/flottille/timings.jsonl`.
pub fn file(paths: &Paths) -> PathBuf {
    flottille_core::timings::file(&paths.state)
}

/// Counts what is written, keeping none of it.
struct Counted(usize);

impl std::io::Write for Counted {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 += bytes.len();
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// What a request spent where, in microseconds, added up as it is served.
#[derive(Default)]
pub struct Measure {
    lock_wait: AtomicU64,
    lock_held: AtomicU64,
    store: AtomicU64,
    store_accesses: AtomicU64,
    machine: AtomicU64,
    forge: AtomicU64,
}

tokio::task_local! {
    /// The measure of the request being served, while timings are recorded.
    static MEASURE: Arc<Measure>;
}

/// Where a part of a request's time went.
#[derive(Clone, Copy)]
pub enum Part {
    LockWait,
    LockHeld,
    Store,
    Machine,
    Forge,
}

/// Adds `spent` to the request being served, when one is measured.
pub fn add(part: Part, spent: Duration) {
    let _ = MEASURE.try_with(|measure| {
        let micros = u64::try_from(spent.as_micros()).unwrap_or(u64::MAX);
        let counter = match part {
            Part::LockWait => &measure.lock_wait,
            Part::LockHeld => &measure.lock_held,
            Part::Store => {
                measure.store_accesses.fetch_add(1, Ordering::Relaxed);
                &measure.store
            }
            Part::Machine => &measure.machine,
            Part::Forge => &measure.forge,
        };
        counter.fetch_add(micros, Ordering::Relaxed);
    });
}

/// Whether the request being served is measured.
pub fn measuring() -> bool {
    MEASURE.try_with(|_| ()).is_ok()
}

/// `serve` on a blocking thread, what it spends added to the request being served: the measure is
/// a task's, which `tokio::task::spawn_blocking` alone leaves behind (#1742).
pub fn spawn_blocking<T: Send + 'static>(
    serve: impl FnOnce() -> T + Send + 'static,
) -> tokio::task::JoinHandle<T> {
    let measure = MEASURE.try_with(Arc::clone).ok();
    tokio::task::spawn_blocking(move || match measure {
        Some(measure) => MEASURE.sync_scope(measure, serve),
        None => serve(),
    })
}

/// `future`, its time added to `part` of the request being served.
pub async fn waiting<F: Future>(part: Part, future: F) -> F::Output {
    if !measuring() {
        return future.await;
    }
    let began = Instant::now();
    let output = future.await;
    add(part, began.elapsed());
    output
}

/// A request being served while timings are recorded.
pub struct Request {
    method: String,
    client: &'static str,
    hop: Option<String>,
    began: Instant,
    measure: Arc<Measure>,
}

impl Request {
    pub fn begin(method: &str, client: &'static str, hop: Option<String>) -> Request {
        Request {
            method: method.to_owned(),
            client,
            hop,
            began: Instant::now(),
            measure: Arc::default(),
        }
    }

    /// `future`, what it spends added to this request.
    pub async fn scope<F: Future>(request: Option<&Request>, future: F) -> F::Output {
        match request {
            Some(request) => MEASURE.scope(request.measure.clone(), future).await,
            None => future.await,
        }
    }

    /// The store accesses counted so far.
    #[cfg(test)]
    pub fn store_accesses(&self) -> u64 {
        self.measure.store_accesses.load(Ordering::Relaxed)
    }

    /// `serve`, what it spends added to this request.
    pub fn sync_scope<T>(request: Option<&Request>, serve: impl FnOnce() -> T) -> T {
        match request {
            Some(request) => MEASURE.sync_scope(request.measure.clone(), serve),
            None => serve(),
        }
    }

    /// The request whose time went to another machine, `machine` its whole.
    pub fn carried(self) -> Request {
        let spent = u64::try_from(self.began.elapsed().as_micros()).unwrap_or(u64::MAX);
        self.measure.machine.store(spent, Ordering::Relaxed);
        self
    }
}

/// Which client a connection is: `remote` for another machine's, else by the subcommand of the
/// program on the other end (`window`, `mcp`), `cli` for the rest. Only the word is kept.
pub fn client_of(pid: Option<u32>, remote: bool) -> &'static str {
    if remote {
        return "remote";
    }
    let arguments = pid
        .and_then(flottille_system::processes::arguments)
        .unwrap_or_default();
    match subcommand(&arguments) {
        Some(b"window") => "window",
        Some(b"mcp") => "mcp",
        _ => "cli",
    }
}

/// The subcommand of a command line as the system keeps it, each word ended by a NUL: the first word after the program that
/// is not a global option (`--machine <name>`, `--machine=<name>`).
fn subcommand(arguments: &[u8]) -> Option<&[u8]> {
    let mut words = arguments.split(|byte| *byte == 0).skip(1);
    while let Some(word) = words.next() {
        if word == b"--machine" {
            words.next();
        } else if !word.starts_with(b"-") {
            return Some(word);
        }
    }
    None
}

/// The id a request signed for another machine has on both machines: the start of its nonce,
/// random bytes that say nothing of it.
pub fn hop_of(request: &Value) -> Option<String> {
    request["signed"]["nonce"]
        .as_str()
        .map(|nonce| nonce.chars().take(16).collect())
}

/// Every 10 s while timings are recorded: the connections, live agents and subscriptions, the
/// store's size, and the lengths of the queues.
pub async fn sample(daemon: Arc<Daemon>) {
    let mut every = tokio::time::interval(SAMPLE_EVERY);
    let mut stopping = daemon.stopping();
    loop {
        tokio::select! {
            _ = every.tick() => {}
            _ = stopping.wait_for(|stopping| *stopping) => return,
        }
        if !daemon.timings.on() {
            continue;
        }
        let (said, bus) = daemon.queues();
        let timings = &daemon.timings;
        timings.write(
            "sample",
            json!({
                "connections": timings.connections.load(Ordering::Relaxed),
                "subscriptions": timings.subscriptions.load(Ordering::Relaxed),
                "agents": daemon.agents.with_process().len(),
                "store_bytes": std::fs::metadata(daemon.paths.database()).map_or(0, |m| m.len()),
                "said": said,
                "bus": bus,
            }),
        );
    }
}

/// `developer.timings {since?}`: the summary of the file, of the last `since` milliseconds when
/// given.
pub fn summary(daemon: &Daemon, since: Option<u64>) -> Value {
    let since = since.map(|since| flottille_core::store::now_ms().saturating_sub(since));
    let file = file(&daemon.paths);
    // The window writes beside the daemon, a file of its own.
    let window = flottille_core::timings::window_file(&file);
    let mut lines = flottille_core::timings::read(&file);
    lines.extend(flottille_core::timings::read(&window));
    let summary = flottille_core::timings::summary(&lines, since);
    let text = flottille_core::timings::said(&summary);
    json!({"file": file, "window_file": window, "summary": summary, "text": text})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_subcommand_is_found_after_the_global_options() {
        let line = |words: &[&str]| words.join("\0").into_bytes();
        assert_eq!(
            subcommand(&line(&["flottille", "window"])),
            Some(&b"window"[..])
        );
        assert_eq!(
            subcommand(&line(&["flottille", "--machine", "window", "mcp"])),
            Some(&b"mcp"[..])
        );
        assert_eq!(
            subcommand(&line(&["flottille", "--machine=desk", "window"])),
            Some(&b"window"[..])
        );
        assert_eq!(subcommand(&line(&["flottille"])), None);
    }
}
