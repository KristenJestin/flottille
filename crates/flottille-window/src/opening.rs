//! Which opening of a form an answer is for. A form closes, and may be opened again, before the
//! daemon answers what it asked: the answer that comes then is not for what is being typed since.
//!
//! A form's dialog is an [`Opened`]. What it asks carries the [`For`] it gives ([`Opened::ask`]),
//! in the command and in its outcome, and the answer comes back to it by [`Opened::answered`],
//! which closes that opening and no other. A test of the window's rules refuses an answer that
//! closes a form by hand.
//!
//! What is being saved outlives the page it was asked from: an [`Unread`] finds in a page made
//! again the saves of the one before it, which the `App` holds.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use gpui_design_system::ListRow;
use gpui_kit::{App, EntityId, Global};

use crate::commands::ShellOf;
use crate::providers::next_read;

/// One opening of one form. The numbers are the whole window's, never a form's own count: a page
/// made again would count from the start, and take the answers of the one before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Opening(u64);

impl Opening {
    fn new() -> Self {
        static LAST: AtomicU64 = AtomicU64::new(0);
        Self(LAST.fetch_add(1, Ordering::Relaxed))
    }
}

/// What a request was asked for (`what`, which its toast says), and the opening of the form it was
/// asked from. It holds nothing secret: it comes back whenever the answer does.
#[derive(Clone, Debug, PartialEq)]
pub struct For<T = ()> {
    opening: Option<Opening>,
    sent: Sent,
    pub what: T,
}

/// A request on its way. Its answer ends it ([`Opened::answered`]); so does its last copy dropped,
/// when no page is there to take the answer: a page that may be made again keeps none.
#[derive(Clone, Debug, Default)]
struct Sent(Arc<OnItsWay>);

impl PartialEq for Sent {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// When it was answered, as a read's number (`providers::next_read`): only one asked since says
/// what it did. 0 until then.
#[derive(Debug, Default)]
struct OnItsWay(Arc<AtomicU64>);

impl OnItsWay {
    fn end(&self) {
        if self.0.load(Ordering::Acquire) == 0 {
            self.0.store(next_read(), Ordering::Release);
        }
    }
}

impl Drop for OnItsWay {
    fn drop(&mut self) {
        self.end();
    }
}

impl<T> For<T> {
    /// Asked from no form: a row's menu, a switch, a confirmation.
    pub fn no_form(what: T) -> Self {
        Self {
            opening: None,
            sent: Sent::default(),
            what,
        }
    }
}

/// A form's dialog: closed, or open on `F` (what it edits), and whether what it asked is not
/// answered yet.
#[derive(Debug)]
pub struct Opened<F = ()> {
    now: Option<(Opening, F)>,
    waiting: bool,
}

impl<F> Default for Opened<F> {
    fn default() -> Self {
        Self {
            now: None,
            waiting: false,
        }
    }
}

impl<F> Opened<F> {
    /// Opens it on `on`: another opening, even of a form open already.
    pub fn open(&mut self, on: F) {
        self.now = Some((Opening::new(), on));
        self.waiting = false;
    }

    /// The user closes it.
    pub fn close(&mut self) {
        self.now = None;
        self.waiting = false;
    }

    pub fn is_open(&self) -> bool {
        self.now.is_some()
    }

    /// What it is open on.
    pub fn on(&self) -> Option<&F> {
        self.now.as_ref().map(|(_, on)| on)
    }

    /// What it is open on, changed as the user types and chooses.
    pub fn on_mut(&mut self) -> Option<&mut F> {
        self.now.as_mut().map(|(_, on)| on)
    }

    /// Whether this opening asked something that is not answered yet.
    pub fn is_waiting(&self) -> bool {
        self.waiting
    }

    /// What the request asked now is for: it goes with it, and comes back with its answer.
    pub fn ask<T>(&mut self, what: T) -> For<T> {
        self.waiting = self.is_open();
        For {
            opening: self.now.as_ref().map(|(opening, _)| *opening),
            sent: Sent::default(),
            what,
        }
    }

