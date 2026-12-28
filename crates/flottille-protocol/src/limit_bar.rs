//! What stands over a composer at a usage limit (`docs/design.md` §5.9), decided once for every
//! client: the wait a session's machine says, a try and how it ends, the end of the limit said for
//! a moment, the line of a limit near. A client gives what it reads and hears, draws [`Bar::line`],
//! and runs the one timer [`Folding`] asks for.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::usage_limits::{Clock, LIFTED, Near, RESET, RESUMING, Wait};

/// How long the bar says that the limit is over, in milliseconds.
pub const OVER_MS: u64 = 1700;

/// What the bar shows beside what its session waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum News {
    /// A turn tries: the user wrote, asked it, or nobody knew when it resets.
    Trying,
    /// The limit is over, before its reset (`early`); the session goes on by itself (`resuming`).
    Over { early: bool, resuming: bool },
}

/// What the bar offers at its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ends {
    /// The choice of what happens at the reset, and what it is now.
    Choice(bool),
    /// `Try now`, and whether a try runs: never of a machine of before, which takes none.
    Try(bool),
    /// Near the limit: it is closed.
    Closes,
    Nothing,
}

/// What the bar says.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub title: String,
    pub detail: String,
    pub ends: Ends,
    /// Drawn quiet, in no colour: near the limit, or nothing goes on by itself.
    pub quiet: bool,
    pub over: bool,
    pub trying: bool,
}

impl Line {
    /// The whole of it in one line.
    pub fn words(&self) -> String {
        match self.detail.is_empty() {
            true => self.title.clone(),
            false => format!("{} · {}", self.title, self.detail),
        }
    }
}

/// What becomes of the timer that ends what is said for a moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Folding {
    /// As it was.
    Kept,
    /// [`Bar::fold`] is due in [`OVER_MS`], from now.
    Soon,
    /// None is due any more.
    Dropped,
}

/// What a change asks of the client that made it.
#[must_use]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moved {
    /// The bar is drawn again.
    pub drawn: bool,
    pub folding: Folding,
}

impl Moved {
    const NOT: Moved = Moved {
        drawn: false,
        folding: Folding::Kept,
    };

    fn drawn(folding: Folding) -> Moved {
        Moved {
            drawn: true,
            folding,
        }
    }
}

/// The bar of one session or bot.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Bar {
    wait: Option<Wait>,
    /// The last wait, whose words a try and the end of the limit still need.
    kept: Option<Wait>,
    near: Option<Near>,
    news: Option<News>,
    /// The turn that tries was seen running.
    ran: bool,
    /// The choice asked, until the daemon answers.
    asked: Option<bool>,
    /// Where the user has it go on, until the daemon answers.
    #[serde(default)]
    going: Option<String>,
}

impl Bar {
    /// What it waits for.
    pub fn wait(&self) -> Option<&Wait> {
        self.wait.as_ref()
    }

    /// The limit it comes near.
    pub fn near(&self) -> Option<&Near> {
        self.near.as_ref()
    }

    pub fn trying(&self) -> bool {
        self.news == Some(News::Trying)
    }

    /// A choice was asked, and is not answered.
    pub fn choosing(&self) -> bool {
        self.asked.is_some()
    }

    /// What its machine says of the session: its wait, the limit it comes near, whether its turn
    /// runs.
    pub fn set(&mut self, wait: Option<Wait>, near: Option<Near>, running: bool) -> Moved {
        let before = (self.wait.clone(), self.near.clone(), self.news);
        let mut folding = Folding::Kept;
        if self.trying() {
            // Its events may be another page's to hear: its machine says how the try ended too.
            let refused_since = |wait: &Wait| {
                let kept = self.kept.as_ref();
                kept.is_none_or(|kept| kept.limited_at != wait.limited_at)
            };
            match &wait {
                Some(wait) if refused_since(wait) => self.news = None,
                _ if self.ran && !running => self.news = None,
                // Over before it was seen running, or not started yet: a moment tells.
                None if !running => folding = Folding::Soon,
                _ if running => folding = Folding::Dropped,
                _ => {}
            }
            self.ran |= running;
        }
        if wait.is_some() {
            self.kept = wait.clone();
        }
        self.wait = wait;
        self.near = near;
        Moved {
            drawn: (self.wait.clone(), self.near.clone(), self.news) != before,
            folding,
        }
    }

