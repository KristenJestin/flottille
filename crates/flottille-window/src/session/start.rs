//! A session that starts: its first message, what refused it, started again.

use crate::state::Status;
use std::sync::Arc;

use gpui_kit::{AppContext as _, Context, Entity, WeakEntity, Window};

use super::SessionPage;
use super::follow::{Follow, Opened};
use super::reply::Reply;
use crate::loading::{SessionStarting, Start};
use crate::queued::QueuedMessages;
use crate::shell::{Layout, Shell};

impl SessionPage {
    /// The page of a session being started, before the daemon answered: it stands in for it
    /// with `message`, follows nothing, and becomes the session's once it started
    /// ([`SessionPage::started`]). Its sections enter, as a page that shows up.
    #[allow(clippy::too_many_arguments)]
    pub fn starting(
        shell: WeakEntity<Shell>,
        opened: Opened,
        (message, pictures): (&str, Vec<Arc<gpui_kit::Image>>),
        status: Entity<Status>,
        reply: Entity<Reply>,
        ask_dock: Entity<crate::ask_dock::AskDock>,
        follow: Follow,
        asked: (Option<String>, crate::actions::Actions),
        layout: Layout,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut page = Self::build(
            shell, opened, status, reply, ask_dock, follow, asked, layout, cx,
        );
        let this = cx.entity().downgrade();
        page.starting = Some(cx.new(|_| SessionStarting::new(message, pictures, this)));
        page.arrived = true;
        page
    }

    /// It stands in for a session the daemon has not started yet.
    pub fn is_starting(&self, cx: &gpui_kit::App) -> bool {
        self.starting.as_ref().is_some_and(|starting| {
            matches!(starting.read(cx).start(), Start::Asked | Start::Refused(_))
        })
    }

    /// Where the start it stands in for is, while it stands in for one.
    pub fn start(&self, cx: &gpui_kit::App) -> Option<Start> {
        self.starting
            .as_ref()
            .map(|starting| starting.read(cx).start().clone())
    }

    /// The session is asked again: it waits for the daemon's answer again.
    pub fn start_asked(&mut self, cx: &mut Context<Self>) {
        if let Some(starting) = &self.starting {
            starting.update(cx, |starting, cx| starting.set(Start::Asked, cx));
        }
    }

    /// The daemon did not start the session: the page says why, the message kept.
    pub fn not_started(&mut self, why: &str, cx: &mut Context<Self>) {
        if let Some(starting) = &self.starting {
            let why = why.to_owned();
            starting.update(cx, |starting, cx| starting.set(Start::Refused(why), cx));
        }
    }

    /// "Try again": the project's composer, which kept the message, sends it again.
    pub fn start_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let composer = self
            .shell
            .upgrade()
            .and_then(|shell| shell.read(cx).composer_of(&self.opened.project).cloned());
        if let Some(composer) = composer {
            // The composer asks the shell, which may hand this page the answer: not from here.
            window.defer(cx, move |window, cx| {
                composer.update(cx, |composer, cx| composer.send(window, cx));
            });
        }
    }

    /// "Edit message": the dialog it was asked in, whose composer kept the message.
    pub fn edit_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (shell, project) = (self.shell.clone(), self.opened.project.clone());
        let machine = self.machine().map(str::to_owned);
        window.defer(cx, move |window, cx| {
            shell
                .update(cx, |shell, cx| {
                    shell.compose_again(machine, project, window, cx)
                })
                .ok();
        });
    }

    /// The daemon started the session it stood in for: the page is that session's, the root
    /// `agent` written to by `reply`, its state `status`. What it shows stays until its
    /// conversation shows the message.
    pub fn started(
        &mut self,
        agent: &str,
        reply: Entity<Reply>,
        status: Entity<Status>,
        cx: &mut Context<Self>,
    ) {
        self.opened.id = agent.to_owned();
        self.shown = agent.to_owned();
        self.conversation
            .update(cx, |view, _| view.id = agent.to_owned());
        // The rail and its drawer stay, as they are: only what reads the root follows it.
        self.rail
            .update(cx, |rail, cx| rail.started(agent.to_owned(), cx));
        let asks = self.asks.clone();
        self.queued =
            cx.new(|_| QueuedMessages::new(self.shell.clone(), agent.to_owned()).asking(asks));
        self._reply = cx.observe(&reply, |this, _, cx| this.sync_pending(cx));
        self.reply = reply;
        self.set_status(status, cx);
        if let Some(starting) = &self.starting {
            starting.update(cx, |starting, cx| starting.set(Start::Started, cx));
        }
        self.relink();
        self.sync_pending(cx);
        cx.notify();
    }

    /// A session started in place of its stand-in: once its conversation shows something (the
    /// message, or why it failed) or could not be read, what stood in fades out.
    pub(super) fn shown_started(&mut self, read_failed: bool, cx: &mut Context<Self>) {
        let Some(starting) = &self.starting else {
            return;
        };
        if *starting.read(cx).start() != Start::Started {
            return;
        }
        if read_failed || !self.conversation.read(cx).rows.is_empty() {
            starting.update(cx, |starting, cx| starting.set(Start::Shown, cx));
        }
    }
}
