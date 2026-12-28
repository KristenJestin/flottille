//! The usage limits on the phone (`docs/design.md` §5.9): what the bar over a composer, the rows and
//! the line of an account say, on the phone's clock, and what the user chooses there. What the bar
//! says and when is `flottille_protocol::limit_bar`'s, the words `usage_limits`', both the window's.

use std::sync::Arc;

use flottille_protocol::limit_bar::{Bar, Ends};
use flottille_protocol::usage_limits::{
    self, Clock, DONT_RESUME, NOT_CHOSEN, NOT_CONTINUED, NOT_TRIED, RESUME, TRY_NOW,
    WAITING_UNREAD, Wait, Waiter, Waiting,
};
use serde_json::json;

use crate::MobileError;
use crate::mobile::{Core, Note};
use crate::view::RoomView;

/// The phone's time zone: how far east of UTC its clock is at an instant, in seconds.
#[uniffi::export(with_foreign)]
pub trait Offsets: Send + Sync {
    fn at(&self, ms: u64) -> i32;
}

/// What a tap on the bar's control does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum LimitAct {
    /// It goes on by itself at the reset ([`Core::quota_resume`]), or does not any more.
    Resume,
    DontResume,
    /// It tries at once ([`Core::quota_try`]).
    Try,
    /// The line of a limit near is closed ([`Core::close_limit`]).
    Close,
}

/// What the bar over a composer says.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct LimitBarSaid {
    pub title: String,
    /// What follows it, empty for nothing.
    pub detail: String,
    /// What it offers, and the words of its button.
    pub act: Option<LimitAct>,
    pub button: String,
    /// The button takes a tap: nothing it asked is on its way.
    pub enabled: bool,
    /// Drawn in no colour: near the limit, or nothing goes on by itself.
    pub quiet: bool,
    /// The limit is over, said for a moment.
    pub over: bool,
    pub trying: bool,
    /// What came meanwhile, counted: `3 things wait for it`.
    pub waiting: Option<String>,
}

/// One that waits at a usage limit.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct LimitWaiter {
    /// What tells it from the others.
    pub id: String,
    /// Its wait, as its row in the view gives it.
    pub wait: String,
    /// Its name, for a bot.
    pub bot: Option<String>,
}

/// The line of a limit two or more wait on: whose it is, who waits and until when.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct LimitLine {
    pub key: String,
    pub title: String,
    pub who: String,
    pub when: String,
    /// How much of each account and provider there is is used, the limited one first.
    pub rooms: Vec<RoomView>,
}

/// One of the things that wait for a session or a bot at its limit.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct WaitingView {
    pub id: String,
    /// Who or what it is from: `Ada`, `Command`, `Request`.
    pub who: String,
    pub said: String,
    /// When it came: `11:04`, `Sat 26 Dec, 11:04`.
    pub when: String,
}

/// What a row says of its wait.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct LimitRow {
    pub id: String,
    /// `resumes Sun 27 Dec, 13:00`; empty when a line says it for several.
    pub said: String,
    /// The whole of it, for its mark.
    pub whole: String,
}

/// What the list says of the usage limits.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct LimitsSaid {
    pub lines: Vec<LimitLine>,
    pub rows: Vec<LimitRow>,
}

/// What the bar `bar` (`ConversationView::limit`) says at `now`; `whom` is whom what came waits for,
/// a bot by its name, empty for a session. `None` when it says nothing.
#[uniffi::export]
pub fn limit_bar_said(
    bar: String,
    whom: String,
    now: u64,
    twelve: bool,
    offsets: Arc<dyn Offsets>,
) -> Option<LimitBarSaid> {
    let bar: Bar = serde_json::from_str(&bar).ok()?;
    let offset = |ms: u64| i64::from(offsets.at(ms));
    let clock = Clock {
        now,
        offset: &offset,
        twelve,
    };
    let line = bar.line(&clock, None)?;
    let (act, button) = match line.ends {
        Ends::Choice(true) => (Some(LimitAct::DontResume), DONT_RESUME),
        Ends::Choice(false) => (Some(LimitAct::Resume), RESUME),
        Ends::Try(_) => (Some(LimitAct::Try), TRY_NOW),
        Ends::Closes => (Some(LimitAct::Close), "Dismiss"),
        Ends::Nothing => (None, ""),
    };
    let whom = if whom.is_empty() { "it" } else { &whom };
    Some(LimitBarSaid {
        act,
        button: button.to_owned(),
        enabled: !line.trying && !bar.choosing(),
        quiet: line.quiet,
        over: line.over,
        trying: line.trying,
        waiting: bar.wait().and_then(|wait| wait.waiting_said(whom)),
        title: line.title,
        detail: line.detail,
    })
}

