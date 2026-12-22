//! What the daemon reads of a forge or a tracker for a call: how many command lines ran and how
//! long they took (the developer log says it, `docs/developer.md`), and the short cache that
//! gives the next call what was just read (`docs/forges.md`, "How fast it is read").

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use flottille_core::store::now_ms;
use serde_json::{Value, json};

/// How long what was read is given again: a pull request or a ticket is read again after it.
pub const KEPT_MS: u64 = 30_000;

#[derive(Default)]
struct Counted {
    ran: u64,
    total_ms: u64,
    slowest_ms: u64,
    cached: bool,
}

tokio::task_local! {
    static CURRENT: Reads;
}

/// The reads of one call. Its tool scopes it (`counting`), and the command lines `gh`, `bkt` and
/// `acli` note themselves in the one of the task they run in: reads run together by `join!` are
/// in that task, and a read nobody scoped is not counted.
#[derive(Clone, Default)]
pub struct Reads(Arc<Mutex<Counted>>);

impl Reads {
    /// Runs `work` with this as the reads it counts.
    pub async fn counting<F: Future>(&self, work: F) -> F::Output {
        CURRENT.scope(self.clone(), work).await
    }

    /// One command line that took `time`, noted in the reads of the call it belongs to.
    pub fn ran(time: Duration) {
        let _ = CURRENT.try_with(|reads| {
            let mut counted = reads.0.lock().unwrap();
            let ms = time.as_millis() as u64;
            counted.ran += 1;
            counted.total_ms += ms;
            counted.slowest_ms = counted.slowest_ms.max(ms);
        });
    }

    /// Whether a call's reads are counted here: a tool's call runs.
    pub fn counted() -> bool {
        CURRENT.try_with(|_| ()).is_ok()
    }

    /// The call was given what an earlier one read.
    pub fn from_cache() {
        let _ = CURRENT.try_with(|reads| reads.0.lock().unwrap().cached = true);
    }

    /// What the developer log says: how many reads ran, the sum of their durations and the
    /// slowest (the call's own duration is the sum when they ran one after the other, the slowest
    /// when they ran together), and whether the cache answered. None for a call that read nothing.
    pub fn to_json(&self) -> Option<Value> {
        let counted = self.0.lock().unwrap();
        (counted.ran > 0 || counted.cached).then(|| {
            json!({"ran": counted.ran, "total_ms": counted.total_ms,
                "slowest_ms": counted.slowest_ms, "cached": counted.cached})
        })
    }
}

/// What was read, by key, for `KEPT_MS`. A write drops it all; a read that began before that drop
/// does not put back what it read (`generation`).
pub struct Kept<T> {
    inner: Mutex<Inner<T>>,
}

struct Inner<T> {
    generation: u64,
    entries: HashMap<String, (u64, T)>,
    /// The reads of a key running now, which a call that comes meanwhile is given (`once`).
    reading: HashMap<String, Reading<T>>,
}

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Kept {
            inner: Mutex::new(Inner {
                generation: 0,
                entries: HashMap::new(),
                reading: HashMap::new(),
            }),
        }
    }
}

impl<T: Clone> Kept<T> {
    /// What was read for `key` less than `KEPT_MS` ago, and how many milliseconds ago.
    pub fn get(&self, key: &str) -> Option<(T, u64)> {
        let now = now_ms();
        let mut inner = self.inner.lock().unwrap();
        inner
            .entries
            .retain(|_, (at, _)| now.saturating_sub(*at) < KEPT_MS);
        inner
            .entries
            .get(key)
            .map(|(at, kept)| (kept.clone(), now.saturating_sub(*at)))
    }

