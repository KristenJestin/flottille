//! Going from page to page: what is selected, the page it opens, back and forward.

use gpui_kit::{App, Context, Window};

use super::sessions::Start;
use super::{Selection, Shell};
use crate::actions::Command;
use crate::history::Way;
use crate::page::Page;
use crate::project::PageTab;

/// The page a name of [`Shell::page_name`] is, and the tab of Settings it names.
pub(super) fn page_named(name: &str) -> Option<(Selection, Option<usize>)> {
    let (kind, rest) = name.split_once(':').unwrap_or((name, ""));
    Some(match kind {
        "session" => (Selection::Session(rest.to_owned()), None),
        // A bot's page, which a window started again by an update opens again (#2143).
        "bot" => (Selection::Bot(rest.to_owned()), None),
        "project" => (Selection::Project(rest.to_owned()), None),
        "settings" => (Selection::Settings, rest.parse().ok()),
        "project-settings" => (Selection::ProjectSettings(rest.to_owned()), None),
        "services" => (Selection::Services, None),
        "whats-new" => (Selection::WhatsNew, None),
        _ => return None,
    })
}

impl Shell {
    /// Shows a session's page, as a command that asks for it does (`flottille open`): at once
    /// when the window knows the session, as soon as the daemon's next read says so otherwise.
    pub fn show_session(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.show_or_wait(Selection::Session(id.to_owned()), window, cx);
    }

    /// [`Shell::show_session`] for a bot's page, whichever machine the bot runs on.
    pub fn show_bot_page(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.show_or_wait(Selection::Bot(id.to_owned()), window, cx);
    }

    fn show_or_wait(&mut self, selection: Selection, window: &mut Window, cx: &mut Context<Self>) {
        if self.page_of(&selection, cx) != Page::Empty {
            self.open(selection, window, cx);
        } else {
            self.reopen = Some((selection, None));
        }
    }

    /// Shows a session of the machine `machine` (`None`: this one): one of another machine than
    /// this one is its row there, `<id>@<machine>`, as the sidebar opens it.
    pub fn show_session_on(
        &mut self,
        id: &str,
        machine: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = self
            .machines
            .read(cx)
            .machines()
            .and_then(|read| read.this.clone());
        let row = match machine.filter(|machine| Some(*machine) != this.as_deref()) {
            Some(machine) => crate::model::elsewhere_id(machine, id),
            None => id.to_owned(),
        };
        self.show_session(&row, window, cx);
    }

    /// The page shown, named for [`Shell::reopen`]: `session:<id>`, `project:<name>`,
    /// `settings:<tab>`, `project-settings:<name>`, `services`. What's new
    /// is a dialog over the page, never the page shown: `whats-new` is a name `reopen` takes (it
    /// opens the dialog) and this never gives.
    pub fn page_name(&self, cx: &gpui_kit::App) -> Option<String> {
        Some(match self.selected.as_ref()? {
            Selection::Session(id) => format!("session:{id}"),
            Selection::Bot(id) | Selection::BotSessions(id) => format!("bot:{id}"),
            Selection::Project(name) => format!("project:{name}"),
            Selection::Settings => format!("settings:{}", self.settings.read(cx).tab()),
            Selection::ProjectSettings(name) => format!("project-settings:{name}"),
            Selection::Services => "services".to_owned(),
            Selection::WhatsNew => "whats-new".to_owned(),
        })
    }

    /// Opens the result of a routine's run: the project's page on its Routines tab (what a
    /// notification of a routine's run leads to).
    pub fn open_routine_result(
        &mut self,
        project: &str,
        routine: &str,
        run: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open(Selection::Project(project.to_owned()), window, cx);
        if let Some(page) = self.main.read(cx).project_page().cloned()
            && page.read(cx).name() == project
        {
            page.update(cx, |page, cx| page.show_routine_result(routine, run, cx));
        }
        self.history.show_tab(project, Some(PageTab::Routines));
    }

