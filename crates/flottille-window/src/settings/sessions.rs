//! Agents, the sessions: when they end by themselves, resume and remind.

use gpui_design_system::{Toast, toast};
use gpui_kit::Context;

use super::SettingsPage;
use crate::actions::{Command, SessionsSetting};
use crate::sentences::say;

/// The days the Sessions select offers. The daemon takes any number from 1 to 90
/// (`docs/protocol.md`): a file edited by hand keeps its own, shown as one more option.
pub const DAYS: [u64; 7] = [1, 3, 7, 14, 30, 60, 90];

/// The minutes the reminder's select offers. The daemon takes any number from 1 to 30
/// (`docs/protocol.md`): a file edited by hand keeps its own, shown as one more option.
pub const REMIND_MINUTES: [u64; 7] = [1, 2, 3, 5, 10, 15, 30];

impl SettingsPage {
    /// Whether the daemon said the setting of inactive sessions.
    pub fn sessions_known(&self) -> bool {
        self.sessions.is_some()
    }

    /// The days as the daemon last said them (`Some(None)` is off), whatever was asked since.
    pub fn sessions_said(&self) -> Option<Option<u64>> {
        self.sessions
    }

    /// The days the page shows (`None` is off): what it was asked to become while the daemon has
    /// not answered.
    pub fn sessions_days(&self) -> Option<u64> {
        self.sessions_pending.or(self.sessions).flatten()
    }

    pub(super) fn choose_sessions(&mut self, days: Option<u64>, cx: &mut Context<Self>) {
        if self.sessions_pending.is_some() || self.sessions.is_none() {
            return;
        }
        self.sessions_pending = Some(days);
        self.shell.perform(Command::SessionsSet { days }, cx);
        cx.notify();
    }

    /// The daemon's answer to a read or a choice: a choice refused goes back, and a toast says
    /// why.
    pub fn sessions_answered(
        &mut self,
        shown: Result<(Option<u64>, bool, Option<u64>), String>,
        written: Option<SessionsSetting>,
        cx: &mut Context<Self>,
    ) {
        match written {
            Some(SessionsSetting::Days) => self.sessions_pending = None,
            Some(SessionsSetting::Resume) => self.resume_pending = None,
            Some(SessionsSetting::Remind) => self.remind_pending = None,
            None => {}
        }
        match shown {
            Ok((days, resume, remind)) => {
                self.sessions = Some(days);
                self.resume = Some(resume);
                self.remind = Some(remind);
            }
            Err(why) => match written {
                Some(SessionsSetting::Days) => toast(
                    Toast::failure(say!("settings.sessions.end_not_changed")).detail(why),
                    cx,
                ),
                Some(SessionsSetting::Resume) => toast(
                    Toast::failure(say!("settings.sessions.resume_not_changed")).detail(why),
                    cx,
                ),
                Some(SessionsSetting::Remind) => toast(
                    Toast::failure(say!("settings.sessions.remind_not_changed")).detail(why),
                    cx,
                ),
                None => {}
            },
        }
        cx.notify();
    }

    /// Whether a session is resumed at its quota's reset, as the daemon last said it.
    pub fn resume_said(&self) -> Option<bool> {
        self.resume
    }

    pub(super) fn choose_resume(&mut self, cx: &mut Context<Self>) {
        let Some(resume) = self.resume else {
            return;
        };
        if self.resume_pending.is_some() {
            return;
        }
        self.resume_pending = Some(!resume);
        self.shell
            .perform(Command::ResumeSet { resume: !resume }, cx);
        cx.notify();
    }

    /// After how many minutes an agent is reminded of what is unanswered, as the daemon last said
    /// it (`Some(None)` is off), whatever was asked since.
    pub fn remind_said(&self) -> Option<Option<u64>> {
        self.remind
    }

    /// The minutes the page shows (`None` is off): what it was asked to become while the daemon
    /// has not answered.
    pub fn remind_minutes(&self) -> Option<u64> {
        self.remind_pending.or(self.remind).flatten()
    }

    pub(super) fn choose_remind(&mut self, minutes: Option<u64>, cx: &mut Context<Self>) {
        if self.remind_pending.is_some() || self.remind.is_none() {
            return;
        }
        self.remind_pending = Some(minutes);
        self.shell.perform(Command::RemindSet { minutes }, cx);
        cx.notify();
    }
}
