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
        let mut why = format!(
            "the runtime's thread has not run for {}, {} request(s) wait",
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

/// Starts the watchdog's thread, for the daemon's whole life. `sessions` is `Paths::sessions`, to
/// end the daemon with the processes it ran once it waits for itself.
pub fn start(watch: &Arc<Watch>, sessions: PathBuf) -> std::io::Result<()> {
    let limit = limit();
    let runtime = tokio::runtime::Handle::current();
    let watch = watch.clone();
    std::thread::Builder::new()
        .name("flottille-watchdog".into())
        .spawn(move || {
            let mut said = false;
            let mut unread_said = HashSet::new();
            loop {
                std::thread::sleep(limit / 4);
                if let Some(unread) = watch.look(&runtime, limit) {
                    for (number, why) in &unread {
                        if !unread_said.contains(number) {
                            eprintln!("flottille daemon: watchdog: {why}");
                        }
                    }
                    unread_said = unread.into_iter().map(|(number, _)| number).collect();
                }
                match watch.stuck(limit) {
                    Some(why) if !said => {
                        said = true;
                        eprint!("{}", report(&why, &runtime));
                    }
                    Some(_) => {}
                    None if said => {
                        said = false;
                        eprintln!("flottille daemon: watchdog: the daemon answers again");
                    }
                    None => {}
                }
                // Nothing frees a lock its holder waits for: the daemon is ended, so that the
                // next command starts a new one.
                if said && locks::waits_for_itself() {
                    eprintln!(
                        "flottille daemon: watchdog: a thread waits for a lock it holds: the \
                         daemon is ended, with the processes it ran, so that it can be started \
                         again"
                    );
                    crate::client::end_itself(sessions.clone());
                    std::process::exit(1);
                }
            }
        })
        .map(drop)
}

fn report(why: &str, runtime: &tokio::runtime::Handle) -> String {
    let pid = std::process::id();
    let mut text = format!("flottille daemon: watchdog: the daemon is stuck: {why}\n");
    text.push_str(&format!(
        "flottille daemon: watchdog: the runtime has {} task(s) alive\n",
        runtime.metrics().num_alive_tasks()
    ));
    for line in locks::report() {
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
    fn a_watchdog_limit_too_short_is_taken_as_the_shortest() {
        assert_eq!(limit_of(Some("0".into())), SHORTEST);
        assert_eq!(limit_of(Some("3".into())), SHORTEST);
        assert_eq!(limit_of(Some("500".into())), Duration::from_millis(500));
        assert_eq!(limit_of(None), LIMIT);
    }
}
