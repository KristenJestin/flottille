//! A piece of a project's work (`project/work.rs`), open over the project's page in the panel where a
//! session opens over its bot's (`over.rs`): which one, the way back, the card of who asks something
//! for it, and who a ticket is handed to.

use std::collections::HashSet;

use flottille_protocol::words::ticket_given;
use gpui_design_system::{Toast, toast};
use gpui_kit::{App, Context, Entity, Window};

use super::{Selection, Shell};
use crate::page::Page;
use crate::project::work::{Crew, Hand, Piece, Then, WorkPage};
use crate::sentences::say;

impl Shell {
    /// The work the page open shows, when it is `project`'s.
    pub(super) fn work_of(&self, project: &str, cx: &App) -> Option<Entity<WorkPage>> {
        let page = self.main.read(cx).project_page()?.read(cx);
        (page.name() == project)
            .then(|| page.work().cloned())
            .flatten()
    }

    /// The same, whichever project it is.
    fn work_open(&self, cx: &App) -> Option<Entity<WorkPage>> {
        self.main.read(cx).project_page()?.read(cx).work().cloned()
    }

    /// The daemon's answer to what the page of a project's work, or one of its pieces, asked.
    pub(super) fn work_answered(
        &mut self,
        then: Then,
        answer: Result<serde_json::Value, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Another machine's page of a project of that name may be shown.
        if !self.pages_shown() {
            return;
        }
        let Some(work) = self.work_of(then.project(), cx) else {
            return;
        };
        match then {
            Then::Read { asked, .. } => {
                work.update(cx, |work, cx| work.answered(asked, answer, cx));
                self.keep_asker(window, cx);
            }
            Then::Shown { item, .. } => {
                if let Some(panel) = self.main.read(cx).piece().cloned() {
                    panel.update(cx, |panel, cx| panel.shown(item, answer, cx));
                }
            }
        }
    }

    /// What the pages of the work need of the bots: how each looks now.
    pub(super) fn say_crew(&self, cx: &mut Context<Self>) {
        let Some(work) = self.work_open(cx) else {
            return;
        };
        let waiting: HashSet<String> = self.bots_section.read(cx).all_waiting();
        let crew = Crew::new(
            self.snapshot.bots.clone(),
            self.bot_pictures.clone(),
            waiting,
        );
        if work.read(cx).crew() != &crew {
            work.update(cx, |work, cx| work.set_crew(crew, cx));
        }
    }

    /// The piece open over the project's page.
    pub fn piece_shown(&self, cx: &App) -> Option<String> {
        let panel = self.main.read(cx).piece()?;
        Some(panel.read(cx).piece().id.clone())
    }

    /// Opens the piece `id` of the project shown, in the panel over its page.
    pub fn open_piece(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(work) = self.work_open(cx) else {
            return;
        };
        let open = self.piece_shown(cx);
        if open.as_deref() == Some(id) {
            return;
        }
        if open.is_none() {
            self.panel_from = self.modals.read(cx).noted();
        }
        let project = work.read(cx).project().to_owned();
        self.history.show_piece(&project, Some(id.to_owned()));
        self.show_piece(Some(id), window, cx);
        let panel = self.main.read(cx).panel_focus().clone();
        window.focus(&panel, cx);
    }

    /// Shows the piece `id` in the panel, or the page alone.
    pub(super) fn show_piece(
        &mut self,
        id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = match (id, self.work_open(cx)) {
            (Some(id), Some(work)) => work.update(cx, |work, cx| work.open(id, cx)),
            (None, Some(work)) => {
                work.update(cx, |work, cx| work.closed(cx));
                None
            }
            (_, None) => None,
        };
        self.main.update(cx, |main, cx| main.set_piece(panel, cx));
        self.keep_asker(window, cx);
    }

    /// Closes the panel: Escape, its cross.
    pub(super) fn close_piece(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self
            .work_open(cx)
            .map(|work| work.read(cx).project().to_owned())
        else {
            return;
        };
        match self.history.under_piece() {
            Some(at) => {
                self.history.move_to(at);
            }
            None => self.history.show_piece(&project, None),
        }
        self.leave_piece(window, cx);
    }

