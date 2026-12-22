//! The daemon's watchdog (`docs/reference/daemon.md`): a thread of its own, off the runtime,
//! that notices when the daemon stopped answering and writes to its log why it can see: the
//! locks held and waited for (`locks`), how long the runtime's thread has not run, the requests
//! that wait. Once for each time it is stuck, then again once it answers. One client that does not
//! read its answers is no stuck daemon: it is named, once.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::locks;

/// How long the daemon may answer nothing, or its runtime not run, before it is said stuck.
const LIMIT: Duration = Duration::from_secs(30);
/// How long the runtime may not run before the daemon is ended, to be started again: what holds
/// it does not end by itself.
const FROZEN: Duration = Duration::from_secs(120);
/// The shortest `FLOTTILLE_WATCHDOG_MS` taken: the watchdog looks four times in it.
const SHORTEST: Duration = Duration::from_millis(100);

/// What the runtime and the connections tell the watchdog, read from its thread.
pub struct Watch {
    started: Instant,
    /// When the watchdog handed the runtime a probe it has not run yet, in ms after `started`
    /// plus one; 0 when none waits. A probe, not a beat of the runtime's own: an idle daemon is
    /// woken once each quarter of the limit, not twice a second.
    probe: AtomicU64,
    /// The requests read and not answered yet, by a number of their own, the oldest first. A
    /// plain mutex, not one of the daemon's named locks: the watchdog reports those.
    waiting: Mutex<BTreeMap<u64, Waiting>>,
    next: AtomicU64,
    /// What the runtime's thread is doing for someone now, and since when, in ms after `started`.
    served: Mutex<Option<(Arc<Served>, u64)>>,
}

/// A request or a tool call the runtime's thread serves, as the log names it: never what it
/// holds.
pub struct Served {
    what: String,
    client: Option<Arc<Client>>,
}

impl Served {
    pub fn request(method: &str, client: &Arc<Client>) -> Arc<Served> {
        Arc::new(Served {
            what: method.to_owned(),
            client: Some(client.clone()),
        })
    }

    /// The tool of that name, one of Flottille's: another name is an agent's words.
    pub fn tool(name: Option<&str>) -> Arc<Served> {
        Arc::new(Served {
            what: format!("the tool {}", name.unwrap_or("an agent named")),
            client: None,
        })
    }
}

impl std::fmt::Display for Served {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.what)?;
        match &self.client {
            Some(client) => write!(f, " of {client}"),
            None => Ok(()),
        }
    }
}

/// The runtime's thread serves something until this goes: what it served before is then again
/// what it serves.
pub struct Serves<'a> {
    watch: &'a Watch,
    before: Option<(Arc<Served>, u64)>,
}

impl Drop for Serves<'_> {
    fn drop(&mut self) {
        *self.watch.served() = self.before.take();
    }
}

/// A request read and not answered yet.
#[derive(Clone)]
struct Waiting {
    method: String,
    client: Arc<Client>,
    /// When it was read, in ms after `started`.
    since: u64,
}

/// Who holds a connection, as the log names it.
pub struct Client {
    pub pid: Option<u32>,
    /// The device that signed the request, for a client of another machine.
    pub device: Option<String>,
}

impl std::fmt::Display for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (&self.device, self.pid) {
            (Some(device), _) => write!(f, "a client of {device}"),
            (None, Some(pid)) => {
                let kind = crate::timings::client_of(self.pid, false);
                write!(f, "{kind} (pid {pid})")
            }
            (None, None) => f.write_str("an unknown process"),
        }
    }
}

impl Default for Watch {
    fn default() -> Watch {
        Watch {
            started: Instant::now(),
            probe: AtomicU64::new(0),
            waiting: Mutex::default(),
            next: AtomicU64::new(0),
            served: Mutex::default(),
        }
    }
}

/// A request read and not answered yet: answered when it goes.
pub struct Asked(Arc<Watch>, u64);

impl Drop for Asked {
    fn drop(&mut self) {
        self.0.waiting().remove(&self.1);
    }
}