    /// Takes an event of the session as it comes, at `now`: its wait began again, or ended and why,
    /// and the first sign that a try is answered.
    pub fn hear(&mut self, name: &str, data: &Value, now: u64) -> Moved {
        let Some(kept) = &self.kept else {
            return Moved::NOT;
        };
        let early = kept.reset_at.is_none_or(|at| now < at);
        let unsure = kept.reset_at.is_none();
        let trying = self.trying();
        match name {
            "agent.quota" if data["limited"] == true => {
                if !trying {
                    return Moved::NOT;
                }
                self.news = None;
                // Until its machine says it again.
                self.wait = self.wait.take().or_else(|| self.kept.clone());
                Moved::drawn(Folding::Kept)
            }
            "agent.quota" => match data["why"].as_str() {
                Some("the user wrote") => self.tries(),
                Some("resumed") if unsure => self.tries(),
                Some("resumed") => self.over(early, true),
                Some("a turn ran" | "the quota reset") => self.over(early, false),
                _ => Moved::NOT,
            },
            "agent.message" | "agent.thought" | "agent.tool_call" if trying => {
                self.over(early, false)
            }
            "agent.turn_ended" if trying => match data["stop_reason"].as_str() {
                // It says nothing of the limit.
                Some("failed" | "cancelled" | "interrupted") => {
                    self.news = None;
                    Moved::drawn(Folding::Kept)
                }
                _ => self.over(early, false),
            },
            _ => Moved::NOT,
        }
    }

    fn tries(&mut self) -> Moved {
        self.news = Some(News::Trying);
        self.ran = false;
        Moved::drawn(Folding::Dropped)
    }

    fn over(&mut self, early: bool, resuming: bool) -> Moved {
        self.news = Some(News::Over { early, resuming });
        self.wait = None;
        Moved::drawn(Folding::Soon)
    }

    /// What it said for a moment is said.
    pub fn fold(&mut self) {
        self.news = None;
    }

    /// The user's choice of what happens at the reset, as shown: what was asked while the daemon has
    /// not answered. `None` while there is no reset to choose for.
    pub fn choice(&self) -> Option<bool> {
        let wait = self.wait.as_ref()?;
        wait.reset_at?;
        Some(self.asked.unwrap_or(wait.resume))
    }

    /// The user chose: whether the daemon is to be asked (`agent.quota_resume`).
    pub fn choose(&mut self, resume: bool) -> bool {
        let asks = self.asked.is_none() && self.choice() != Some(resume);
        if asks {
            self.asked = Some(resume);
        }
        asks
    }

    /// The daemon's answer to a choice: `taken`, its machine says it next; refused, it goes back.
    pub fn chosen(&mut self, taken: bool) {
        if let (Some(wait), Some(asked), true) = (&mut self.wait, self.asked.take(), taken) {
            wait.resume = asked;
        }
    }

    /// The user has it go on on `there`: whether the daemon is to be asked (`agent.account`).
    pub fn go_on(&mut self, there: &str) -> bool {
        let asks = self.going.is_none();
        if asks {
            self.going = Some(there.to_owned());
        }
        asks
    }

    /// The daemon's answer to it: `taken`, its machine says it next; refused, it waits as before.
    pub fn went_on(&mut self, taken: bool) {
        if let (Some(wait), Some(there), true) = (&mut self.wait, self.going.take(), taken) {
            wait.continuing = Some(there);
        }
    }

