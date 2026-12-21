//! The daemon's watchdog (`docs/reference/daemon.md`): a thread of its own, off the runtime,
//! that notices when the daemon stopped answering and writes to its log why it can see: the
//! locks held and waited for (`locks`), how long the runtime's thread has not run, the requests
//! that wait. Once for each time it is stuck, then again once it answers.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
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
    /// The requests read and not answered yet.
    waiting: AtomicUsize,
    /// When a request was last answered, or the first of those waiting came, in ms after
    /// `started`.
    progress: AtomicU64,
}

impl Default for Watch {
    fn default() -> Watch {
        Watch {
            started: Instant::now(),
            probe: AtomicU64::new(0),
            waiting: AtomicUsize::new(0),
            progress: AtomicU64::new(0),
        }
    }
}

/// A request read and not answered yet: answered when it goes.
pub struct Asked(Arc<Watch>);

impl Drop for Asked {
    fn drop(&mut self) {
        self.0.waiting.fetch_sub(1, Ordering::SeqCst);
        self.0.progress.store(self.0.now(), Ordering::SeqCst);
    }
}

impl Watch {
    fn now(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// A request was read; it is answered when the guard goes.
    pub fn asked(self: &Arc<Watch>) -> Asked {
        if self.waiting.fetch_add(1, Ordering::SeqCst) == 0 {
            self.progress.store(self.now(), Ordering::SeqCst);
        }
        Asked(self.clone())
    }

    /// Why the daemon is stuck now, past `limit`; `None` while it answers.
    fn stuck(&self, limit: Duration) -> Option<String> {
        let now = self.now();
        let limit_ms = u64::try_from(limit.as_millis()).unwrap_or(u64::MAX);
        let quiet = match self.probe.load(Ordering::SeqCst) {
            0 => 0,
            sent => now.saturating_sub(sent - 1),
        };
        let waiting = self.waiting.load(Ordering::SeqCst);
        let unanswered = now.saturating_sub(self.progress.load(Ordering::SeqCst));
        let ms = |ms: u64| locks::seconds(Duration::from_millis(ms));
        if quiet > limit_ms {
            Some(format!(
                "the runtime's thread has not run for {}, {waiting} request(s) wait",
                ms(quiet)
            ))
        } else if waiting > 0 && unanswered > limit_ms {
            Some(format!(
                "{waiting} request(s) wait and none was answered for {}; the runtime's thread \
                 runs",
                ms(unanswered),
            ))
        } else {
            None
        }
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
    /// runs at all.
    fn probe(self: &Arc<Watch>, runtime: &tokio::runtime::Handle) {
        let sent = self.now() + 1;
        if self
            .probe
            .compare_exchange(0, sent, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            let watch = self.clone();
            runtime.spawn(async move { watch.probe.store(0, Ordering::SeqCst) });
        }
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
            loop {
                std::thread::sleep(limit / 4);
                watch.probe(&runtime);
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
    fn a_daemon_that_answers_is_not_stuck_and_one_that_waits_past_the_limit_is() {
        let watch = Arc::new(Watch::default());
        let limit = Duration::from_millis(50);
        assert_eq!(watch.stuck(limit), None);

        let asked = watch.asked();
        std::thread::sleep(limit * 2);
        let why = watch.stuck(limit).expect("a request waits past the limit");
        assert!(why.starts_with("1 request(s) wait"), "{why}");

        drop(asked);
        assert_eq!(watch.stuck(limit), None);

        // A probe the runtime never runs.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        watch.probe(runtime.handle());
        std::thread::sleep(limit * 2);
        let why = watch.stuck(limit).expect("the runtime did not run");
        assert!(why.starts_with("the runtime's thread has not run"), "{why}");
        // It runs it.
        runtime.block_on(tokio::task::yield_now());
        assert_eq!(watch.stuck(limit), None);
    }

    #[test]
    fn a_watchdog_limit_too_short_is_taken_as_the_shortest() {
        assert_eq!(limit_of(Some("0".into())), SHORTEST);
        assert_eq!(limit_of(Some("3".into())), SHORTEST);
        assert_eq!(limit_of(Some("500".into())), Duration::from_millis(500));
        assert_eq!(limit_of(None), LIMIT);
    }
}
