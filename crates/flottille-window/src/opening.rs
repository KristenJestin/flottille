//! Which opening of a form an answer is for. A form closes, and may be opened again, before the
//! daemon answers what it asked: the answer that comes then is not for what is being typed since.
//!
//! A form's dialog is an [`Opened`]. What it asks carries the [`For`] it gives ([`Opened::ask`]),
//! in the command and in its outcome, and the answer comes back to it by [`Opened::answered`],
//! which closes that opening and no other. A test of the window's rules refuses an answer that
//! closes a form by hand.

use std::sync::atomic::{AtomicU64, Ordering};

use gpui_design_system::ListRow;
use gpui_kit::{App, Global};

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
    pub what: T,
}

impl<T> For<T> {
    /// Asked from no form: a row's menu, a switch, a confirmation.
    pub fn no_form(what: T) -> Self {
        Self {
            opening: None,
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
            what,
        }
    }

    /// The answer of `asked` came: `done`, the form it was asked from closes, else it stays to be
    /// corrected. Whether that form was still open: if not, a refusal is a toast.
    pub fn answered<T>(&mut self, asked: &For<T>, done: bool) -> bool {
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

/// What a form saved and that is not read again since. The list still says the values of before the
/// save: a form opened on them would show them, and save them back. So Edit on one waits, and opens
/// once a read asked after the answer says what it is now.
#[derive(Debug, Default)]
pub struct Unread {
    saved: Vec<Saved>,
    /// Edit was asked on it meanwhile.
    next: Next,
}

#[derive(Debug)]
struct Saved {
    was: String,
    /// Its name once saved.
    now: String,
    /// The number of the last read asked when its answer came; none until it does.
    answered: Option<u64>,
}

impl Unread {
    /// A save of `was` is sent, which names it `now`.
    pub fn saving(&mut self, was: &str, now: &str) {
        self.saved.push(Saved {
            was: was.to_owned(),
            now: now.to_owned(),
            answered: None,
        });
    }

    /// The save of `was` is answered, `read` being the last read asked: only one asked since says
    /// what it is now. A refusal too: a machine that stopped answering may have saved it.
    pub fn answered(&mut self, was: &str, read: u64) {
        if let Some(saved) = self
            .saved
            .iter_mut()
            .find(|saved| saved.was == was && saved.answered.is_none())
        {
            saved.answered = Some(read);
        }
    }

    /// Edit is asked on `on`: whether it waits. It is then what [`Self::read`] gives back.
    pub fn waits(&mut self, on: &str, cx: &mut App) -> bool {
        let waits = self.holds(on);
        match waits {
            true => self.next.wait(on.to_owned(), cx),
            false => self.forget(cx),
        }
        waits
    }

    /// Edit is asked on `on`, which is read whole first: it waits for that read.
    pub fn reads_first(&mut self, on: &str, cx: &mut App) {
        self.next.wait(on.to_owned(), cx);
    }

    /// Whether Edit on `on` waits, which its row says ([`said_opening`]).
    pub fn is_awaited(&self, on: &str, cx: &App) -> bool {
        self.next.on(cx).is_some_and(|next| next == on)
    }

    fn holds(&self, on: &str) -> bool {
        self.saved
            .iter()
            .any(|saved| saved.was == on || saved.now == on)
    }

    /// The read numbered `read` came. What Edit was asked on, if it waits for nothing more: the
    /// name it has, or had if the save was refused.
    pub fn read(&mut self, read: u64, cx: &mut App) -> Option<[String; 2]> {
        let (known, saved): (Vec<_>, _) = std::mem::take(&mut self.saved)
            .into_iter()
            .partition(|saved| saved.answered.is_some_and(|answered| answered < read));
        self.saved = saved;
        if self.next.on(cx).is_some_and(|next| self.holds(next)) {
            return None;
        }
        let was = self.next.take(cx)?;
        let now = known
            .into_iter()
            .rfind(|saved| saved.was == was)
            .map_or_else(|| was.clone(), |saved| saved.now);
        Some([now, was])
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