    /// The user tries now: what it asks of the client when the daemon is to be asked
    /// (`agent.quota_try`), `None` while something else is said.
    pub fn try_now(&mut self) -> Option<Moved> {
        self.news.is_none().then(|| self.tries())
    }

    /// The daemon refused to try: nothing tries.
    pub fn untried(&mut self) {
        if self.trying() {
            self.news = None;
        }
    }

    /// What the bar says on `clock`, `None` when nothing. The line of a limit near is left out when
    /// one of `closed` ([`Near::closing`]) closed it.
    pub fn line(&self, clock: &Clock, closed: Option<&HashMap<String, u64>>) -> Option<Line> {
        let plain = |title: String, detail: String| Line {
            title,
            detail,
            ends: Ends::Nothing,
            quiet: false,
            over: false,
            trying: false,
        };
        match self.news {
            Some(News::Over { early, resuming }) => {
                let title = if early { LIFTED } else { RESET };
                let detail = if resuming { RESUMING } else { "" };
                return Some(Line {
                    over: true,
                    ..plain(title.to_owned(), detail.to_owned())
                });
            }
            Some(News::Trying) => {
                let wait = self.kept.as_ref()?;
                return Some(Line {
                    ends: match wait.tries {
                        true => Ends::Try(true),
                        false => Ends::Nothing,
                    },
                    trying: true,
                    ..plain(wait.title().to_owned(), wait.trying())
                });
            }
            None => {}
        }
        if let Some(wait) = &self.wait {
            // Asked here, or on another of the user's clients.
            if let Some(there) = self.going.as_ref().or(wait.continuing.as_ref()) {
                return Some(Line {
                    trying: true,
                    ..plain(wait.title().to_owned(), wait.going_on(there))
                });
            }
            let mut wait = wait.clone();
            wait.resume = self.choice().unwrap_or(wait.resume);
            let ends = match self.choice() {
                Some(resume) => Ends::Choice(resume),
                None if wait.tries => Ends::Try(false),
                None => Ends::Nothing,
            };
            return Some(Line {
                ends,
                quiet: ends == Ends::Choice(false),
                ..plain(wait.title().to_owned(), wait.detail(clock))
            });
        }
        let near = self
            .near
            .as_ref()
            .filter(|near| !closed.is_some_and(|closed| near.is_closed(closed, clock.now)))?;
        Some(Line {
            ends: Ends::Closes,
            quiet: true,
            ..plain(near.title(), near.detail(clock))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: u64 = 1_000_000;

    fn wait(reset_at: Option<u64>, limited_at: u64) -> Option<Wait> {
        Wait::of(
            &json!({"reset_at": reset_at, "resume": true, "limited_at": limited_at,
            "limit": "Weekly", "account": "Claude", "waiting": 0}),
        )
    }

    fn said(bar: &Bar) -> Option<String> {
        let clock = Clock {
            now: NOW,
            offset: &|_| 0,
            twelve: false,
        };
        bar.line(&clock, None).map(|line| line.words())
    }

    fn at(reset_at: Option<u64>) -> Bar {
        let mut bar = Bar::default();
        assert!(bar.set(wait(reset_at, 1), None, false).drawn);
        bar
    }

    #[test]
    fn a_limit_that_is_over_is_said_for_a_moment() {
        let mut bar = at(Some(NOW + 60_000));
        let over = |why: &str| json!({"limited": false, "why": why});
        let moved = bar.hear("agent.quota", &over("resumed"), NOW);
        assert_eq!(moved.folding, Folding::Soon);
        assert_eq!(said(&bar).unwrap(), "Limit lifted early · resuming");
        bar.fold();
        assert_eq!(said(&bar), None);

        let mut bar = at(Some(NOW));
        let _ = bar.hear("agent.quota", &over("the quota reset"), NOW);
        assert_eq!(said(&bar).unwrap(), "The limit has reset");
    }

    #[test]
    fn a_try_ends_with_its_first_sign_or_with_a_newer_refusal() {
        let mut bar = at(None);
        assert_eq!(bar.try_now().unwrap().folding, Folding::Dropped);
        assert_eq!(bar.try_now(), None, "one at a time");
        assert_eq!(
            said(&bar).unwrap(),
            "Usage limit reached · Weekly · trying…"
        );
        let mut answered = bar.clone();
        let _ = answered.hear("agent.message", &json!({}), NOW);
        assert_eq!(said(&answered).unwrap(), "Limit lifted early");
        // A read begun before says the wait of before.
        let _ = bar.set(wait(None, 1), None, false);
        assert!(bar.trying());
        let _ = bar.set(wait(None, 2), None, false);
        assert_eq!(
            said(&bar).unwrap(),
            "Usage limit reached · Weekly · reset time unknown"
        );
    }

    #[test]
    fn a_machine_of_before_is_offered_no_try() {
        let ends = |bar: &Bar| {
            let clock = Clock {
                now: NOW,
                offset: &|_| 0,
                twelve: false,
            };
            bar.line(&clock, None).unwrap().ends
        };
        assert_eq!(ends(&at(None)), Ends::Try(false));
        let mut bar = Bar::default();
        let before = Wait::of(&json!({"reset_at": null, "resume": false, "limited_at": 1}));
        let _ = bar.set(before, None, false);
        assert_eq!(
            said(&bar).unwrap(),
            "Usage limit reached · reset time unknown"
        );
        assert_eq!(ends(&bar), Ends::Nothing);
        // The user wrote: it tries, with no button either.
        let wrote = json!({"limited": false, "why": "the user wrote"});
        let _ = bar.hear("agent.quota", &wrote, NOW);
        assert_eq!(said(&bar).unwrap(), "Usage limit reached · trying…");
        assert_eq!(ends(&bar), Ends::Nothing);
    }

    #[test]
    fn a_session_that_goes_on_elsewhere_says_so_until_it_is_there() {
        let going = "Usage limit reached · Weekly · continuing on Claude · home…";
        let mut bar = at(Some(NOW + 60_000));
        assert!(bar.go_on("Claude · home"));
        assert!(!bar.go_on("Codex"), "one at a time");
        assert_eq!(said(&bar).unwrap(), going);
        let mut refused = bar.clone();
        refused.went_on(false);
        assert!(said(&refused).unwrap().contains("resumes"));
        bar.went_on(true);
        assert_eq!(said(&bar).unwrap(), going);
        // A daemon started again meanwhile says it too, then that it waits no more.
        let mut read = wait(Some(NOW + 60_000), 1).unwrap();
        let _ = bar.set(Some(read.clone()), None, false);
        assert!(said(&bar).unwrap().contains("resumes"), "it gave it up");
        read.continuing = Some("Claude · home".into());
        let _ = bar.set(Some(read), None, false);
        assert_eq!(said(&bar).unwrap(), going);
        let _ = bar.set(None, None, true);
        assert_eq!(said(&bar), None);
    }

    #[test]
    fn a_choice_is_shown_as_asked_until_it_is_answered() {
        let mut bar = at(Some(NOW + 60_000));
        assert!(!bar.choose(true), "it is so already");
        assert!(bar.choose(false));
        assert!(!bar.choose(true), "one at a time");
        assert!(said(&bar).unwrap().contains("resets"));
        let mut refused = bar.clone();
        refused.chosen(false);
        assert_eq!(refused.choice(), Some(true));
        bar.chosen(true);
        assert_eq!((bar.choice(), bar.choosing()), (Some(false), false));
    }

    #[test]
    fn a_bar_reads_back_as_it_was_written() {
        let mut bar = at(None);
        let _ = bar.try_now();
        let written = serde_json::to_string(&bar).unwrap();
        assert_eq!(serde_json::from_str::<Bar>(&written).unwrap(), bar);
    }
}
