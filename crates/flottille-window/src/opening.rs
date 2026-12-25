//! Which opening of a form an answer is for. A form closes, and may be opened again, before the
//! daemon answers what it asked: the answer that comes then is not for what is being typed since.
//!
//! A form's dialog is an [`Opened`]. What it asks carries the [`For`] it gives ([`Opened::ask`]),
//! in the command and in its outcome, and the answer comes back to it by [`Opened::answered`],
//! which closes that opening and no other. A test of the window's rules refuses an answer that
//! closes a form by hand.

use std::sync::atomic::{AtomicU64, Ordering};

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