impl Watch {
    fn now(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn served(&self) -> MutexGuard<'_, Option<(Arc<Served>, u64)>> {
        self.served.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The runtime's thread serves `served` until the guard goes: never held across an await.
    pub fn serves(&self, served: &Arc<Served>) -> Serves<'_> {
        let now = self.now();
        let before = self.served().replace((served.clone(), now));
        Serves {
            watch: self,
            before,
        }
    }

    /// `future`, `served` named each time the runtime's thread runs it.
    pub async fn serving<F: Future>(self: Arc<Watch>, served: Arc<Served>, future: F) -> F::Output {
        let mut future = Box::pin(future);
        std::future::poll_fn(|context| {
            let _serves = self.serves(&served);
            future.as_mut().poll(context)
        })
        .await
    }

    /// The requests that wait now, copied: the runtime takes that lock at each request, and never
    /// waits while a client is named, which reads `/proc`.
    fn asking(&self) -> Vec<(u64, Waiting)> {
        self.waiting()
            .iter()
            .map(|(number, asked)| (*number, asked.clone()))
            .collect()
    }

    fn waiting(&self) -> MutexGuard<'_, BTreeMap<u64, Waiting>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `client` asked `method`; it is answered when the guard goes.
    pub fn asked(self: &Arc<Watch>, method: &str, client: &Arc<Client>) -> Asked {
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        let asked = Waiting {
            method: method.to_owned(),
            client: client.clone(),
            since: self.now(),
        };
        self.waiting().insert(number, asked);
        Asked(self.clone(), number)
    }

    /// The requests that wait past `limit` while the runtime runs, each by its number: served on
    /// the runtime's thread, they wait only for their client to read what it was written before.
    fn unread(&self, limit: Duration) -> Vec<(u64, String)> {
        let now = self.now();
        self.asking()
            .into_iter()
            .map(|(number, asked)| {
                let waited = Duration::from_millis(now.saturating_sub(asked.since));
                (number, asked, waited)
            })
            .filter(|(_, _, waited)| *waited > limit)
            .map(|(number, asked, waited)| {
                let said = format!(
                    "a client does not read its answers: {}, whose {} has waited for {}; \
                     the others are answered",
                    asked.client,
                    asked.method,
                    locks::seconds(waited)
                );
                (number, said)
            })
            .collect()
    }

    /// Why the daemon is stuck now, past `limit`; `None` while it answers.
    fn stuck(&self, limit: Duration) -> Option<String> {
        let now = self.now();
        let limit_ms = u64::try_from(limit.as_millis()).unwrap_or(u64::MAX);
        let quiet = match self.probe.load(Ordering::SeqCst) {
            0 => 0,
            sent => now.saturating_sub(sent - 1),
        };
        if quiet <= limit_ms {
            return None;
        }
        let waiting = self.asking();
        let served = self.served().clone();
        let serving = match served {
            Some((served, since)) => format!(
                "it serves {served} since {}",
                locks::seconds(Duration::from_millis(now.saturating_sub(since)))
            ),
            None => "it serves no request nor tool: a task of the daemon's own holds it".into(),
        };
        let mut why = format!(
            "the runtime's thread has not run for {}: {serving}; {} request(s) wait",
            locks::seconds(Duration::from_millis(quiet)),
            waiting.len()
        );
        for (nth, (_, asked)) in waiting.iter().enumerate() {
            let before = if nth == 0 { ": " } else { ", " };
            why.push_str(&format!("{before}{} of {}", asked.method, asked.client));
        }
        Some(why)
    }
}

/// How long the runtime has not run, counted by the watchdog's looks: a sleep of the machine
/// between two of them counts as one look, whatever the clocks say.
#[derive(Default)]
struct Frozen(Duration);

impl Frozen {
    /// One look, `every` after the one before; whether the runtime ran in between.
    fn look(&mut self, ran: bool, every: Duration) -> Duration {
        self.0 = if ran { Duration::ZERO } else { self.0 + every };
        self.0
    }
}

