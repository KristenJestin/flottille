//! What the list at the left hides: a project, a bot, and where the user goes then.

use gpui_kit::{App, Context, Window};

use super::{Selection, Shell};
use crate::actions::Command;
use crate::page::Page;

/// A project with no settings file, by name and, when the projects are shown by machine, by the
/// machine's section.
pub(super) type GoneKey = (String, Option<String>);

impl Shell {
    /// Whether this machine hides the project row `name`.
    pub fn is_hidden(&self, name: &str) -> bool {
        self.hidden.iter().any(|hidden| hidden == name)
    }

    /// The rows this machine hides, in the order they were hidden.
    pub fn hidden_projects(&self) -> &[String] {
        &self.hidden
    }

    /// Whether this machine hides the bot `id`.
    pub fn is_bot_hidden(&self, id: &str) -> bool {
        self.hidden_bots.iter().any(|hidden| hidden == id)
    }

    /// The bots this machine hides, by their ids, in the order they were hidden.
    pub fn hidden_bots(&self) -> &[String] {
        &self.hidden_bots
    }

    /// Whether the projects are shown by machine now: the user chose it, and there is another
    /// machine to group by.
    pub fn is_by_machine(&self) -> bool {
        self.grouped
    }

    /// Group by machine, turned on or off from the Projects header's menu: the rows move to their
    /// sections or back, and the daemon keeps the choice.
    pub fn toggle_by_machine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.by_machine = !self.by_machine;
        self.rearrange(window, cx);
        self.sidebar_changed(cx);
    }

    /// "Hide on this machine" in a project's row: its row and its sessions fold away at once, and
    /// the daemon keeps the choice (`project.hide`). Nothing is sent to the project's machine.
    pub fn hide_project(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.set_hidden(name, true, window, cx);
    }

    /// "Show" in Settings, General, Hidden projects: its row unfolds in the sidebar again.
    pub fn show_project(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.set_hidden(name, false, window, cx);
    }

    /// "Hide on this machine" in a bot's row's menu or its page's ⋯ (#2101): its row folds away
    /// at once, and this machine's daemon keeps the choice (`bot.hide`). Nothing is sent to the
    /// bot's machine, and the bot is left as it is.
    pub fn hide_bot(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.set_bot_hidden(id, true, window, cx);
    }

    /// "Show" in Settings, General, Hidden: its row unfolds in the sidebar again.
    pub fn show_bot(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.set_bot_hidden(id, false, window, cx);
    }

    fn set_bot_hidden(
        &mut self,
        id: &str,
        hide: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_bot_hidden(id) == hide {
            return;
        }
        // What opens after its page, taken before its row leaves the list.
        let next = self.next_shown_bot(id);
        match hide {
            true => self.hidden_bots.push(id.to_owned()),
            false => self.hidden_bots.retain(|hidden| hidden != id),
        }
        self.hidden_serial += 1;
        self.hidden_changed(window, cx);
        if hide && self.selected == Some(Selection::Bot(id.to_owned())) {
            self.leave_bot_page(next, window, cx);
        }
        let name = self
            .snapshot
            .bot(id)
            .map_or_else(|| id.to_owned(), |bot| bot.name.clone());
        // This machine's own daemon keeps it, whichever machine the bot runs on.
        self.bot_hides_pending += 1;
        self.perform_here(Command::HideBot {
            id: id.to_owned(),
            name,
            hide,
            quiet: false,
        });
    }

    /// The bot whose page opens when the bot `id`'s gives way: the next shown after it, else the
    /// one before it.
    pub(super) fn next_shown_bot(&self, id: &str) -> Option<String> {
        let shown: Vec<&crate::model::Bot> = self
            .snapshot
            .bots
            .iter()
            .filter(|bot| bot.id == id || !self.is_bot_hidden(&bot.id))
            .collect();
        let at = shown.iter().position(|bot| bot.id == id)?;
        shown
            .get(at + 1)
            .or_else(|| at.checked_sub(1).and_then(|before| shown.get(before)))
            .map(|bot| bot.id.clone())
    }

    /// The page of a bot this machine hides gives way to the next shown bot's, else to the first
    /// project's, as after a removal.
    fn leave_bot_page(
        &mut self,
        next: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match next {
            Some(next) => self.open(Selection::Bot(next), window, cx),
            None => {
                let first = self.first_shown();
                self.show_next(first, window, cx);
            }
        }
    }

    /// What the Bots section shows of the bots: those this machine hides fold away, and they are
    /// grouped by machine as the projects are.
    pub(super) fn bots_view(&mut self, homes: Vec<crate::model::Home>, cx: &mut Context<Self>) {
        let (hidden, grouped) = (self.hidden_bots.clone(), self.grouped);
        self.bots_section.update(cx, |section, cx| {
            section.set_view(hidden, homes, grouped, cx)
        });
        // The open page's header marks the machine as the rows do, its state with them.
        for page in self.open_pages().cloned().collect::<Vec<_>>() {
            let id = page.read(cx).id().to_owned();
            if let Some(bot) = self.snapshot.bot(&id).cloned() {
                let home = self.bots_section.read(cx).home_of(&bot);
                page.update(cx, |page, cx| page.set_bot_home(home, cx));
            }
        }
    }

    fn set_hidden(&mut self, name: &str, hide: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_hidden(name) == hide {
            return;
        }
        match hide {
            true => self.hidden.push(name.to_owned()),
            false => self.hidden.retain(|hidden| hidden != name),
        }
        self.hidden_serial += 1;
        self.rearrange(window, cx);
        self.hidden_changed(window, cx);
        // This machine's own daemon keeps it, whichever machine's page is in front.
        self.project_hides_pending += 1;
        self.perform_here(Command::HideProject {
            name: name.to_owned(),
            hide,
        });
    }

    /// What follows the list of hidden projects besides the sidebar: what the switcher finds, and
    /// Settings' list.
    pub(super) fn hidden_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let read = self.snapshot.clone();
        let (hidden, bots) = (self.hidden.clone(), self.hidden_bots.clone());
        self.switcher.update(cx, |switcher, cx| {
            switcher.set_snapshot(&read, &hidden, &bots, cx)
        });
        self.say_hidden(cx);
        let homes = self.snapshot.homes.clone();
        self.bots_view(homes, cx);
        // Their menus say Hide or Show on this machine.
        self.mark_bots(cx);
        self.say_no_bot(cx);
        self.leave_hidden_page(window, cx);
    }

    /// Settings' list of what this machine hides, each bot by its name as the last read of the
    /// bots says it (its id until they are read, after a restart): a rename follows.
    pub(super) fn say_hidden(&mut self, cx: &mut Context<Self>) {
        let bots: Vec<(String, String)> = self
            .hidden_bots
            .iter()
            .map(|id| {
                let name = self
                    .snapshot
                    .bot(id)
                    .map_or_else(|| id.clone(), |bot| bot.name.clone());
                (id.clone(), name)
            })
            .collect();
        let hidden = self.hidden.clone();
        let section = self.settings.read(cx).hidden().clone();
        section.update(cx, |section, cx| section.set(hidden, bots, cx));
    }

    /// The page of the bot in front gives way when the daemon's list hides it now and `before`
    /// did not: a hidden bot's page opened since (a notification, the switcher) stays where it is,
    /// whatever else is hidden or shown.
    pub(super) fn leave_newly_hidden_bot(
        &mut self,
        before: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(Selection::Bot(id)) = self.selected.clone()
            && self.is_bot_hidden(&id)
            && !before.contains(&id)
        {
            let next = self.next_shown_bot(&id);
            self.leave_bot_page(next, window, cx);
        }
    }

    /// The page of a project this machine hides is not left in front, with no row in the sidebar:
    /// the next shown project's page opens, or none when none is shown (as a removal does).
    fn leave_hidden_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.pages_shown() || self.front.is_some() {
            return;
        }
        let on = match &self.selected {
            Some(Selection::Project(name)) => name.clone(),
            // Its settings stay, as a page: what hides it there shows it again.
            Some(Selection::ProjectSettings(name)) if !crate::settings::frame::as_page(cx) => {
                name.clone()
            }
            _ => return,
        };
        if self.is_hidden(&on) {
            let next = self.first_shown();
            self.show_next(next, window, cx);
        }
    }

    /// Where the page of `selection`, a project that is gone, lands once its machine's projects
    /// were read: the first project of the machine in front, else this machine's first (#1579).
    /// `None`: nothing is read yet, or it is not a project's page.
    pub(super) fn landing(
        &self,
        selection: &Selection,
        cx: &App,
    ) -> Option<(Option<String>, String)> {
        if !self.pages_shown()
            || !self.main.read(cx).read()
            || !matches!(selection, Selection::Project(_))
        {
            return None;
        }
        // Another machine's projects are known once its copy was read.
        if let Some(front) = &self.front
            && !self
                .copies
                .get(front)
                .is_some_and(|copy| copy.read.is_some())
        {
            return None;
        }
        let shown = |name: &String| self.front.is_some() || !self.is_hidden(name);
        let names: Vec<String> = self
            .pages()
            .projects
            .iter()
            .map(|p| p.name.clone())
            .filter(shown)
            .collect();
        names
            .first()
            .cloned()
            .map(|name| (self.front.clone(), name))
            .or_else(|| self.first_shown().map(|name| (None, name)))
    }

    /// The page of the project `project` of `machine` opens.
    pub(super) fn land(
        &mut self,
        (machine, project): (Option<String>, String),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match machine == self.front {
            true => self.select(Selection::Project(project), window, cx),
            false => self.reach(machine, Selection::Project(project), window, cx),
        }
    }

    /// The first project of this machine's list that it does not hide.
    pub(super) fn first_shown(&self) -> Option<String> {
        self.snapshot
            .projects
            .iter()
            .find(|p| !self.is_hidden(&p.name))
            .map(|p| p.name.clone())
    }

    /// The page of `next` opens; none, this machine's first project's, or an empty one when it
    /// has none.
    pub(super) fn show_next(
        &mut self,
        next: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match next {
            Some(next) => self.select(Selection::Project(next), window, cx),
            None if self.front.is_some()
                && let Some(first) = self.first_shown() =>
            {
                self.land((None, first), window, cx)
            }
            None => {
                self.selected = None;
                self.tell_window_presence(window);
                self.behind = None;
                self.project_settings = None;
                self.under_page = None;
                self.main.update(cx, |main, cx| {
                    main.show(Page::Empty, None, None, None, None, cx)
                });
            }
        }
    }
}
