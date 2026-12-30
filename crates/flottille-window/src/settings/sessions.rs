//! Agents, the sessions: when they end by themselves, resume and remind.

use gpui_design_system::{
    Field, Section, Select, SelectOption, Switch, Toast, palette, presence, space, toast,
};
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, SharedString, Styled,
    TestSupportExt as _, div, px,
};

use super::SettingsPage;
use crate::actions::{Command, SessionsSetting};

/// The days the Sessions select offers. The daemon takes any number from 1 to 90
/// (`docs/protocol.md`): a file edited by hand keeps its own, shown as one more option.
pub const DAYS: [u64; 7] = [1, 3, 7, 14, 30, 60, 90];

/// The days a first switch on chooses.
const FIRST_DAYS: u64 = 7;

/// What the Sessions switch does, under its label.
pub const SESSIONS_HINT: &str =
    "Ends a session idle for the days below. One with work waiting is never ended.";

/// What the switch that resumes sessions at their quota's reset does, under its label.
pub const RESUME_HINT: &str = "What waited goes then, in one turn. A session or a bot can choose \
     otherwise in its bar.";

/// The minutes the reminder's select offers. The daemon takes any number from 1 to 30
/// (`docs/protocol.md`): a file edited by hand keeps its own, shown as one more option.
pub const REMIND_MINUTES: [u64; 7] = [1, 2, 3, 5, 10, 15, 30];

/// The minutes a first switch on chooses: the daemon's default.
const FIRST_REMIND: u64 = 3;

/// What the switch that reminds agents of what is unanswered does, under its label.
pub const REMIND_HINT: &str = "An agent whose question or held call is still unanswered after \
     the minutes below is told once to go on with what does not need the answer.";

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

    fn choose_sessions(&mut self, days: Option<u64>, cx: &mut Context<Self>) {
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
                    Toast::failure("Ending inactive sessions was not changed").detail(why),
                    cx,
                ),
                Some(SessionsSetting::Resume) => toast(
                    Toast::failure("Resuming at the reset was not changed").detail(why),
                    cx,
                ),
                Some(SessionsSetting::Remind) => toast(
                    Toast::failure("Reminding agents of what is unanswered was not changed")
                        .detail(why),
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

    fn choose_resume(&mut self, cx: &mut Context<Self>) {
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

    fn choose_remind(&mut self, minutes: Option<u64>, cx: &mut Context<Self>) {
        if self.remind_pending.is_some() || self.remind.is_none() {
            return;
        }
        self.remind_pending = Some(minutes);
        self.shell.perform(Command::RemindSet { minutes }, cx);
        cx.notify();
    }

    /// The card of the reminder of what is unanswered: its switch, and the minutes under it while
    /// it is on.
    fn remind_card(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let shown = self.remind_minutes();
        let waiting = self.remind.is_none() || self.remind_pending.is_some();
        let switch = Switch::new(
            "sessions-remind-switch",
            shown.is_some(),
            "Remind agents of what is unanswered",
        )
        .hint(REMIND_HINT)
        .disabled(waiting)
        .on_click(cx.listener(|this, _, _, cx| {
            let minutes = match this.remind_minutes() {
                Some(_) => None,
                None => Some(FIRST_REMIND),
            };
            this.choose_remind(minutes, cx)
        }));
        let mut minutes: Vec<u64> = REMIND_MINUTES.to_vec();
        if let Some(own) = shown
            && !REMIND_MINUTES.contains(&own)
        {
            minutes.push(own);
            minutes.sort();
        }
        let options = minutes.iter().map(|minutes| {
            SelectOption::new(
                SharedString::from(minutes.to_string()),
                SharedString::from(match minutes {
                    1 => "1 minute".to_owned(),
                    minutes => format!("{minutes} minutes"),
                }),
            )
        });
        let chosen = minutes
            .iter()
            .position(|minutes| Some(*minutes) == shown)
            .unwrap_or(0);
        let this = cx.entity().downgrade();
        let picked = minutes.clone();
        let select = Select::new("sessions-remind-minutes", options, chosen)
            .disabled(waiting)
            .on_choose(move |index, _, cx| {
                let minutes = picked[index];
                this.update(cx, |this, cx| this.choose_remind(Some(minutes), cx))
                    .ok();
            });
        div()
            .id("sessions-remind")
            .p(space::LG)
            .flex()
            .flex_col()
            .rounded(px(12.))
            .bg(p.card)
            .border_1()
            .border_color(p.line)
            .child(switch)
            .child(presence(
                "sessions-remind-block",
                shown.is_some(),
                div()
                    .pt(space::MD)
                    .child(Field::new("sessions-remind-field", "After", select)),
            ))
            .test_support()
    }

    pub(super) fn sessions_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let shown = self.sessions_days();
        let switch = Switch::new("sessions-switch", shown.is_some(), "End inactive sessions")
            .hint(SESSIONS_HINT)
            .disabled(self.sessions.is_none() || self.sessions_pending.is_some())
            .on_click(cx.listener(|this, _, _, cx| {
                let days = match this.sessions_days() {
                    Some(_) => None,
                    None => Some(FIRST_DAYS),
                };
                this.choose_sessions(days, cx)
            }));
        let mut days: Vec<u64> = DAYS.to_vec();
        if let Some(own) = shown
            && !DAYS.contains(&own)
        {
            days.push(own);
            days.sort();
        }
        let options = days.iter().map(|days| {
            SelectOption::new(
                SharedString::from(days.to_string()),
                SharedString::from(match days {
                    1 => "1 day".to_owned(),
                    days => format!("{days} days"),
                }),
            )
        });
        let chosen = days
            .iter()
            .position(|days| Some(*days) == shown)
            .unwrap_or(0);
        let this = cx.entity().downgrade();
        let picked = days.clone();
        let select = Select::new("sessions-days", options, chosen)
            .disabled(self.sessions.is_none() || self.sessions_pending.is_some())
            .on_choose(move |index, _, cx| {
                let days = picked[index];
                this.update(cx, |this, cx| this.choose_sessions(Some(days), cx))
                    .ok();
            });
        let card = div()
            .id("sessions")
            .p(space::LG)
            .flex()
            .flex_col()
            .rounded(px(12.))
            .bg(p.card)
            .border_1()
            .border_color(p.line)
            .child(switch)
            .child(presence(
                "sessions-days-block",
                shown.is_some(),
                div()
                    .pt(space::MD)
                    .child(Field::new("sessions-days-field", "After", select)),
            ))
            .test_support();
        let resume = Switch::new(
            "sessions-resume-switch",
            self.resume_pending.or(self.resume).unwrap_or(false),
            "Resume when a usage limit resets",
        )
        .hint(RESUME_HINT)
        .disabled(self.resume.is_none() || self.resume_pending.is_some())
        .on_click(cx.listener(|this, _, _, cx| this.choose_resume(cx)));
        let resume_card = div()
            .id("sessions-resume")
            .p(space::LG)
            .rounded(px(12.))
            .bg(p.card)
            .border_1()
            .border_color(p.line)
            .child(resume)
            .test_support();
        self.scoped(Section::new("sessions", "Sessions"), "sessions", cx)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space::MD)
                    .child(card)
                    .child(resume_card)
                    .child(self.remind_card(cx)),
            )
    }
}