/// Where the thread `tid` of this process stands, as the kernel says it: names of its functions
/// and a system call's number, nothing it was given.
#[cfg(target_os = "linux")]
fn stands(tid: libc::pid_t) -> Vec<String> {
    let read = |name: &str| {
        std::fs::read_to_string(format!("/proc/self/task/{tid}/{name}"))
            .ok()
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty())
    };
    let mut lines = Vec::new();
    if let Some(wchan) = read("wchan") {
        lines.push(match wchan.as_str() {
            "0" => "the runtime's thread waits nowhere in the kernel".to_owned(),
            wchan => format!("the runtime's thread waits in the kernel at {wchan}"),
        });
    }
    // Its number alone: the rest of the line is its arguments.
    if let Some(call) = read("syscall") {
        let call = call.split_whitespace().next().unwrap_or_default();
        lines.push(match call {
            "running" => "the runtime's thread is running".to_owned(),
            call => format!(
                "the runtime's thread is in the system call {call} ({})",
                std::env::consts::ARCH
            ),
        });
    }
    // Root's to read on most systems.
    if let Some(stack) = read("stack") {
        let frames: Vec<&str> = stack.lines().filter_map(kernel_function).collect();
        if !frames.is_empty() {
            lines.push(format!(
                "the runtime's thread in the kernel, the innermost first: {}",
                frames.join(" < ")
            ));
        }
    }
    lines
}

#[cfg(not(target_os = "linux"))]
fn stands(_: libc::pid_t) -> Vec<String> {
    Vec::new()
}

/// The function of a line of `/proc/<pid>/stack` (`[<0>] futex_wait+0x5b/0x100`).
#[cfg(target_os = "linux")]
fn kernel_function(line: &str) -> Option<&str> {
    let function = line.split_once("] ")?.1.split('+').next()?.trim();
    (!function.is_empty()).then_some(function)
}

/// The kernel's number of this thread, 0 where it has none.
#[cfg(target_os = "linux")]
fn this_thread() -> libc::pid_t {
    // SAFETY: gettid cannot fail.
    unsafe { libc::gettid() }
}

#[cfg(not(target_os = "linux"))]
fn this_thread() -> libc::pid_t {
    0
}

fn limit() -> Duration {
    limit_of(std::env::var("FLOTTILLE_WATCHDOG_MS").ok())
}

fn limit_of(ms: Option<String>) -> Duration {
    ms.and_then(|ms| ms.parse().ok())
        .map_or(LIMIT, Duration::from_millis)
        .max(SHORTEST)
}