    /// Opens the page of the routine `id` of `project`: a row of a bot's routines asks it.
    pub fn open_routine(
        &mut self,
        project: &str,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open(Selection::Project(project.to_owned()), window, cx);
        if let Some(page) = self.main.read(cx).project_page().cloned()
            && page.read(cx).name() == project
        {
            page.update(cx, |page, cx| page.show_routine(id, cx));
        }
        self.history.show_tab(project, Some(PageTab::Routines));
    }

    /// Opens a project's page on its Routines tab: its group in the sidebar asks it (#1893).
    pub fn open_routines(&mut self, project: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open(Selection::Project(project.to_owned()), window, cx);
        if let Some(page) = self.main.read(cx).project_page().cloned()
            && page.read(cx).name() == project
        {
            page.update(cx, |page, cx| page.show_routines(cx));
        }
        self.history.show_tab(project, Some(PageTab::Routines));
    }

    /// Opens the result of the run a routine's notification is about, in place of its session's
    /// page: the notification is read, as opening the session would read it.
    pub fn open_routine_notified(
        &mut self,
        project: &str,
        session: &str,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open(Selection::Project(project.to_owned()), window, cx);
        self.read_session(session);
        if let Some(page) = self.main.read(cx).project_page().cloned()
            && page.read(cx).name() == project
        {
            page.update(cx, |page, cx| page.show_routine_notified(session, name, cx));
        }
        self.history.show_tab(project, Some(PageTab::Routines));
    }

