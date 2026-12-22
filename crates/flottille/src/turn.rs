//! The turn of the changes answered off the runtime's thread (`daemon::aside`): one is played at a
//! time, as when that thread answered them all, and what waits too long for it learns which one
//! holds it. A folder of the user's, which may never answer, is read outside the turn
//! ([`outside`]). A request played there also knows whether its client still waits ([`lost`]).

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::OwnedMutexGuard;

/// The turn, and the method that has it now.
#[derive(Clone, Default)]
pub struct Turns {
    changing: Arc<tokio::sync::Mutex<()>>,
    holder: Arc<Mutex<Option<String>>>,
}

/// A request's own state, which its thread and the one that waits for its answer both read.
#[derive(Default)]
pub struct Asking {
    /// It waits for its turn.
    pub waits: AtomicBool,
    /// Its client was told it did not answer: what it did not change yet, it does not.
    pub lost: AtomicBool,
}

/// The turn of one change, until it goes.
pub struct Turn {
    turns: Turns,
    method: String,
    _held: OwnedMutexGuard<()>,
}

impl Drop for Turn {
    fn drop(&mut self) {
        *self.turns.named() = None;
    }
}

impl Turns {
    fn named(&self) -> std::sync::MutexGuard<'_, Option<String>> {
        self.holder.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The method that has the turn.
    pub fn holder(&self) -> Option<String> {
        self.named().clone()
    }

    /// The turn of `method`, once the ones before it are done.
    pub async fn take(&self, method: &str, asking: &Asking) -> Turn {
        asking.waits.store(true, Ordering::SeqCst);
        let held = self.changing.clone().lock_owned().await;
        self.taken(method, asking, held)
    }

    fn taken(&self, method: &str, asking: &Asking, held: OwnedMutexGuard<()>) -> Turn {
        *self.named() = Some(method.to_owned());
        asking.waits.store(false, Ordering::SeqCst);
        Turn {
            turns: self.clone(),
            method: method.to_owned(),
            _held: held,
        }
    }
}

thread_local! {
    /// What the request this thread plays holds.
    static PLAYED: RefCell<Option<(Arc<Asking>, Option<Turn>)>> = const { RefCell::new(None) };
}

/// Lets go of what the thread held for a request, one that panicked too: the thread is used again.
struct Played;

impl Drop for Played {
    fn drop(&mut self) {
        drop(PLAYED.take());
    }
}

/// `serve`, on a blocking thread, as the request `asking` with its `turn`.
pub fn played<T>(asking: Arc<Asking>, turn: Option<Turn>, serve: impl FnOnce() -> T) -> T {
    PLAYED.set(Some((asking, turn)));
    let _played = Played;
    serve()
}

/// `read`, which asks a folder of the user's, with the turn let go meanwhile and taken again
/// after: what was read before it may have changed since. Played as it is where no turn is held.
pub fn outside<T>(read: impl FnOnce() -> T) -> T {
    let turn = PLAYED.with_borrow_mut(|played| played.as_mut()?.1.take());
    let Some(turn) = turn else {
        return read();
    };
    let (turns, method) = (turn.turns.clone(), turn.method.clone());
    drop(turn);
    let read = read();
    let asking = PLAYED.with_borrow(|played| played.as_ref().map(|(asking, _)| asking.clone()));
    if let Some(asking) = asking {
        asking.waits.store(true, Ordering::SeqCst);
        let held = turns.changing.clone().blocking_lock_owned();
        let turn = turns.taken(&method, &asking, held);
        PLAYED.with_borrow_mut(|played| {
            if let Some(played) = played {
                played.1 = Some(turn);
            }
        });
    }
    read
}

/// Gives the turn up for good: what the request changes is written, and what is left of its answer
/// reads a folder of the user's.
pub fn done() {
    drop(PLAYED.with_borrow_mut(|played| played.as_mut()?.1.take()));
}

/// Whether the client of the request this thread plays was told it did not answer: it may have
/// asked again since, so what is not written yet is not.
pub fn lost() -> bool {
    PLAYED.with_borrow(|played| {
        played
            .as_ref()
            .is_some_and(|(asking, _)| asking.lost.load(Ordering::SeqCst))
    })
}

/// The refusal of a change whose client no longer waits, before it writes.
pub fn still_asked() -> Result<(), crate::projects::Failure> {
    match lost() {
        true => Err(crate::projects::Failure::new(
            "unavailable",
            "its client no longer waits for it: nothing was changed",
        )),
        false => Ok(()),
    }
}
