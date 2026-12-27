//! What the user chose in the window, shown at once and kept by the daemon (#2517): a read of the
//! daemon begun before it kept the choice may answer after it, and says what was before. The choice
//! is held over what the reads say until one begun after the daemon's answer says it too. One that
//! says otherwise then is believed only [`LISTED_WITHIN`] after that answer: a machine lists what
//! changed on it to the others a moment after it answered.
//!
//! Each request goes on a thread of its own, so two quick ones could reach the daemon in the other
//! order: the next choice is asked once the one before it is answered.

use std::time::{Duration, Instant};

/// How long after its answer a change is listed by every machine.
pub(crate) const LISTED_WITHIN: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub(crate) struct Chosen {
    shown: bool,
    asked: bool,
    /// When the daemon answered what was asked; `None` while it has not.
    answered: Option<Instant>,
    /// Its machine had the time to list it.
    listed: bool,
}

impl Chosen {
    /// `shown` is chosen, and asked of the daemon.
    pub(crate) fn new(shown: bool) -> Self {
        Self {
            shown,
            asked: shown,
            answered: None,
            listed: false,
        }
    }

    pub(crate) fn shown(&self) -> bool {
        self.shown
    }

    /// The user chose again: whether it is to be asked now, or once the answer awaited came.
    pub(crate) fn choose(&mut self, shown: bool) -> bool {
        if self.answered.is_none() {
            self.shown = shown;
            return false;
        }
        *self = Self::new(shown);
        true
    }

    /// The daemon answered, at `at`: whether what is shown is to be asked now. What it refused
    /// goes back.
    pub(crate) fn answered(&mut self, kept: bool, at: Instant) -> bool {
        if !kept {
            self.shown = !self.asked;
        } else if self.shown != self.asked {
            *self = Self::new(self.shown);
            return true;
        }
        self.answered = Some(at);
        false
    }

    /// [`LISTED_WITHIN`] passed since the answer given at `at`.
    pub(crate) fn listed(&mut self, at: Instant) {
        self.listed |= self.answered == Some(at);
    }

    /// Whether a read begun at `begun` that says `said` is believed: the choice is held no more.
    pub(crate) fn settled(&self, begun: Instant, said: bool) -> bool {
        self.answered.is_some_and(|answered| begun > answered)
            && (said == self.shown || self.listed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn a_choice_is_held_until_a_read_begun_after_its_answer_says_it() {
        let start = Instant::now();
        let mut chosen = Chosen::new(false);
        assert!(!chosen.settled(start, false), "not answered yet");
        assert!(!chosen.answered(true, start + SECOND));
        // Begun before the answer: whatever it says, one behind it may say otherwise.
        assert!(!chosen.settled(start, true));
        assert!(!chosen.settled(start, false));
        assert!(chosen.settled(start + 2 * SECOND, false));
    }

    #[test]
    fn a_read_that_says_otherwise_is_believed_once_its_machine_listed_it() {
        let start = Instant::now();
        let mut chosen = Chosen::new(true);
        chosen.answered(true, start);
        let later = start + SECOND;
        assert!(!chosen.settled(later, false), "not listed yet");
        chosen.listed(start);
        assert!(chosen.settled(later, false));
    }

    #[test]
    fn a_choice_made_meanwhile_is_asked_once_the_one_before_is_answered() {
        let start = Instant::now();
        let mut chosen = Chosen::new(true);
        assert!(!chosen.choose(false));
        assert!(!chosen.shown());
        assert!(chosen.answered(true, start), "asked now");
        assert!(!chosen.answered(true, start + SECOND));
        assert!(chosen.choose(true), "nothing awaited: asked at once");
    }

    #[test]
    fn a_choice_refused_goes_back() {
        let mut chosen = Chosen::new(true);
        assert!(!chosen.answered(false, Instant::now()));
        assert!(!chosen.shown());
    }
}