    /// The panel closes, the history where it is: what had the focus before it gets it back.
    pub(super) fn leave_piece(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = self.main.read(cx).panel_focus().clone();
        let now = window
            .focused(cx)
            .filter(|now| *now != self.focus && !panel.contains_focused(window, cx));
        let back = now.or(self.panel_from.take());
        self.show_piece(None, window, cx);
        window.focus(&self.focus, cx);
        // A handle nothing draws would take the keys from the window.
        if let Some(back) = back.filter(|back| self.focus.contains(back, window)) {
            window.focus(&back, cx);
        }
    }

    /// Holds the page of who asks something for the piece open: its card is drawn in the panel, and is
    /// answered as on that page. Another machine's is made once it can be asked.
    pub(super) fn keep_asker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let panel = self.main.read(cx).piece().cloned();
        // The page's machine names this one as any other of the user's.
        let this = (self.machines.read(cx).machines()).and_then(|read| read.this.clone());
        let wanted = panel
            .as_ref()
            .and_then(|panel| panel.read(cx).piece().asks.clone())
            .map(|asks| {
                let machine = asks.machine.or(self.front.clone());
                (
                    asks.agent,
                    machine.filter(|name| Some(name) != this.as_ref()),
                )
            });
        let held = self.asker.as_ref().map(|page| {
            let page = page.read(cx);
            (page.id().to_owned(), page.machine().map(str::to_owned))
        });
        // What was answered folds away in its own time: the page stays while the piece is open.
        if wanted.is_some() && wanted != held {
            self.asker =
                wanted.and_then(|(agent, machine)| self.asker_of(&agent, machine, window, cx));
        } else if panel.is_none() {
            self.asker = None;
        }
        if let Some(panel) = panel {
            let asker = self.asker.clone();
            panel.update(cx, |panel, cx| panel.set_asker(asker, window, cx));
        }
    }

    fn asker_of(
        &mut self,
        agent: &str,
        machine: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<crate::session::SessionPage>> {
        let selection = match self.snapshot.bot(agent) {
            Some(bot) => Selection::Bot(bot.id.clone()),
            None => Selection::Session(match &machine {
                Some(machine) => crate::model::elsewhere_id(machine, agent),
                None => agent.to_owned(),
            }),
        };
        let page = self.page_of(&selection, cx);
        let machine = self.machine_of(&selection, cx);
        if page == Page::Empty || !self.can_reach(machine.as_deref(), cx) {
            return None;
        }
        self.ensure_pages(machine.as_deref(), window, cx);
        // Made as the page of a session shown is, and never the one shown: a project's is.
        let shown = self.session_page.take();
        self.on_pages(machine, cx, |shell, cx| {
            shell.session_for(&page, window, cx);
        });
        std::mem::replace(&mut self.session_page, shown)
    }

    /// Hands the ticket of `piece` to `to`: a bot, which is written to, or a new session, whose
    /// dialog opens on it.
    pub(crate) fn give_piece(
        &mut self,
        project: &str,
        piece: &Piece,
        to: Hand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ticket) = piece.tickets.first() else {
            return;
        };
        let asked = ticket_given(project, &ticket.key, &piece.title, ticket.url.as_deref());
        match to {
            Hand::Session => {
                self.new_session_in(project, window, cx);
                let composer = self.new_session.read(cx).composer().cloned();
                if let Some(composer) = composer {
                    composer.update(cx, |composer, cx| composer.add(&asked, window, cx));
                }
            }
            Hand::Bot(id) => {
                let Some(bot) = self.snapshot.bot(&id).cloned() else {
                    return;
                };
                let then = crate::bots::Then::Given {
                    key: ticket.key.clone(),
                    name: bot.name.clone(),
                };
                let params = serde_json::json!({"bot": id, "message": asked});
                self.ask_bot("bot.send", params, then, bot.machine, cx);
            }
        }
    }

    /// What the bot `name` was asked with the ticket `key`: it is said, its talk being on another page,
    /// or why it was not.
    pub(super) fn given(&self, name: &str, key: &str, refused: Option<String>, cx: &mut App) {
        let said = match refused {
            None => Toast::success(say!("project_work.given", bot = name, key = key)),
            Some(why) => {
                Toast::failure(say!("project_work.not_given", bot = name, key = key)).detail(why)
            }
        };
        toast(said, cx);
    }
}
