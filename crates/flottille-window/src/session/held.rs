//! What a session listens to, and what it was allowed: a watch cancelled, a leave withdrawn.

use gpui_design_system::{Toast, toast};
use gpui_kit::Context;

use super::SessionPage;
use crate::actions::{Command, ListenAct};

impl SessionPage {
    /// The user cancels a subscription: the daemon ends it, and the list follows its event.
    pub fn cancel_subscription(&mut self, subscription: &str, cx: &mut Context<Self>) {
        let list = self.subscriptions(cx);
        list.update(cx, |list, cx| list.failed(None, cx));
        self.perform(
            Command::CancelSubscription {
                session: self.opened.id.clone(),
                subscription: subscription.to_owned(),
            },
            cx,
        );
    }

    /// The user removes a date the page's agent keeps, on its machine: the list follows its event.
    pub fn remove_wake(&mut self, wake: &str, cx: &mut Context<Self>) {
        self.perform(
            Command::RemoveWake {
                wake: wake.to_owned(),
            },
            cx,
        );
    }

    /// The user gives the page's agent a date (`at`, on the clocks of its machine), `why` saying what it
    /// will do then: the list follows its event.
    pub fn add_wake(&mut self, at: String, why: String, cx: &mut Context<Self>) {
        let agent = self.opened.id.clone();
        self.perform(Command::AddWake { agent, at, why }, cx);
    }

    /// The user gives a date the page's agent keeps another hour (`at`, on the clocks of its machine),
    /// other words (`why`) or both: the list follows its event.
    pub fn change_wake(
        &mut self,
        wake: &str,
        at: Option<String>,
        why: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let wake = wake.to_owned();
        self.perform(Command::ChangeWake { wake, at, why }, cx);
    }

    /// The user pauses, resumes or removes what the bot listens to, on the bot's machine: the list
    /// follows its event.
    pub fn act_on_listen(&mut self, listen: u64, act: ListenAct, cx: &mut Context<Self>) {
        self.perform(Command::Listen { listen, act }, cx);
    }

    /// The user withdraws a leave: the daemon takes it back, and the list follows its event.
    pub fn withdraw_leave(&mut self, writer: &str, session: &str, cx: &mut Context<Self>) {
        self.perform(
            Command::WithdrawLeave {
                session: self.opened.id.clone(),
                writer: writer.to_owned(),
                leave_session: session.to_owned(),
            },
            cx,
        );
    }

    /// The user withdraws an exception of the session's tree: the daemon takes it back from
    /// `agent`, and the list follows its event.
    pub fn withdraw_exception(&mut self, agent: &str, rule: &str, cx: &mut Context<Self>) {
        self.perform(
            Command::WithdrawException {
                session: self.opened.id.clone(),
                agent: agent.to_owned(),
                rule: rule.to_owned(),
            },
            cx,
        );
    }

    /// What the daemon answered to the withdrawal of an exception: why, in a toast, when it
    /// refused.
    pub fn exception_answered(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        if let Some(why) = refused {
            toast(
                Toast::failure("The exception was not withdrawn").detail(why),
                cx,
            );
        }
    }

    /// What the daemon answered to a withdrawal: why, in a toast, when it refused.
    pub fn leave_answered(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        if let Some(why) = refused {
            toast(
                Toast::failure("The write access was not withdrawn").detail(why),
                cx,
            );
        }
    }

    /// The user resumes a paused following, as a message of theirs would: the daemon resumes it,
    /// and the list follows its event.
    pub fn resume_following(&mut self, subscription: &str, cx: &mut Context<Self>) {
        let list = self.subscriptions(cx);
        list.update(cx, |list, cx| list.failed(None, cx));
        self.perform(
            Command::ResumeFollowing {
                session: self.opened.id.clone(),
                subscription: subscription.to_owned(),
            },
            cx,
        );
    }

    /// What the daemon answered to a cancellation or a resume: why, when it refused.
    pub fn subscription_answered(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        let list = self.subscriptions(cx);
        list.update(cx, |list, cx| list.failed(refused, cx));
    }
}