    /// The answer of `asked` came: `done`, the form it was asked from closes, else it stays to be
    /// corrected. Whether that form was still open: if not, a refusal is a toast.
    pub fn answered<T>(&mut self, asked: &For<T>, done: bool) -> bool {
        asked.sent.0.end();
        let its = asked.opening.is_some()
            && asked.opening == self.now.as_ref().map(|(opening, _)| *opening);
        if its {
            self.waiting = false;
            if done {
                self.now = None;
            }
        }
        its
    }
}

/// What a row, or its Edit, says while what it opens on is not known yet.
pub const OPENING: &str = "Opening…";

/// The row, saying whether its Edit waits: the tag unfolds, then folds away as it opens.
pub fn said_opening(row: ListRow, waits: bool) -> ListRow {
    match waits {
        true => row.tag(OPENING),
        false => row,
    }
}

/// The window's Edit that waits, whichever page holds what it is on: one at a time.
struct Waiting(Option<Opening>);

impl Global for Waiting {}

/// The user went to another page, pressed Escape or asked for something else: the Edit that waits
/// no longer opens. Whether one did.
pub fn forget_edit(cx: &mut App) -> bool {
    let waited = cx
        .try_global::<Waiting>()
        .is_some_and(|waiting| waiting.0.is_some());
    if waited {
        cx.set_global(Waiting(None));
        // Its row is drawn by a page this one does not know.
        cx.refresh_windows();
    }
    waited
}

/// What an Edit that waits is on, until it opens or [`forget_edit`].
#[derive(Debug)]
pub struct Next<T = String>(Option<(Opening, T)>);

impl<T> Default for Next<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T> Next<T> {
    /// Edit is asked on `on`, and waits: any other no longer does.
    pub fn wait(&mut self, on: T, cx: &mut App) {
        let opening = Opening::new();
        self.0 = Some((opening, on));
        cx.set_global(Waiting(Some(opening)));
        cx.refresh_windows();
    }

    /// What it waits on.
    pub fn on(&self, cx: &App) -> Option<&T> {
        let (opening, on) = self.0.as_ref()?;
        let waiting = cx.try_global::<Waiting>()?;
        (waiting.0 == Some(*opening)).then_some(on)
    }

    /// It waits no more: it opens, or another form does.
    pub fn take(&mut self, cx: &mut App) -> Option<T> {
        if self.on(cx).is_some() {
            forget_edit(cx);
            return self.0.take().map(|(_, on)| on);
        }
        self.0 = None;
        None
    }
}

/// The name of what a section shows when it is one value, for its [`Unread`].
pub const VALUE: &str = "value";

/// The saves of the window's forms, by the list or the value they are of. They belong to no page:
/// one is made again (another project's settings, then back) before the answer comes.
#[derive(Default)]
struct Saves(HashMap<Of, Vec<Saved>>);

impl Global for Saves {}

/// The window, the machine, and what of it is saved ("atlas/tasks").
type Of = (EntityId, Option<String>, String);

struct Saved {
    was: String,
    /// Its name once saved.
    now: String,
    /// See [`OnItsWay`].
    answered: Arc<AtomicU64>,
}

impl Saved {
    fn answered(&self) -> Option<u64> {
        Some(self.answered.load(Ordering::Acquire)).filter(|answered| *answered > 0)
    }
}

/// What a page read of a list or of a value, and what was saved of it since. Until it is read
/// again, the page still says the values of before the save: a form opened on them would show
/// them, and save them back. So Edit on one waits, and opens once a read asked after the answer
/// says what it is now.
#[derive(Debug)]
pub struct Unread {
    of: Of,
    /// The number of the last read taken (`providers::next_read`), the page's making at first:
    /// what it reads is asked after.
    read: u64,
    /// Edit was asked on it meanwhile, with the last read taken then.
    next: Next<(String, u64)>,
}

impl Unread {
    /// Of `what` on the machine of `shell`: the same name finds the same saves, whichever page
    /// asks.
    pub fn of(shell: &ShellOf, what: impl Into<String>) -> Self {
        let machine = shell.machine().map(str::to_owned);
        Self {
            of: (shell.entity_id(), machine, what.into()),
            read: next_read(),
            next: Next::default(),
        }
    }

    /// The save of `was` that `asked` goes with is sent, which names it `now`.
    pub fn saving<T>(&self, was: &str, now: &str, asked: &For<T>, cx: &mut App) {
        let saves = cx.default_global::<Saves>().0.entry(self.of.clone());
        let saves = saves.or_default();
        // The last one says when to read it.
        saves.retain(|saved| saved.was != was || saved.answered().is_none());
        saves.push(Saved {
            was: was.to_owned(),
            now: now.to_owned(),
            answered: asked.sent.0.0.clone(),
        });
    }

