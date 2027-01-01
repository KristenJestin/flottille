//! A session a bot launched, open over its bot's page (#2685): which bot's page is under it, both
//! pages held at once, and the way back. All the sessions of the bot open there too (#2689), and the
//! one chosen takes their place.
//!
//! The session is what is selected, as one of the user's is; its bot's page comes with it, whatever
//! led there (a notification, the switcher, a card of the talk, `flottille open`), and is a place of
//! the history just before it: Back closes the panel, as Escape and its cross do.

use gpui_kit::{App, Context, Entity, Window};

use super::{Selection, Shell};
use crate::history::Way;
use crate::page::Page;
use crate::providers::Providers;
use crate::session::{Follow, SessionPage};

/// How many launchers are gone up from a session to its bot: a tree is a few levels deep.
const LEVELS: usize = 16;

impl Shell {
    /// The bot whose page is under the session of the row `row`: the one that launched it, or what
    /// launched it.
    pub(super) fn bot_over(&self, row: &str) -> Option<String> {
        let mut row = row.to_owned();
        for _ in 0..LEVELS {
            let found = (self.snapshot.session(&row)).or_else(|| self.snapshot.elsewhere(&row))?;
            if let Some(bot) = self.snapshot.bot_that_launched(found) {
                return Some(bot.id.clone());
            }
            row = self.launcher_of(&row)?;
        }
        None
    }

    /// The bot `page` opens over, when it is a session's.
    fn bot_under(&self, page: &Page) -> Option<String> {
        match page {
            Page::Session { id, .. } => self.bot_over(id),
            Page::BotSessions { bot, .. } => Some(bot.clone()),
            _ => None,
        }
    }

    /// The bot whose page the panel open is over.
    pub(super) fn panel_bot(&self, cx: &App) -> Option<String> {
        match &self.selected {
            Some(Selection::BotSessions(bot)) => Some(bot.clone()),
            _ => self.under_id(cx),
        }
    }

    /// The pages drawn: the one shown, its bot's under it, and the one whose card alone is, for a
    /// piece of a project's work.
    pub(super) fn open_pages(&self) -> impl Iterator<Item = &Entity<SessionPage>> {
        (self.session_page.iter())
            .chain(&self.under_page)
            .chain(&self.asker)
    }

    /// The page drawn of the session or the bot `id`.
    pub(super) fn open_page(&self, id: &str, cx: &App) -> Option<Entity<SessionPage>> {
        self.open_pages()
            .find(|page| page.read(cx).id() == id)
            .cloned()
    }

    /// The page a text is selected in, else the one shown.
    pub(super) fn page_selected_in(&self, cx: &App) -> Option<Entity<SessionPage>> {
        let selected = |page: &&Entity<SessionPage>| {
            let talk = page.read(cx).conversation().read(cx);
            talk.selected_passage(cx).is_some()
        };
        (self.open_pages().find(selected))
            .or(self.session_page.as_ref())
            .cloned()
    }

    /// Opens the session `session` of `machine` a bot leads, over the bot's page, on its agent
    /// `agent`: the name on a card of what waits was clicked.
    pub(crate) fn open_led(
        &mut self,
        session: &str,
        machine: Option<&str>,
        agent: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_session_on(session, machine, window, cx);
        if let Some(page) = self.open_page(session, cx) {
            page.update(cx, |page, cx| page.select(agent, cx));
        }
    }

    /// The bot whose page is under the session shown.
    pub(super) fn under_id(&self, cx: &App) -> Option<String> {
        self.under_page
            .as_ref()
            .map(|page| page.read(cx).id().to_owned())
    }

    /// Whether what is under `page` is no longer what should be: its session was given to a bot, or
    /// taken back, or the bot's machine can be asked at last.
    pub(super) fn under_changed(&self, page: &Page, cx: &App) -> bool {
        let wanted = self.bot_under(page);
        let machine = wanted
            .as_ref()
            .and_then(|bot| self.snapshot.bot(bot)?.machine.as_ref());
        wanted != self.under_id(cx) && (machine.is_none() || self.key.is_some())
    }