impl Watch {
    /// Hands the runtime a probe unless one waits already: the runtime runs it at once when it
    /// runs at all. Whether the one before ran.
    fn probe(self: &Arc<Watch>, runtime: &tokio::runtime::Handle) -> bool {
        let sent = self.now() + 1;
        let ran = self
            .probe
            .compare_exchange(0, sent, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok();
        if ran {
            let watch = self.clone();
            runtime.spawn(async move { watch.probe.store(0, Ordering::SeqCst) });
        }
        ran
    }

    /// One look of the watchdog: the clients that do not read (`unread`), `None` while the runtime
    /// has not run since the look before. A request may then wait for the runtime itself, and its
    /// client is not to blame.
    fn look(
        self: &Arc<Watch>,
        runtime: &tokio::runtime::Handle,
        limit: Duration,
    ) -> Option<Vec<(u64, String)>> {
        self.probe(runtime).then(|| self.unread(limit))
    }
}

/// Starts the watchdog's thread, for the daemon's whole life, from the runtime's. `sessions` is `Paths::sessions`, to
/// end the daemon with the processes it ran once it waits for itself.
pub fn start(watch: &Arc<Watch>, sessions: PathBuf) -> std::io::Result<()> {
    let limit = limit();
    let runtime = tokio::runtime::Handle::current();
    let watch = watch.clone();
    let thread = this_thread();
    let frozen_limit = crate::test_time::tuned("FLOTTILLE_TEST_FROZEN_MS", FROZEN);
    std::thread::Builder::new()
        .name("flottille-watchdog".into())
        .spawn(move || {
            let mut said = false;
            let mut unread_said = HashSet::new();
            let mut frozen = Frozen::default();
            loop {
                std::thread::sleep(limit / 4);
                let unread = watch.look(&runtime, limit);
                let frozen = frozen.look(unread.is_some(), limit / 4);
                if let Some(unread) = unread {
                    for (number, why) in &unread {
                        if !unread_said.contains(number) {
                            say(format!("flottille daemon: watchdog: {why}"));
                        }
                    }
                    unread_said = unread.into_iter().map(|(number, _)| number).collect();
                }
                match watch.stuck(limit) {
                    Some(why) if !said => {
                        said = true;
                        say(report(&why, &runtime, thread));
                    }
                    Some(_) => {}
                    None if said => {
                        said = false;
                        say("flottille daemon: watchdog: the daemon answers again".into());
                    }
                    None => {}
                }
                // Nothing frees a lock its holder waits for: the daemon is ended, so that the
                // next command starts a new one.
                if said && locks::waits_for_itself() {
                    say(
                        "flottille daemon: watchdog: a thread waits for a lock it holds: the \
                         daemon is ended, with the processes it ran, so that it can be started \
                         again"
                            .into(),
                    );
                    crate::client::end_itself(sessions.clone());
                    std::process::exit(1);
                }
                // What the runtime waits for did not end: frozen, the daemon serves no one.
                if frozen >= frozen_limit {
                    let why = watch.stuck(Duration::ZERO).unwrap_or_default();
                    say(format!(
                        "flottille daemon: watchdog: the runtime's thread did not run for {}: the \
                         daemon is ended, with the processes it ran, so that it can be started \
                         again ({why})",
                        locks::seconds(frozen_limit)
                    ));
                    crate::client::end_itself(sessions.clone());
                    std::process::exit(1);
                }
            }
        })
        .map(drop)
}

/// How long the watchdog waits for its words to be written.
const SAID_WITHIN: Duration = Duration::from_secs(1);

/// Writes to the daemon's log from a thread of its own: a disk that hangs keeps neither the
/// watchdog from its next look nor the daemon from its end.
fn say(text: String) {
    within(SAID_WITHIN, move || eprintln!("{}", text.trim_end()));
}

/// `write` on a thread of its own, waited for `wait` at most. Whether it ended.
fn within(wait: Duration, write: impl FnOnce() + Send + 'static) -> bool {
    let (done, written) = std::sync::mpsc::channel();
    let writing = std::thread::Builder::new()
        .name("flottille-said".into())
        .spawn(move || {
            write();
            let _ = done.send(());
        });
    writing.is_ok() && written.recv_timeout(wait).is_ok()
}

fn report(why: &str, runtime: &tokio::runtime::Handle, thread: libc::pid_t) -> String {
    let pid = std::process::id();
    let mut text = format!("flottille daemon: watchdog: the daemon is stuck: {why}\n");
    text.push_str(&format!(
        "flottille daemon: watchdog: the runtime has {} task(s) alive\n",
        runtime.metrics().num_alive_tasks()
    ));
    for line in stands(thread).into_iter().chain(locks::report()) {
        text.push_str(&format!("flottille daemon: watchdog: {line}\n"));
    }
    text.push_str(&format!(
        "flottille daemon: watchdog: before ending it, its threads' stacks: `sudo eu-stack -p {pid}` \
         or `sudo gdb -p {pid} -batch -ex \"thread apply all bt\"`\n"
    ));
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_daemon_whose_runtime_runs_is_not_stuck_and_one_that_does_not_past_the_limit_is() {
        let watch = Arc::new(Watch::default());
        let limit = Duration::from_millis(50);
        let laptop = Arc::new(Client {
            pid: None,
            device: Some("laptop".into()),
        });
        assert_eq!(watch.stuck(limit), None);

        // A request that waits while the runtime runs: its client alone is named.
        let asked = watch.asked("agent.list", &laptop);
        assert!(watch.unread(limit).is_empty());
        std::thread::sleep(limit * 2);
        assert_eq!(watch.stuck(limit), None);
        let unread = watch.unread(limit);
        assert_eq!(unread.len(), 1);
        assert!(
            unread[0]
                .1
                .contains("a client of laptop, whose agent.list has waited"),
            "{unread:?}"
        );

        // A probe the runtime never runs.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        watch.probe(runtime.handle());
        std::thread::sleep(limit * 2);
        let why = watch.stuck(limit).expect("the runtime did not run");
        assert!(why.starts_with("the runtime's thread has not run"), "{why}");
        assert!(
            why.ends_with("1 request(s) wait: agent.list of a client of laptop"),
            "{why}"
        );
        assert!(why.contains("serves no request nor tool"), "{why}");
        let served = Served::request("agent.show", &laptop);
        let serves = watch.serves(&served);
        let why = watch.stuck(limit).unwrap();
        assert!(
            why.contains("it serves agent.show of a client of laptop since"),
            "{why}"
        );
        drop(serves);
        // It runs it.
        runtime.block_on(tokio::task::yield_now());
        assert_eq!(watch.stuck(limit), None);

        drop(asked);
        assert!(watch.unread(limit).is_empty());
    }

    /// The runtime blocked by the very request it serves: its client reads, and is not named.
    #[test]
    fn a_client_whose_request_blocks_the_runtime_is_not_said_to_stop_reading() {
        let watch = Arc::new(Watch::default());
        let limit = Duration::from_millis(100);
        let client = Arc::new(Client {
            pid: None,
            device: Some("laptop".into()),
        });
        let (handle, runtime) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let served = watch.clone();
        let serving = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .build()
                .unwrap();
            runtime.block_on(async {
                let asked = served.asked("agent.list", &client);
                handle.send(runtime.handle().clone()).unwrap();
                released.recv().unwrap();
                drop(asked);
                while served.probe.load(Ordering::SeqCst) != 0 {
                    tokio::task::yield_now().await;
                }
            });
        });
        let runtime = runtime.recv().unwrap();