    fn saves<'a>(&self, cx: &'a App) -> &'a [Saved] {
        cx.try_global::<Saves>()
            .and_then(|saves| saves.0.get(&self.of))
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// Whether a save of it is not answered yet.
    pub fn is_saving(&self, cx: &App) -> bool {
        let mut saves = self.saves(cx).iter();
        saves.any(|saved| saved.answered().is_none())
    }

    /// Whether something was saved and is not read again: the next read matters.
    pub fn is_waiting(&self, cx: &App) -> bool {
        self.saves(cx)
            .iter()
            .any(|saved| saved.answered().is_none_or(|answered| answered > self.read))
    }

    /// Whether `on` was saved and not read again since. A save refused too: a machine that stopped
    /// answering may have done it.
    pub fn holds(&self, on: &str, cx: &App) -> bool {
        self.saves(cx)
            .iter()
            .filter(|saved| saved.was == on || saved.now == on)
            .any(|saved| saved.answered().is_none_or(|answered| answered > self.read))
    }

    /// Edit is asked on `on`: whether it waits. It is then what [`Self::read`] gives back.
    pub fn waits(&mut self, on: &str, cx: &mut App) -> bool {
        let waits = self.holds(on, cx);
        match waits {
            true => self.next.wait((on.to_owned(), self.read), cx),
            false => self.forget(cx),
        }
        waits
    }

    /// Edit is asked on `on`, which is read whole first: it waits for that read.
    pub fn reads_first(&mut self, on: &str, cx: &mut App) {
        self.next.wait((on.to_owned(), self.read), cx);
    }

    /// Whether Edit on `on` waits, which its row says ([`said_opening`]).
    pub fn is_awaited(&self, on: &str, cx: &App) -> bool {
        self.next.on(cx).is_some_and(|(next, _)| next == on)
    }

    /// Whether the read numbered `read` was asked before the last one taken: it says less, and is
    /// not taken.
    pub fn is_old(&self, read: u64) -> bool {
        read < self.read
    }

    /// The read numbered `read` came. What Edit was asked on, if it waits for nothing more: the
    /// name it has, or had if the save was refused.
    pub fn read(&mut self, read: u64, cx: &mut App) -> Option<[String; 2]> {
        self.read = self.read.max(read);
        let (next, _) = self.next.on(cx)?;
        if self.holds(next, cx) {
            return None;
        }
        let (was, since) = self.next.take(cx)?;
        let now = self
            .saves(cx)
            .iter()
            .filter(|saved| saved.answered().is_some_and(|answered| answered > since))
            .fold(was.clone(), |now, saved| match saved.was == now {
                true => saved.now.clone(),
                false => now,
            });
        Some([now, was])
    }

    /// The answer of a save said what it is now: it is as read since.
    pub fn known(&mut self, cx: &mut App) -> Option<[String; 2]> {
        self.read(next_read(), cx)
    }

    /// Another form is opened: what Edit was asked on no longer opens over it.
    pub fn forget(&mut self, cx: &mut App) {
        self.next.take(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_closes_the_opening_it_was_asked_from() {
        let mut form = Opened::default();
        form.open("tracker");
        let asked = form.ask(());
        assert!(form.is_waiting());
        assert!(form.answered(&asked, false), "refused, it stays");
        assert!(!form.is_waiting());
        assert_eq!(form.on(), Some(&"tracker"));
        let asked = form.ask(());
        assert!(form.answered(&asked, true));
        assert!(!form.is_open());
    }

    #[test]
    fn an_answer_leaves_another_opening_as_it_is() {
        let mut form = Opened::default();
        form.open(());
        let late = form.ask(());
        form.close();
        assert!(!form.answered(&late, false), "its form is gone");
        form.open(());
        let asked = form.ask(());
        for done in [true, false] {
            assert!(!form.answered(&late, done));
            assert!(!form.answered(&For::no_form(()), done));
            assert!(form.is_open() && form.is_waiting());
        }
        assert!(form.answered(&asked, true));
    }

    #[test]
    fn a_form_made_again_takes_no_answer_of_the_one_before_it() {
        let mut before = Opened::default();
        before.open(());
        let late = before.ask(());
        let mut again = Opened::default();
        again.open(());
        assert!(!again.answered(&late, true));
        assert!(again.is_open());
    }
}