    /// `read` of `key`, unless a read of it is running: then what that read gives, its failure
    /// included, so that calls at once ask once. Nothing is kept here: `read` puts what it wants.
    pub async fn once(
        &self,
        key: &str,
        read: impl Future<Output = Result<T, String>>,
    ) -> Result<T, String> {
        // A call reads once at most: when it does, it is given nothing to wait for any more.
        let mut read = Some(read);
        loop {
            let turn = {
                let mut inner = self.inner.lock().unwrap();
                match inner.reading.get(key) {
                    Some(running) => Turn::Wait(running.clone()),
                    None => {
                        let (said, running) = tokio::sync::watch::channel(None);
                        inner.reading.insert(key.to_owned(), running);
                        Turn::Read(said)
                    }
                }
            };
            match turn {
                Turn::Read(said) => {
                    let _ended = Ended { kept: self, key };
                    let read = read.take().expect("a call reads once").await;
                    said.send_replace(Some(read.clone()));
                    return read;
                }
                // A read whose call went away gives nothing: this call reads in its place.
                Turn::Wait(mut running) => {
                    if let Ok(read) = running.wait_for(Option::is_some).await {
                        return read.clone().expect("a read that ended");
                    }
                }
            }
        }
    }

    /// The generation to hand to `put`, taken before the read begins.
    pub fn generation(&self) -> u64 {
        self.inner.lock().unwrap().generation
    }

    /// Keeps `value` for `key`, unless something was dropped since `generation`.
    pub fn put(&self, key: String, value: T, generation: u64) {
        let mut inner = self.inner.lock().unwrap();
        if inner.generation == generation {
            inner.entries.insert(key, (now_ms(), value));
        }
    }

    /// Drops everything kept, and keeps what the reads that are running find: they began before
    /// what changed.
    pub fn drop_all(&self) {
        let mut inner = self.inner.lock().unwrap();
        inner.generation += 1;
        inner.entries.clear();
    }
}

/// What a read running now will give, once it ends.
type Reading<T> = tokio::sync::watch::Receiver<Option<Result<T, String>>>;

/// Whether a call reads, saying what it read, or waits for the read running.
enum Turn<T> {
    Read(tokio::sync::watch::Sender<Option<Result<T, String>>>),
    Wait(Reading<T>),
}

/// Ends the read of `key` when its call ends, given or dropped.
struct Ended<'a, T> {
    kept: &'a Kept<T>,
    key: &'a str,
}

impl<T> Drop for Ended<'_, T> {
    fn drop(&mut self) {
        self.kept.inner.lock().unwrap().reading.remove(self.key);
    }
}

/// The age of a cached read, as the result says it.
pub fn age_text(age_ms: u64) -> String {
    format!("as read {} s ago", age_ms / 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drop_stops_the_read_that_began_before_it_from_being_kept() {
        let kept: Kept<u8> = Kept::default();
        kept.put("acme/api#12".into(), 1, kept.generation());
        let began = kept.generation();
        kept.drop_all();

        kept.put("acme/api#12".into(), 1, began);

        assert!(kept.get("acme/api#12").is_none());
        kept.put("acme/api#12".into(), 2, kept.generation());
        assert_eq!(kept.get("acme/api#12").map(|(value, _)| value), Some(2));
    }

    #[tokio::test]
    async fn calls_at_once_are_given_one_read_its_failure_included() {
        let kept: Kept<u8> = Kept::default();
        let first = kept.once("acme/api#12", async {
            tokio::task::yield_now().await;
            Err("timed out".to_owned())
        });
        let second = kept.once("acme/api#12", async { panic!("read a second time") });

        let (first, second) = futures::join!(first, second);

        assert_eq!(first, Err("timed out".to_owned()));
        assert_eq!(second, first);
        // Nothing failed is kept, and the read ended: the next call reads.
        assert!(kept.get("acme/api#12").is_none());
        assert_eq!(kept.once("acme/api#12", async { Ok(3) }).await, Ok(3));
    }

    #[tokio::test]
    async fn a_call_waiting_on_a_read_whose_call_went_away_reads_itself() {
        let kept: Kept<u8> = Kept::default();
        let mut first = Box::pin(kept.once("acme/api#12", std::future::pending()));
        let mut second = Box::pin(kept.once("acme/api#12", async { Ok(2) }));
        assert!(futures::poll!(&mut first).is_pending(), "the first reads");
        assert!(futures::poll!(&mut second).is_pending(), "the second waits");

        drop(first);

        assert_eq!(second.await, Ok(2));
    }
}