        assert_eq!(watch.look(&runtime, limit), Some(Vec::new()));
        std::thread::sleep(limit * 2);
        assert_eq!(watch.look(&runtime, limit), None);
        let why = watch.stuck(limit).expect("the runtime does not run");
        assert!(why.contains("agent.list of a client of laptop"), "{why}");

        release.send(()).unwrap();
        serving.join().unwrap();
        assert_eq!(watch.look(&runtime, limit), Some(Vec::new()));
    }

    #[test]
    fn a_log_that_never_takes_the_words_does_not_hold_the_watchdog() {
        let (_kept, never) = std::sync::mpsc::channel::<()>();
        let began = Instant::now();
        assert!(!within(Duration::from_millis(100), move || {
            let _ = never.recv();
        }));
        assert!(began.elapsed() < Duration::from_secs(5));
        assert!(within(Duration::from_secs(5), || {}));
    }

    /// The machine asleep runs no look: the time it slept is none of the runtime's.
    #[test]
    fn the_sleep_of_the_machine_does_not_count_as_a_frozen_runtime() {
        let every = LIMIT / 4;
        let mut frozen = Frozen::default();
        // The look before the sleep, then the first after eight hours of it.
        assert_eq!(frozen.look(false, every), every);
        assert_eq!(frozen.look(false, every), every * 2);
        assert_eq!(frozen.look(true, every), Duration::ZERO);
        // Two minutes awake do.
        let looks = (0..16).map(|_| frozen.look(false, every)).last();
        assert_eq!(looks, Some(FROZEN));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn where_a_thread_stands_says_no_address_nor_argument() {
        assert_eq!(
            kernel_function("[<0>] futex_wait_queue+0x5b/0x90"),
            Some("futex_wait_queue")
        );
        assert_eq!(kernel_function("nothing"), None);
        let said = stands(this_thread()).join("\n");
        assert!(!said.contains("0x"), "{said}");
    }

    #[test]
    fn a_watchdog_limit_too_short_is_taken_as_the_shortest() {
        assert_eq!(limit_of(Some("0".into())), SHORTEST);
        assert_eq!(limit_of(Some("3".into())), SHORTEST);
        assert_eq!(limit_of(Some("500".into())), Duration::from_millis(500));
        assert_eq!(limit_of(None), LIMIT);
    }
}