    /// Shows `page` in the main area, a session of a bot's over its bot's page.
    pub(super) fn show_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        // A modal leaves the pages under it as they are.
        if !matches!(page, Page::Settings | Page::ProjectSettings { .. }) {
            self.keep_under(&page, window, cx);
            if !matches!(page, Page::Project { .. }) {
                self.asker = None;
            }
        }
        let forms = self.forms_for(&page, window, cx);
        let session = self.session_for(&page, window, cx);
        let settings = self.project_settings_for(&page, window, cx);
        let under = self.under_page.clone();
        self.main.update(cx, |main, cx| {
            main.show(page, forms, session, under, settings, cx)
        });
        self.hold_shown_page(cx);
        self.say_way_back(cx);
        self.give_behind_its_page(cx);
    }

    /// The session in the panel leads back to the list it was chosen in, while that one is the place
    /// before it.
    fn say_way_back(&self, cx: &mut Context<Self>) {
        let (Some(page), Some(bot)) = (self.session_page.clone(), self.under_id(cx)) else {
            return;
        };
        let before = self.history.find(Way::Back, |_| true);
        let before = before.map(|at| &self.history.visit(at).selection);
        let back = before == Some(&Selection::BotSessions(bot));
        page.update(cx, |page, cx| page.set_way_back(back, cx));
    }

    /// Holds the page of the bot `page` opens over: the one under it already, or the one that was
    /// shown alone, or a new one. That of the bot shown alone again is the page shown.
    fn keep_under(&mut self, page: &Page, window: &mut Window, cx: &mut Context<Self>) {
        let held = self.under_page.take();
        if let Page::Session { id, .. } = page
            && held.as_ref().is_some_and(|held| held.read(cx).id() == id)
        {
            self.session_page = held;
            return;
        }
        let Some(bot) = (self.bot_under(page)).and_then(|id| self.snapshot.bot(&id).cloned())
        else {
            return;
        };
        let its = |page: &Entity<SessionPage>| page.read(cx).id() == bot.id;
        let there = held
            .filter(its)
            .or_else(|| self.session_page.clone().filter(its));
        if there.is_some() {
            self.under_page = there;
            return;
        }
        // Another machine's is made once it can be asked: until then the session is alone.
        let Some(status) = self.bot_statuses.get(&bot.id).cloned() else {
            return;
        };
        if !self.can_reach(bot.machine.as_deref(), cx) {
            return;
        }
        self.ensure_pages(bot.machine.as_deref(), window, cx);
        let made = self.bot_page(bot, status, window, cx);
        // What it asks waits there: the focus is the session's.
        let dock = made.read(cx).ask_dock().clone();
        dock.update(cx, |dock, _| dock.take_no_focus());
        self.under_page = Some(made);
        self.sight_waiting(cx);
    }

    /// How a page of `machine` (`None`: this one) follows it, and its providers as last listed.
    pub(super) fn ways_of(&self, machine: Option<&str>) -> (Follow, Providers) {
        let aside = self.sides.get(&machine.map(str::to_owned));
        match aside.filter(|_| machine != self.front.as_deref()) {
            Some(pages) => pages.ways(),
            None => (self.follow.clone(), self.providers.clone()),
        }
    }

    /// A session of a bot's, or all of them, is about to be shown: the history stands on the bot's
    /// page, so that going back leads there. A session chosen in the list shown comes after it, as one
    /// that the session shown launched.
    pub(super) fn stand_on_bot(&mut self, selection: &Selection) {
        let (bot, launcher) = match selection {
            Selection::Session(row) => (
                self.bot_over(row),
                self.launcher_of(row).map(Selection::Session),
            ),
            Selection::BotSessions(bot) => (Some(bot.clone()), None),
            _ => return,
        };
        let (Some(bot), Some(now)) = (
            bot,
            self.history.current().map(|visit| visit.selection.clone()),
        ) else {
            return;
        };
        let list = Selection::BotSessions(bot.clone());
        if now == *selection || now == list || launcher == Some(now) {
            return;
        }
        let under = Selection::Bot(bot);
        match self.place_under(&under) {
            Some(at) => {
                self.history.move_to(at);
            }
            None => {
                let machine = match &under {
                    Selection::Bot(id) => self.snapshot.bot(id).and_then(|bot| bot.machine.clone()),
                    _ => None,
                };
                self.history.open(under, machine);
            }
        }
    }

    /// Where the history holds the page of the bot `under`, the sessions shown over it since left
    /// aside.
    fn place_under(&self, under: &Selection) -> Option<usize> {
        let Selection::Bot(bot) = under else {
            return None;
        };
        self.history.under(under, |over| match over {
            Selection::Session(row) => self.bot_over(row).as_ref() == Some(bot),
            Selection::BotSessions(of) => of == bot,
            _ => false,
        })
    }

    /// The panel opened over the page of another bot than `before`'s, or of none: it takes the
    /// focus, and what had it is kept for when it closes. From a session to another of the same bot,
    /// what had it at first stays kept.
    pub(super) fn focus_panel(
        &mut self,
        before: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let under = self.under_id(cx);
        if self.panel_bot(cx).is_none() {
            self.panel_from = None;
            return;
        }
        if under != before {
            self.panel_from = self.modals.read(cx).noted();
        }
        let panel = self.main.read(cx).panel_focus().clone();
        window.focus(&panel, cx);
    }

    /// Closes the panel: Escape, its cross. The bot's page, there all along, is shown alone.
    pub fn close_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.piece_shown(cx).is_some() {
            return self.close_piece(window, cx);
        }
        let Some(bot) = self.panel_bot(cx).map(Selection::Bot) else {
            return;
        };
        // One chosen in the list and still awaited is no longer asked for.
        self.reopen = None;
        match self.place_under(&bot) {
            Some(at) => self.close_panel_to(at, window, cx),
            None => self.open(bot, window, cx),
        }
    }

    /// Goes back to the bot's page under the panel, the place `at` of the history. What the user
    /// went to outside the panel keeps the focus; else what had it before the panel gets it back.
    pub(super) fn close_panel_to(
        &mut self,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = self.main.read(cx).panel_focus().clone();
        let now = window
            .focused(cx)
            .filter(|now| *now != self.focus && !panel.contains_focused(window, cx));
        let back = now.or(self.panel_from.take());
        let visit = self.history.move_to(at);
        self.bring(visit.machine.clone(), window, cx);
        self.show_visit(visit, window, cx);
        // A handle nothing draws would take the keys from the window.
        if let Some(back) = back.filter(|back| self.focus.contains(back, window)) {
            window.focus(&back, cx);
        }
    }
}