/// What the list says at `now` of the usage limits `waiters` wait on: one line for each that two or
/// more wait on, and what each row says.
#[uniffi::export]
pub fn limits_said(
    waiters: Vec<LimitWaiter>,
    now: u64,
    twelve: bool,
    offsets: Arc<dyn Offsets>,
) -> LimitsSaid {
    let offset = |ms: u64| i64::from(offsets.at(ms));
    let clock = Clock {
        now,
        offset: &offset,
        twelve,
    };
    let waits: Vec<(&LimitWaiter, Wait)> = waiters
        .iter()
        .filter_map(|waiter| Some((waiter, serde_json::from_str(&waiter.wait).ok()?)))
        .collect();
    let on: Vec<Waiter> = waits
        .iter()
        .map(|(waiter, wait)| Waiter {
            wait,
            bot: waiter.bot.as_deref(),
        })
        .collect();
    let lines = usage_limits::account_lines(&on, &clock);
    let rows = waits
        .iter()
        .map(|(waiter, wait)| LimitRow {
            id: waiter.id.clone(),
            said: match usage_limits::gathered(&lines, wait) {
                true => String::new(),
                false => wait.row(&clock),
            },
            whole: wait.said(&clock),
        })
        .collect();
    let lines = lines.into_iter().map(|line| LimitLine {
        key: line.key,
        title: line.title,
        who: line.who,
        when: line.when,
        rooms: line.places.iter().map(RoomView::of).collect(),
    });
    LimitsSaid {
        lines: lines.collect(),
        rows,
    }
}

/// The refusal `error`, led by what was not done.
fn not_done(what: &str, error: MobileError) -> MobileError {
    let said = |why: String| format!("{what}: {why}");
    match error {
        MobileError::Refused { why } => MobileError::Refused { why: said(why) },
        MobileError::Gone { why } => MobileError::Gone { why: said(why) },
        MobileError::Unanswered { why } => MobileError::Unanswered { why: said(why) },
    }
}

#[uniffi::export]
impl Core {
    /// The user's choice for the session or the bot `agent` of `machine`, on the page followed:
    /// whether it goes on by itself at the reset (`agent.quota_resume`). The bar shows it at once,
    /// and goes back when its machine refuses.
    pub async fn quota_resume(
        &self,
        machine: String,
        agent: String,
        resume: bool,
    ) -> Result<(), MobileError> {
        if !self.inner.state().view.choose(&machine, &agent, resume) {
            return Ok(());
        }
        self.inner.note(Note::Changed);
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                let asked = json!({"agent": agent, "resume": resume});
                let answer = inner.call(&machine, "agent.quota_resume", asked).await;
                let quota = answer.as_ref().ok().map(|answer| &answer["quota"]);
                inner.state().view.chosen(&machine, &agent, quota);
                inner.note(Note::Changed);
                answer.map(drop).map_err(|why| not_done(NOT_CHOSEN, why))
            })
            .await
    }

    /// The session or the bot `agent` of `machine`, on the page followed, tries now with what waits
    /// for it (`agent.quota_try`): the bar says so until it is answered.
    pub async fn quota_try(&self, machine: String, agent: String) -> Result<(), MobileError> {
        if !self.inner.state().view.try_now(&machine, &agent) {
            return Ok(());
        }
        self.inner.note(Note::Changed);
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                let asked = json!({"agent": agent});
                let answer = inner.call(&machine, "agent.quota_try", asked).await;
                if answer.is_err() {
                    inner.state().view.untried(&machine, &agent);
                    inner.note(Note::Changed);
                }
                answer.map(drop).map_err(|why| not_done(NOT_TRIED, why))
            })
            .await
    }

    /// The session `agent` of `machine` goes on on `room`, one its page offers (`agent.account`): at
    /// once when it waits at its usage limit, which its bar says meanwhile; else with its next turn,
    /// and what is said of it then. A refusal leaves it as it was.
    pub async fn go_on(
        &self,
        machine: String,
        agent: String,
        room: RoomView,
    ) -> Result<Option<String>, MobileError> {
        if !self.inner.state().view.go_on(&machine, &agent, &room.title) {
            return Ok(None);
        }
        self.inner.note(Note::Changed);
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                let mut asked = json!({"agent": agent, "provider": room.provider});
                if !room.account.is_empty() {
                    asked["account"] = room.account.into();
                }
                let answer = inner.call(&machine, "agent.account", asked).await;
                let now = answer.as_ref().is_ok_and(|answer| answer["now"] == true);
                inner.state().view.went_on(&machine, &agent, now);
                inner.note(Note::Changed);
                let answer = answer.map_err(|why| not_done(NOT_CONTINUED, why))?;
                Ok((!now).then(|| match answer["changes"] == true {
                    true => format!("Continues on {} with its next turn", room.title),
                    false => format!("Stays on {}", room.title),
                }))
            })
            .await
    }

    /// What came for the session or the bot `agent` of `machine` while it waits at its usage limit,
    /// the oldest first (`agent.waiting`), as read at `now`.
    pub async fn waiting(
        &self,
        machine: String,
        agent: String,
        now: u64,
        twelve: bool,
        offsets: Arc<dyn Offsets>,
    ) -> Result<Vec<WaitingView>, MobileError> {
        let inner = self.inner.clone();
        self.inner
            .on(async move {
                let answer = inner
                    .call(&machine, "agent.waiting", json!({"agent": agent}))
                    .await
                    .map_err(|why| not_done(WAITING_UNREAD, why))?;
                let offset = |ms: u64| i64::from(offsets.at(ms));
                let clock = Clock {
                    now,
                    offset: &offset,
                    twelve,
                };
                let things = Waiting::list(&answer).into_iter();
                Ok(things
                    .map(|thing| WaitingView {
                        when: thing.when(&clock),
                        id: thing.id,
                        who: thing.who,
                        said: thing.said,
                    })
                    .collect())
            })
            .await
    }

    /// The user closed the line of a limit near on the page followed: it is closed for every session
    /// of its account until that reset, and kept on the phone.
    pub fn close_limit(&self) {
        self.inner.close_limit();
        self.inner.note(Note::Changed);
    }
}