    /// Opens the result of the run whose toast was clicked, once its session is read: that says its
    /// project.
    pub(super) fn open_run_read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let run = self.run_to_open.clone();
        if let Some((session, name)) = run
            && let Some(found) = self.snapshot.session(&session)
        {
            let project = found.project.clone();
            self.run_to_open = None;
            self.open_routine_notified(&project, &session, &name, window, cx);
        }
    }

    /// Opens a project's page or a session's: a choice made in a panel of the closed list
    /// closes it, first: what opens takes the focus.
    pub fn open(&mut self, selection: Selection, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_panels(window, cx);
        self.opened = true;
        // The dialog that starts a session would cover them: closed, it keeps what is written.
        if matches!(
            selection,
            Selection::Settings | Selection::ProjectSettings(_)
        ) {
            self.new_session.update(cx, |form, cx| form.close(cx));
        }
        // Another page: an item its project's lists waited to open is no longer asked for.
        if let Some(page) = self.main.read(cx).project_page().cloned() {
            page.read(cx)
                .items()
                .clone()
                .update(cx, |items, _| items.forget_wanted());
        }
        // Another page opened: the one the window was started again on is no longer waited for.
        if self
            .reopen
            .as_ref()
            .is_some_and(|(page, _)| *page != selection)
        {
            self.reopen = None;
        }
        if selection == Selection::WhatsNew {
            self.open_whats_new(window, cx);
            return;
        }
        // A machine still reading its key gives way: this page is the one asked last.
        self.choosing = None;
        // A project no machine of its row can start is said so, and nothing opens (#1439).
        if let Selection::Project(row) = &selection
            && let Start::Nowhere { machines } = self.start_on(row, cx)
        {
            self.say_nowhere(row, &machines, cx);
            return;
        }
        // A page of another machine is that machine's, its pages brought in front.
        let machine = self.machine_of(&selection, cx);
        // A project's row opens that machine's page of the same project, by its name there.
        let selection = match selection {
            Selection::Project(row) => {
                Selection::Project(self.name_on(&row, machine.as_deref()).unwrap_or(row))
            }
            selection => selection,
        };
        if machine == self.front {
            // Its project asked for, the page is shown alone.
            if self.selected.as_ref() == Some(&selection) && self.piece_shown(cx).is_some() {
                return self.close_piece(window, cx);
            }
            self.select(selection, window, cx);
        } else {
            self.reach(machine, selection, window, cx);
        }
    }

    /// Says that none of the machines of the row `row` can start its project: each with its
    /// state. Nothing else starts it.
    pub(super) fn say_nowhere(&self, row: &str, machines: &[String], cx: &mut Context<Self>) {
        let read = self.machines.read(cx).machines();
        let states: Vec<String> = machines
            .iter()
            .map(|name| match read.and_then(|read| read.machine(name)) {
                Some(machine) => format!("{name} is {}", machine.state_words()),
                None => format!("{name} is not known"),
            })
            .collect();
        gpui_design_system::toast(
            gpui_design_system::Toast::failure(format!("{row} cannot be started")).detail(format!(
                "None of its machines can run it: {}.",
                states.join(", ")
            )),
            cx,
        );
    }

    pub(super) fn select(
        &mut self,
        selection: Selection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A modal is no place of the history: Back goes to the pages under it.
        let modal = self.is_modal(&selection, cx);
        if !modal {
            self.stand_on_bot(&selection);
            self.history.open(selection.clone(), self.front.clone());
        }
        let before = self.under_id(cx);
        self.show_selection(selection, window, cx);
        self.note_subject(cx);
        if !modal {
            self.focus_panel(before, window, cx);
        }
        self.keep_page(cx);
    }

    /// The mouse's back and forward buttons, Alt+Left and Alt+Right: the nearest page that way
    /// which still exists. A session's page shows the agent that was shown there.
    pub fn go(&mut self, way: Way, window: &mut Window, cx: &mut Context<Self>) {
        self.choosing = None;
        // A modal is no place of the history: Back or Forward closes it, as a click outside.
        if self.shows_modal(cx) {
            self.close_modal(window, cx);
            return;
        }
        let exists = |visit: &crate::history::Visit| self.visit_exists(visit, cx);
        let Some(at) = self.history.find(way, exists) else {
            return;
        };
        // The bot's page under the panel: it is there, whether its machine can be reached or not.
        let back = &self.history.visit(at).selection;
        if let (Selection::Bot(id), Some(under)) = (back, self.under_id(cx))
            && *id == under
        {
            self.close_panel_to(at, window, cx);
            return;
        }
        // The project's page under the piece open: it is there too.
        if self.piece_shown(cx).is_some() && self.history.under_piece() == Some(at) {
            self.history.move_to(at);
            self.leave_piece(window, cx);
            return;
        }
        // The page of the machine it was a page of; the history moves there once it is reached.
        let machine = self.history.visit(at).machine.clone();
        self.reach_then(machine, window, cx, move |shell, window, cx| {
            let visit = shell.history.move_to(at);
            shell.bring(visit.machine.clone(), window, cx);
            shell.show_visit(visit, window, cx);
        });
    }

    /// Whether the page of `visit` is still there: one of the machine in front as its pages say
    /// it; a session by its row; another machine's while that machine is the user's.
    fn visit_exists(&self, visit: &crate::history::Visit, cx: &App) -> bool {
        match (&visit.machine, &visit.selection) {
            // One of this machine asked for already is read again with every read.
            (None, Selection::Session(id)) if self.seen.wants(id) => true,
            // Made again as it is gone back to.
            (_, Selection::BotSessions(id)) => self.snapshot.bot(id).is_some(),
            (machine, selection) if *machine == self.front => {
                self.page_of(selection, cx) != Page::Empty
            }
            (_, Selection::Session(_)) => self.page_of(&visit.selection, cx) != Page::Empty,
            (Some(machine), _) => self
                .machines
                .read(cx)
                .machines()
                .is_some_and(|read| read.machine(machine).is_some()),
            (None, Selection::Project(name) | Selection::ProjectSettings(name)) => {
                self.snapshot.projects.iter().any(|p| &p.name == name)
            }
            (None, _) => true,
        }
    }

    /// Shows the page of `visit`, its machine's pages in front.
    pub(super) fn show_visit(
        &mut self,
        visit: crate::history::Visit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = self.under_id(cx);
        self.show_selection(visit.selection.clone(), window, cx);
        if let (Selection::Session(id), Some(page)) = (&visit.selection, self.session_page.clone())
        {
            let agent = visit.agent.unwrap_or_else(|| id.clone());
            // A launch of another machine than the page's shows again, read there.
            match page.read(cx).launch_shown(&agent) {
                Some((machine, launch)) => self.show_launch(&page, machine, launch, cx),
                None => page.update(cx, |page, cx| page.show(&agent, cx)),
            }
        }
        // The settings show the subject that was shown there.
        if visit.selection == Selection::Settings
            && let Some(frame) = self.main.read(cx).settings_frame().cloned()
        {
            frame.update(cx, |frame, cx| frame.stand(visit.subject, window, cx));
        }
        if matches!(visit.selection, Selection::ProjectSettings(_))
            && let Some(frame) = self.main.read(cx).project_frame().cloned()
        {
            frame.update(cx, |frame, cx| frame.stand(visit.subject, window, cx));
        }
        // A project's page shows the tab it was left on: Progress, or Work again.
        if matches!(visit.selection, Selection::Project(_))
            && let Some(page) = self.main.read(cx).project_page().cloned()
        {
            let tab = match (visit.tab, page.read(cx).tab()) {
                (Some(tab), _) => Some(tab),
                (None, PageTab::Progress | PageTab::Routines | PageTab::Memory | PageTab::Done) => {
                    Some(PageTab::Work)
                }
                (None, _) => None,
            };
            if let Some(tab) = tab {
                page.update(cx, |page, cx| page.choose(tab, cx));
                self.feed_progress(cx);
            }
            self.show_piece(visit.piece.as_deref(), window, cx);
        }
        self.keep_page(cx);
        self.leave_panels(window, cx);
        // The page that held the focus is gone.
        window.focus(&self.focus, cx);
        self.focus_panel(before, window, cx);
    }

    /// The daemon keeps the page shown: the window opens on it the next time. Not one it only shows
    /// until the page it was left on can be, nor a dialog over a page.
    fn keep_page(&mut self, cx: &App) {
        if !self.kept_read || self.reopen.is_some() || self.shows_modal(cx) {
            return;
        }
        let page = match &self.selected {
            // A project of another machine by its row, which opens that machine's.
            Some(Selection::Project(name)) => {
                let row = self.row_of(self.front.as_deref(), name);
                Some(format!("project:{row}"))
            }
            _ => self.page_name(cx),
        };
        if page.is_some() && page != self.page_kept {
            self.page_kept = page.clone();
            self.perform_here(Command::WindowSet {
                key: crate::kept::PAGE.to_owned(),
                value: serde_json::json!(page),
            });
        }
    }

    /// The daemon said the page the window was left on: it opens, unless another was asked since or
    /// this machine hides it.
    pub(super) fn page_as_kept(&mut self, page: Option<String>) {
        self.page_kept = page;
        let left = self.page_kept.as_deref().and_then(page_named);
        let hidden = match &left {
            Some((Selection::Bot(id), _)) => self.is_bot_hidden(id),
            Some((Selection::Project(name), _)) => self.is_hidden(name),
            _ => false,
        };
        if self.reopen.is_none() && !self.opened && !hidden {
            self.reopen = left;
        }
    }

    /// The history stands on the subject the settings show, when they are the page open.
    pub(super) fn note_subject(&mut self, cx: &App) {
        let main = self.main.read(cx);
        let at = match self.selected {
            Some(Selection::Settings) => main.settings_frame().map(|frame| frame.read(cx).at(cx)),
            Some(Selection::ProjectSettings(_)) => {
                main.project_frame().map(|frame| frame.read(cx).at(cx))
            }
            _ => None,
        };
        if let Some(at) = at {
            self.history.stand_on_subject(at);
        }
    }

    /// The row of the sidebar that shows the page open: the session's own, or the launcher's of a
    /// launch, which has no row of its own (#1635).
    pub(super) fn highlighted(&self, cx: &App) -> Option<String> {
        let Some(Selection::Session(id)) = self.selected_under(cx) else {
            return None;
        };
        Some(self.launcher_of(id).unwrap_or_else(|| id.clone()))
    }

    /// The row of what launched the session of the row `id`, when an agent did.
    pub(super) fn launcher_of(&self, id: &str) -> Option<String> {
        self.snapshot
            .session(id)
            .or_else(|| self.snapshot.elsewhere(id))
            .filter(|session| self.snapshot.launched(session))
            .and_then(|session| self.snapshot.launcher_row(session))
    }

    /// The page open, the one under it while a modal is over it: its row keeps its state.
    fn selected_under(&self, cx: &App) -> Option<&Selection> {
        match &self.selected {
            Some(selection) if self.is_modal(selection, cx) => self
                .behind
                .as_ref()
                .and_then(|(_, selection)| selection.as_ref()),
            selected => selected.as_ref(),
        }
    }

    /// Gives the selected state to the row that shows the page open, and takes it from the others.
    pub(super) fn highlight(&mut self, cx: &mut Context<Self>) {
        let on = self.highlighted(cx);
        for (id, row) in &self.sessions {
            let selected = on.as_deref() == Some(id.as_str());
            if row.read(cx).is_selected() != selected {
                row.update(cx, |row, cx| row.set_selected(selected, cx));
            }
        }
        let project = match self.selected_under(cx) {
            Some(Selection::Project(name)) => Some(name.clone()),
            _ => None,
        };
        let nodes = self.projects.values().chain(self.machine_projects.values());
        for node in nodes.cloned().collect::<Vec<_>>() {
            let selected = project.as_deref() == Some(node.read(cx).name());
            if node.read(cx).is_selected() != selected {
                node.update(cx, |node, cx| node.set_selected(selected, cx));
            }
        }
        // A bot's row as soon as its page opens, not at the next read of the bots.
        let bot = self.selected_bot();
        self.bots_section
            .update(cx, |section, cx| section.set_selected(bot, cx));
    }

    fn show_selection(
        &mut self,
        selection: Selection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A place asked in a project's settings not made yet is for them alone: another page
        // shown drops it.
        if self
            .reveal_asked
            .as_ref()
            .is_some_and(|(project, _)| selection != Selection::ProjectSettings(project.clone()))
        {
            self.reveal_asked = None;
        }
        // A run's result whose session is not read yet gives way to it as well.
        self.run_to_open = None;
        // A modal over the page: the page, its row and what it reads stay as they are.
        let modal = self.is_modal(&selection, cx);
        let from_a_modal = self.shows_modal(cx);
        // Recorded when the modal is asked (`reach` brings another machine's pages first).
        if modal && !from_a_modal && self.behind.is_none() {
            self.behind = Some((self.front.clone(), self.selected.clone()));
        } else if !modal {
            self.behind = None;
        }
        // The window's root holds the keys under a modal: Escape closes the topmost dialog
        // first, then the modal.
        if modal && !from_a_modal {
            self.modals.update(cx, |modals, _| modals.forget_focus());
            window.focus(&self.focus, cx);
        }
        // Opened, the session's changes are seen: its mark goes, and its notifications are read.
        if let Selection::Session(id) = &selection {
            self.read_session(id);
            if self.news.remove(id).is_some() {
                self.ring(cx);
            }
            // Its bot's page is in front under it.
            if let Some(bot) = self.bot_over(id).and_then(|bot| self.bot_session(&bot)) {
                self.read_session(&bot);
            }
        }
        // So are a bot's, whose page is its conversation, on whichever machine it runs.
        if let Selection::Bot(id) | Selection::BotSessions(id) = &selection
            && let Some(session) = self.bot_session(id)
        {
            self.read_session(&session);
        }
        // Deferred: the switcher itself may be what opens it.
        if let Selection::Bot(id) = &selection {
            let (switcher, id) = (self.switcher.clone(), id.clone());
            cx.defer(move |cx| switcher.update(cx, |switcher, _| switcher.visited(&id)));
        }
        // Opened, the page reads the providers again: the file is the user's to edit by hand.
        let tab = self.selected_on.as_ref().map(|(_, tab)| *tab);
        let moved = self.selected_on.as_ref().map(|(front, _)| front) != Some(&self.front);
        if moved || self.selected.as_ref() != Some(&selection) {
            crate::opening::forget_edit(cx);
        }
        if selection == Selection::Settings && (self.selected != Some(Selection::Settings) || moved)
        {
            // A page opened afresh starts on its first tab; a link then chooses its own. Another
            // machine chosen in it stays on the tab shown.
            let tab = match self.selected == Some(Selection::Settings) {
                true => tab.unwrap_or(0),
                false => 0,
            };
            self.settings.update(cx, |page, cx| page.choose(tab, cx));
            if let Some(frame) = self.main.read(cx).settings_frame().cloned() {
                let open = self.selected == Some(Selection::Settings);
                frame.update(cx, |frame, cx| match open {
                    true => frame.read(cx),
                    false => frame.opened(window, cx),
                });
            }
            self.actions.send(Command::ReadProviders);
            self.read_settings();
            self.read_pages(cx);
        }
        // A project's pages of another machine read what was read of it, by its own link. Its
        // settings read only themselves: what they show is the project's, not the machine's
        // sessions (#1614).
        if let (Some(front), Selection::Project(_) | Selection::ProjectSettings(_)) =
            (self.front.clone(), &selection)
        {
            if !self.listed_there(&selection, cx) {
                self.copy_of(&front);
            }
            self.read_pages(cx);
        }
        // The page of the settings lists the projects of its machine; a project's follows what
        // changes there.
        let lists = matches!(
            selection,
            Selection::Settings | Selection::ProjectSettings(_)
        ) && crate::settings::frame::as_page(cx);
        if let Some(front) = self.front.clone().filter(|_| lists) {
            self.copy_of(&front);
        }
        // A copy is read only while a page of its machine shows its projects: left, its link
        // ends, and the page coming back reads it again.
        let of_a_project = lists
            || matches!(
                selection,
                Selection::Project(_) | Selection::ProjectSettings(_)
            );
        let (front, composed) = (self.front.clone(), self.composed_on(cx));
        if !modal {
            self.copies.retain(|machine, _| {
                let it = Some(machine.as_str());
                (of_a_project && front.as_deref() == it) || composed.as_deref() == it
            });
        }
        // Left, the services page stops reading the output it shows: nothing is in sight.
        if self.selected == Some(Selection::Services) && selection != Selection::Services && !modal
        {
            self.services.update(cx, |page, cx| page.close_output(cx));
        }
        // The settings left, what they read as they stand there is read no more.
        if self.selected == Some(Selection::Settings) && selection != Selection::Settings && !modal
        {
            self.settings.update(cx, |page, cx| page.leave(cx));
        }
        // Opened, the services are read again: what runs changes outside the window too.
        if selection == Selection::Services && self.selected != Some(Selection::Services) {
            self.services.update(cx, |page, cx| page.opened(cx));
        }
        if let Selection::BotSessions(id) = &selection {
            self.hold_bot_sessions(id, window, cx);
        }
        let page = self.page_of(&selection, cx);
        // A session of this machine the read left out (one that ended before those "Ended"
        // lists) is read for its page, which shows once it is (#1744).
        if page == Page::Empty
            && self.front.is_none()
            && let Selection::Session(id) = &selection
        {
            self.seen.want(id);
        }
        self.selected = Some(selection);
        self.tell_window_presence(window);
        self.highlight(cx);
        let tab = self.settings.read(cx).tab();
        self.selected_on = Some((self.front.clone(), tab));
        self.show_page(page, window, cx);
        self.say_reading(cx);
        self.refresh_project(cx);
        self.read_bot_sessions(cx);
    }

    /// What the front machine's pages read once, the first time one of them is shown: the parts
    /// of Flottille it runs and its connections.
    fn read_pages(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.pages_read, true) {
            return;
        }
        self.extensions.update(cx, |registry, cx| registry.read(cx));
        let connections = self.settings.read(cx).connections().clone();
        connections.update(cx, |section, cx| section.read(cx));
    }

    /// Whether `selection` is a project's settings on another machine whose list of projects
    /// already has it: they open at once, read alone. A project just added is not listed yet, and
    /// the machine itself is read for it, so that its page is never the empty one (#1614).
    pub(super) fn listed_there(&self, selection: &Selection, cx: &App) -> bool {
        let Selection::ProjectSettings(name) = selection else {
            return false;
        };
        self.front.as_deref().is_some_and(|front| {
            self.machines
                .read(cx)
                .machines()
                .is_some_and(|read| read.has_project(Some(front), name))
        })
    }

    /// The page of what is selected, as the daemon last gave it.
    pub(super) fn page_of(&self, selection: &Selection, cx: &App) -> Page {
        match selection {
            // A bot's page is its conversation, drawn by a session's page with the bot's header.
            Selection::Bot(id) => match (self.snapshot.bot(id), self.bot_statuses.get(id)) {
                (Some(bot), Some(status)) => Page::Session {
                    id: id.clone(),
                    title: bot.name.clone(),
                    header: bot.name.clone(),
                    place: None,
                    status: status.clone(),
                },
                _ => Page::Empty,
            },
            Selection::BotSessions(id) => self.bot_sessions_page(id, cx),
            Selection::Settings => Page::Settings,
            Selection::Services => Page::Services,
            // A dialog over the page, never a page.
            Selection::WhatsNew => Page::Empty,
            // A project just added is not in the daemon's last read yet: its page, open, stays.
            Selection::ProjectSettings(name) => {
                let open = self
                    .project_settings
                    .as_ref()
                    .is_some_and(|page| page.read(cx).name() == name);
                // Another machine's project is known from the list of its projects: its settings
                // open without a read of the whole machine, their sections loading as here (#1614).
                if open
                    || self.listed_there(selection, cx)
                    || self.pages().projects.iter().any(|p| &p.name == name)
                {
                    Page::ProjectSettings { name: name.clone() }
                } else {
                    Page::Empty
                }
            }
            Selection::Project(name) => {
                match self.pages().projects.iter().find(|p| &p.name == name) {
                    Some(project) => Page::Project {
                        name: project.name.clone(),
                    },
                    None => Page::Empty,
                }
            }
            Selection::Session(id) => {
                let agent = self.agent_of(id);
                let open = self
                    .session_page
                    .iter()
                    .chain(self.standing.iter())
                    .map(|page| page.read(cx))
                    .find(|page| page.id() == agent);
                // Another machine's session: its row of the one list is its page's title.
                if agent != *id
                    && let Some(row) = self.snapshot.elsewhere(id)
                {
                    let status = match (self.sessions.get(id), open) {
                        (Some(row), _) => row.read(cx).status(),
                        (None, Some(page)) => page.status().clone(),
                        (None, None) => return Page::Empty,
                    };
                    return Page::Session {
                        id: id.clone(),
                        title: row.title.clone(),
                        header: self.header_of(row),
                        place: None,
                        status,
                    };
                }
                match (self.snapshot.session(id), self.sessions.get(id), open) {
                    (Some(session), Some(row), _) => Page::Session {
                        id: id.clone(),
                        title: session.title.clone(),
                        header: self.header_of(session),
                        place: session.place.clone(),
                        status: row.read(cx).status(),
                    },
                    // A session whose workspace was removed has no row in the tree: its page,
                    // open, stays open.
                    (Some(session), None, Some(page)) => Page::Session {
                        id: id.clone(),
                        title: session.title.clone(),
                        header: self.header_of(session),
                        place: session.place.clone(),
                        status: page.status().clone(),
                    },
                    // The page of a session being started, and of one just started that the list
                    // does not have yet: it is the session's page, never an empty one (#1579).
                    (None, None, Some(page)) if page.is_starting(cx) => Page::Session {
                        id: id.clone(),
                        title: page.title().to_owned(),
                        header: page.header().to_owned(),
                        place: page.place().clone(),
                        status: page.status().clone(),
                    },
                    (None, None, _)
                        if let Some(started) =
                            self.just_started.as_ref().filter(|s| s.row == *id) =>
                    {
                        Page::Session {
                            id: id.clone(),
                            title: started.title.clone(),
                            header: started.title.clone(),
                            place: started.place.clone(),
                            status: started.status.clone(),
                        }
                    }
                    _ => Page::Empty,
                }
            }
        }
    }

    /// The words the page header of `session` says: its row's first line by the row's own rule,
    /// read from the session, not from its row, which can go while its page stays open (#1661).
    pub(super) fn header_of(&self, session: &crate::model::Session) -> String {
        let leads = session.subject.is_some()
            && !session.renamed
            && crate::leads::summaries_of(&self.snapshot).contains_key(&session.id);
        crate::model::header_line(
            session.subject.as_ref(),
            session.renamed,
            leads,
            &session.title,
        )
    }
}
