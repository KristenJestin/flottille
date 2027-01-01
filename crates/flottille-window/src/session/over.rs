//! A session's page in the panel over its bot's (#2685): what it says there and how it is left.

use crate::a11y::Told as _;
use crate::design::Scale as _;

use gpui_design_system::{Button, Icon, palette, space};
use gpui_kit::{
    App, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, TestSupportExt as _, div,
};

use super::SessionPage;
use super::column::Column;
use super::row::Home;
use crate::sentences::say;

/// The header's bot, and what closes the panel.
pub const OVER_BOT: &str = "session-panel-bot";
pub const CLOSE: &str = "session-panel-close";

impl SessionPage {
    /// It is in the panel over the page of the bot `over`, or alone.
    pub(crate) fn set_over(&mut self, over: Option<SharedString>, cx: &mut Context<Self>) {
        let raised = over.is_some();
        // A composer is its session's, which another page may have drawn since.
        for reply in [Some(&self.reply), self.launched_reply.as_ref()] {
            if let Some(reply) = reply.cloned() {
                reply.update(cx, |reply, cx| reply.set_raised(raised, cx));
            }
        }
        if self.over == over {
            return;
        }
        self.over = over;
        self.place_talk(cx);
        cx.notify();
    }

    /// The bot whose page it is over, when it is in the panel there.
    pub fn over(&self) -> Option<&str> {
        self.over.as_deref()
    }

    /// What a row of its conversation needs of it.
    pub(super) fn home(&self, cx: &App) -> Home {
        Home {
            machine: self.machine.clone(),
            files: self.files(cx),
            raised: self.column() == Column::Panel,
        }
    }

    /// What asks its machine for a file: the window's own way to the machine shown, or the page's
    /// when it is of another (a bot's page under a session of another machine).
    pub(super) fn files(&self, cx: &App) -> Option<crate::link::Connect> {
        match self.machine == crate::machines::shown_machine(cx) {
            true => crate::shown_files::connect(cx),
            false => Some(self.follow.connect.clone()),
        }
    }

    /// `Ada /`, before its title.
    pub(super) fn over_bot(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let p = palette(cx);
        self.over.clone().map(|bot| {
            div()
                .flex_none()
                .flex()
                .gap(space::SM)
                .text_interface()
                .text_color(p.faint)
                .child(
                    div()
                        .id(OVER_BOT)
                        .reads(bot.clone())
                        .child(bot)
                        .test_support(),
                )
                .child("/")
        })
    }

    /// The cross of the panel.
    pub(super) fn close_panel(&self) -> Option<impl IntoElement + use<>> {
        let shell = self.shell.clone();
        self.over.as_ref().map(|_| {
            Button::icon(CLOSE, Icon::Close, say!("over_bot.close")).on_click(
                move |_, window, cx| {
                    shell
                        .update(cx, |shell, cx| shell.close_panel(window, cx))
                        .ok();
                },
            )
        })
    }
}
