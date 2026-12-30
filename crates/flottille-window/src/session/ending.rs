//! The end of a session and what follows it: the question, the line that says why, Resume.

use crate::a11y::Told as _;
use crate::design::{Scale as _, radius};

use gpui_design_system::{Button, Modal, palette, space};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, InteractiveElement, ParentElement, SharedString, Styled, TestSupportExt as _, div,
};

use super::SessionPage;
use super::launched::LAUNCHER_ANSWERS;
use super::words::end_sentence;
use crate::actions::Command;
use crate::end_led::{self, LedEnd};

impl SessionPage {
    /// Whether the session can be ended: the daemon refuses a root in a final state.
    pub fn endable(&self) -> bool {
        self.root()
            .is_some_and(|a| !matches!(a.state.as_str(), "ended" | "failed"))
    }

    /// What the confirmation says while it is open: how many agents end.
    pub fn end_question(&self) -> Option<String> {
        if !self.ending {
            return None;
        }
        Some(end_sentence(self.end_count()))
    }

    /// Opens the confirmation of ending the session, from the root's menu.
    pub fn ask_end(&mut self, cx: &mut Context<Self>) {
        if self.endable() && !self.ending {
            self.ending = true;
            self.end_error = None;
            self.led.clear();
            let session = self.opened.id.clone();
            self.perform(Command::ReadEnding { session }, cx);
            cx.notify();
        }
    }

    /// Closes the confirmation: Cancel, Escape or a click outside it.
    pub fn cancel_end(&mut self, cx: &mut Context<Self>) {
        if self.ending {
            self.ending = false;
            cx.notify();
        }
    }

    /// Ends the session: the root agent and its tree stop, deepest first, as the daemon does.
    pub fn confirm_end(&mut self, cx: &mut Context<Self>) {
        self.ending = false;
        let session = self.opened.id.clone();
        self.perform(Command::Stop { session }, cx);
        cx.notify();
    }

    /// The led sessions the end would end, as the daemon read them: the confirmation lists them.
    pub fn led_read(&mut self, led: Vec<LedEnd>, cx: &mut Context<Self>) {
        if self.ending && self.led != led {
            self.led = led;
            cx.notify();
        }
    }

    /// What the daemon answered to an end: it says why when it refused.
    pub fn end_answered(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        self.end_error = refused.map(Into::into);
        cx.notify();
    }

    pub fn end_error(&self) -> Option<&str> {
        self.end_error.as_deref()
    }

    /// Whether Resume is enabled: offered, not asked already, and the root's last process gone.
    pub fn can_resume(&self) -> bool {
        !self.resuming
            && !self.root().is_some_and(|root| root.stopping)
            && self.ended_line().is_some_and(|(_, resumable)| resumable)
    }

    /// Starts the ended session's root again on its own session, once its last process is gone.
    pub fn resume(&mut self, cx: &mut Context<Self>) {
        if !self.can_resume() {
            return;
        }
        self.resuming = true;
        self.resume_error = None;
        let session = self.opened.id.clone();
        self.perform(Command::Resume { session }, cx);
        cx.notify();
    }

    /// What the daemon answered to a resume: the composer comes back with the tree read again, or
    /// the line says why it was refused.
    pub fn resumed(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        // Taken: Resume stays disabled until the tree shows the root going again.
        self.resuming = refused.is_none() && self.ended_line().is_some();
        self.resume_error = refused.map(Into::into);
        cx.notify();
    }

    pub fn resume_error(&self) -> Option<&str> {
        self.resume_error.as_deref()
    }

    /// The sessions it leads, as it was last given them.
    pub fn led(&self) -> &[crate::leads::LedLine] {
        &self.led_lines
    }

    pub fn set_leads(&mut self, lines: Vec<crate::leads::LedLine>, cx: &mut Context<Self>) {
        if self.led_lines != lines {
            self.led_lines = lines.clone();
            self.rail.update(cx, |rail, cx| rail.set_led(lines, cx));
            cx.notify();
        }
    }
}

impl SessionPage {
    /// The confirmation of ending the session: it names how many agents end.
    pub(super) fn end_modal(&self, cx: &mut Context<Self>) -> Modal {
        let p = palette(cx);
        let count = self.end_count();
        let this = cx.entity().downgrade();
        crate::dialogs::modal("session-end-modal", "End the session?", self.ending, cx)
            .on_close(move |_, cx| {
                this.update(cx, |this, cx| this.cancel_end(cx)).ok();
            })
            .child(
                div()
                    .id("session-end-question")
                    .text_detail()
                    .text_color(p.mute)
                    .child(SharedString::from(
                        self.end_question()
                            .unwrap_or_else(|| format!("{count} to end")),
                    ))
                    .test_support(),
            )
            .child(end_led::block("session-end", &self.led, cx))
            .action(
                Button::danger("session-end-confirm", end_led::end_label(count, &self.led))
                    .on_click(cx.listener(|this, _, _, cx| this.confirm_end(cx))),
            )
    }

    /// In place of the composer once the session ended: why, and Resume when the daemon can
    /// start the root again on its own session.
    pub(super) fn ended_bar(
        &self,
        (said, resumable): (String, bool),
        cx: &mut Context<Self>,
    ) -> Div {
        let p = palette(cx);
        div()
            .flex()
            .flex_col()
            .gap(space::SM)
            .child(
                div()
                    .id("session-ended")
                    .flex()
                    .items_center()
                    .gap(space::MD)
                    .border_1()
                    .border_dashed()
                    .border_color(p.line2)
                    .rounded(radius::CARD)
                    .pl(space::LG)
                    .pr(space::MD)
                    .py(space::MD)
                    .text_interface()
                    .text_color(p.mute)
                    .reads(said.clone())
                    .child(div().flex_1().min_w_0().child(SharedString::from(said)))
                    .when(resumable, |d| {
                        d.child(
                            Button::quiet("session-resume", "Resume")
                                .disabled(!self.can_resume())
                                .on_click(cx.listener(|this, _, _, cx| this.resume(cx))),
                        )
                    })
                    .test_support(),
            )
            .children(self.resume_error.clone().map(|error| {
                div()
                    .id("session-resume-error")
                    .px(space::MD)
                    .text_detail()
                    .text_color(p.fail)
                    .child(error)
                    .test_support()
            }))
    }

    /// What the bar in place of the composer says while an agent the session launched is read,
    /// and its button back: `None` while the root is shown (#1537).
    pub fn read_only_text(&self) -> Option<(String, String)> {
        if self.shown == self.opened.id {
            return self.child_text().map(|said| (said, String::new()));
        }
        let mut said = match self.lasting_shown().is_some() {
            true => format!(
                "Launched by {}, which talks to it. You can write to it, answer its questions or \
                 stop it.",
                self.launcher_name()
            ),
            false => format!(
                "Launched by {}, which talks to it. You can answer its questions or stop it.",
                self.launcher_name()
            ),
        };
        if self
            .shown_questions()
            .is_some_and(|asked| !asked.is_empty())
        {
            said.push(' ');
            said.push_str(LAUNCHER_ANSWERS);
        }
        Some((said, "Back".to_owned()))
    }
}
