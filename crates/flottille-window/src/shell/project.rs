//! A project's page and its tabs: what each reads, and what the daemon answers it.

use gpui_design_system::{Toast, toast};
use gpui_kit::{App, Context, Entity, Window};

use super::pages::Work;
use super::{Selection, Shell};
use crate::actions::Command;
use crate::model::Preparation;
use crate::project::{PageTab, PlaceData, ProjectData, SessionLine};
use crate::project_removal::ProjectRemoval;
use crate::project_settings::ProjectSettingsPage;

impl Shell {
    /// The pull requests and tickets of the open project page, when it is `project`'s.
    pub(super) fn project_items_of(
        &self,
        project: &str,
        cx: &App,
    ) -> Option<Entity<crate::items::ProjectItems>> {
        let page = self.main.read(cx).project_page()?.read(cx);
        (page.name() == project).then(|| page.items().clone())
    }

    /// The Routines tab of the open project page, when it is `project`'s.
    pub(super) fn project_routines_of(
        &self,
        project: &str,
        cx: &App,
    ) -> Option<Entity<crate::routines::RoutinesTab>> {
        let page = self.main.read(cx).project_page()?.read(cx);
        (page.name() == project).then(|| page.routines().clone())
    }

    /// The Memory tab of the open project page, when it is `project`'s.
    fn project_memory_of(
        &self,
        project: &str,
        cx: &App,
    ) -> Option<Entity<crate::memory::MemoryTab>> {
        let page = self.main.read(cx).project_page()?.read(cx);
        (page.name() == project).then(|| page.memory().clone())
    }

    /// The daemon's answer to a request of the memory: to its tab of Settings, to the Memory tab
    /// of the project page that asked, or to the project's settings.
    pub(super) fn memory_answered(
        &mut self,
        then: crate::memory::Then,
        answer: Result<serde_json::Value, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match then {
            crate::memory::Then::Settings(then) => {
                let memory = self.settings.read(cx).memory().clone();
                memory.update(cx, |memory, cx| memory.answered(then, answer, window, cx));
            }
            crate::memory::Then::Tab(project, then) => {
                if let Some(tab) = self.project_memory_of(&project, cx) {
                    tab.update(cx, |tab, cx| tab.answered(then, answer, window, cx));
                }
            }
            crate::memory::Then::Project(project, then) => {
                if let Some(page) = self.settings_of_project(&project, cx) {
                    let memory = page.read(cx).memory().clone();
                    memory.update(cx, |memory, cx| memory.answered(then, answer, cx));
                } else if let (crate::memory::project::Then::Set, Err(why)) = (then, answer) {
                    let said = crate::memory::project::refused(&project);
                    toast(Toast::failure(said).detail(why), cx);
                }
            }
            crate::memory::Then::Bot(bot, then) => {
                if let Some(tab) = self.bot_memory.read(cx).tab_of(&bot) {
                    tab.update(cx, |tab, cx| tab.answered(then, answer, window, cx));
                }
                return;
            }
            crate::memory::Then::Session(session, then) => {
                if let Some(page) = self.open_page(&session, cx) {
                    page.update(cx, |page, cx| page.memory_answered(then, answer, cx));
                }
            }
        }
        let _ = window;
    }

    /// The session page shown follows what becomes of its agents' notes.
    fn memory_of_sessions(&mut self, name: &str, data: &serde_json::Value, cx: &mut Context<Self>) {
        for page in self.open_pages().cloned().collect::<Vec<_>>() {
            page.update(cx, |page, cx| page.memory_event(name, data, cx));
        }
    }

    /// Opens the project's Memory tab on the entry `entry`, unfolded: a step's `filed as M-230`
    /// leads there.
    pub fn open_memory_entry(
        &mut self,
        project: &str,
        entry: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open(Selection::Project(project.to_owned()), window, cx);
        if let Some(page) = self.main.read(cx).project_page().cloned()
            && page.read(cx).name() == project
        {
            let entry = entry.to_owned();
            page.update(cx, |page, cx| page.show_memory_entry(entry, cx));
        }
        self.history.show_tab(project, Some(PageTab::Memory));
    }

    /// Opens the project's Memory tab: its settings lead there.
    pub fn open_memory(&mut self, project: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open(Selection::Project(project.to_owned()), window, cx);
        if let Some(page) = self.main.read(cx).project_page().cloned()
            && page.read(cx).name() == project
        {
            page.update(cx, |page, cx| page.choose(PageTab::Memory, cx));
        }
        self.history.show_tab(project, Some(PageTab::Memory));
    }

    /// An event of the memory: each view that shows what it changes reads it again. One of
    /// this machine's switch is every project's.
    pub(super) fn memory_changed(
        &mut self,
        name: &str,
        project: Option<&str>,
        data: &serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        let memory = self.settings.read(cx).memory().clone();
        memory.update(cx, |memory, cx| memory.changed(name, cx));
        if let Some(page) = self.main.read(cx).project_page().cloned() {
            let (shown, tab) = {
                let page = page.read(cx);
                (page.name().to_owned(), page.memory().clone())
            };
            if project.is_none_or(|project| project == shown) {
                tab.update(cx, |tab, cx| tab.changed(name, data, cx));
            }
        }
        if let Some(page) = self.project_settings.clone() {
            let shown = page.read(cx).name().to_owned();
            if name == "memory.settings_changed" && project.is_none_or(|project| project == shown) {
                let memory = page.read(cx).memory().clone();
                memory.update(cx, |memory, cx| memory.read(cx));
            }
        }
        // A bot's own memory open reads its entries again when one of them changes, and its notes
        // waiting when a note is taken, filed or held back.
        if let Some(tab) = self.bot_memory.read(cx).tab() {
            tab.update(cx, |tab, cx| tab.notes_changed(name, cx));
            if tab.read(cx).owner().bot() == data["bot"].as_str() {
                tab.update(cx, |tab, cx| tab.changed(name, data, cx));
            }
        }
        self.memory_of_sessions(name, data, cx);
    }

    /// The tasks of the open project page, when it is `project`'s.
    pub(super) fn project_tasks_of(
        &self,
        project: &str,
        cx: &App,
    ) -> Option<Entity<crate::tasks::ProjectTasks>> {
        let page = self.main.read(cx).project_page()?.read(cx);
        (page.name() == project).then(|| page.tasks().clone())
    }

    /// The confirmation that asked to remove `project`: its settings page's, or its row's when its
    /// settings file is gone.
    pub(super) fn removal_of(&self, project: &str, cx: &App) -> Option<Entity<ProjectRemoval>> {
        match self.settings_of_project(project, cx) {
            Some(page) => Some(page.read(cx).removal().clone()),
            None => self.removal_of_unconfigured(project, cx),
        }
    }

    /// The confirmation on the row of `project`, a project with no settings file: this machine's,
    /// so none for an answer of another machine, whose project of that name is its own.
    pub(super) fn removal_of_unconfigured(
        &self,
        project: &str,
        cx: &App,
    ) -> Option<Entity<ProjectRemoval>> {
        if self.answering.is_some() {
            return None;
        }
        self.gone
            .iter()
            .filter(|((name, _), _)| name == project)
            .find_map(|(_, node)| node.read(cx).removal().cloned())
    }

    /// The open settings page, when it is `project`'s.
    pub(super) fn settings_of_project(
        &self,
        project: &str,
        cx: &App,
    ) -> Option<Entity<ProjectSettingsPage>> {
        self.project_settings
            .clone()
            .filter(|page| page.read(cx).name() == project)
    }

    pub(super) fn workspace_answered(
        &mut self,
        project: &str,
        name: &str,
        refused: Option<&str>,
        done: crate::session::Removed<'_>,
        cx: &mut Context<Self>,
    ) {
        if let Some(page) = self.main.read(cx).project_page().cloned()
            && page.read(cx).name() == project
            && let Some(block) = page.read(cx).block(&Some(name.to_owned()), cx)
        {
            block.update(cx, |block, cx| block.answered(refused, done, cx));
        } else if let Some(page) = self.session_page.clone() {
            // A removal asked from the session's rail.
            page.update(cx, |page, cx| {
                page.removal_answered(project, name, refused, done, cx)
            });
        }
    }

    /// Tells the open project's settings who has the project, who works in it and what its sessions
    /// may start on: they read none of it in the shell as they draw.
    pub(super) fn feed_project_settings(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.project_settings.clone() else {
            return;
        };
        let (name, machine) = {
            let page = page.read(cx);
            (page.name().to_owned(), page.machine().map(str::to_owned))
        };
        let works = |bot: &&crate::model::Bot| {
            let scope = bot.scope.as_ref();
            bot.machine == machine && scope.is_none_or(|scope| scope.contains(&name))
        };
        let people = crate::project_settings::People {
            homes: self.project_homes(&name),
            bots: self.snapshot.bots.iter().filter(works).cloned().collect(),
            providers: self.providers.clone(),
            hidden: machine.is_none().then(|| self.is_hidden(&name)),
        };
        page.update(cx, |page, cx| page.set_people(people, cx));
    }

    /// Brings the open project's page up to what the daemon last gave, and asks for its details
    /// again.
    pub(super) fn refresh_project(&mut self, cx: &mut Context<Self>) {
        self.feed_new_session(cx);
        self.feed_progress(cx);
        self.feed_project_settings(cx);
        let Some(page) = self.main.read(cx).project_page().cloned() else {
            // A page opened later is a new one: it asks for its details.
            self.details_of = None;
            return;
        };
        let name = page.read(cx).name().to_owned();
        // Its row in the projects' list, whose name may be another machine's (#1410).
        let row = self.row_of(self.front.as_deref(), &name);
        // Another machine's project page reads what was read of it.
        let read = self.pages().clone();
        let Some(project) = read.projects.iter().find(|p| p.name == name) else {
            return;
        };
        let work: Work = (
            project.clone(),
            read.workspaces
                .iter()
                .filter(|w| w.project == name)
                .map(|w| (w.name.clone(), w.preparation.clone()))
                .collect(),
            read.sessions
                .iter()
                .filter(|s| s.project == name)
                .map(|s| (s.id.clone(), s.mark))
                .collect(),
        );
        let sessions_of: Vec<&crate::model::Session> = read
            .sessions
            .iter()
            .filter(|s| s.project == name && !s.ended)
            .collect();
        let line = |session: &crate::model::Session, cx: &App| {
            // The sessions it leads, and the one that leads it: each said once, where it works.
            let leads = sessions_of
                .iter()
                .filter(|led| led.pilot.as_deref() == Some(session.id.as_str()))
                .map(|led| (led.id.clone(), led.place.clone()))
                .collect();
            let pilot = session.pilot.as_ref().map(|pilot| {
                let title = sessions_of
                    .iter()
                    .find(|s| &s.id == pilot)
                    .map(|s| s.title.clone())
                    .or_else(|| session.led_by.clone())
                    .unwrap_or_else(|| pilot.clone());
                (pilot.clone(), title)
            });
            let question = (session.mark == Some(crate::state::AgentState::NeedsYou))
                .then(|| {
                    read.bell
                        .iter()
                        .rev()
                        .find(|item| {
                            item.needs_you
                                && !item.resolved
                                && item.session.as_deref() == Some(session.id.as_str())
                        })
                        .map(|item| item.detail.clone())
                })
                .flatten();
            // Another machine's session is known here by its row of the one list.
            let id = match &self.front {
                Some(front) => crate::model::elsewhere_id(front, &session.id),
                None => session.id.clone(),
            };
            self.sessions.get(&id).map(|row| SessionLine {
                id: id.clone(),
                title: session.title.clone(),
                agents: session.agents,
                mark: session.mark,
                active_at: session.active_at,
                status: row.read(cx).status(),
                leads,
                pilot,
                question,
            })
        };
        let mut places = vec![PlaceData {
            place: None,
            meta: None,
            folder: project.folder.clone(),
            steps: Vec::new(),
            total_ms: None,
            made: Vec::new(),
            preparation: Preparation::Ready,
            teardown: Vec::new(),
            waits_for_disk: false,
            sessions: read
                .sessions_in(&name, &None)
                .filter(|s| !s.ended)
                .filter_map(|s| line(s, cx))
                .collect(),
        }];
        // Work lists the workspaces from the newest to the oldest, in an order nothing changes.
        let mut workspaces: Vec<&crate::model::Workspace> = read
            .workspaces
            .iter()
            .filter(|w| w.project == name)
            .collect();
        workspaces.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| a.name.cmp(&b.name))
        });
        for workspace in workspaces {
            let place = Some(workspace.name.clone());
            places.push(PlaceData {
                meta: Some(format!("from {}", workspace.bases.join(", "))),
                folder: workspace.folder.clone(),
                steps: workspace.steps.clone(),
                total_ms: workspace.total_ms,
                made: workspace.made.clone(),
                preparation: workspace.preparation.clone(),
                teardown: workspace.teardown.clone(),
                waits_for_disk: workspace.waits_for_disk,
                sessions: read
                    .sessions_in(&name, &place)
                    .filter(|s| !s.ended)
                    .filter_map(|s| line(s, cx))
                    .collect(),
                place,
            });
        }
        let data = ProjectData {
            name: name.clone(),
            folder: project.folder.clone(),
            repositories: project.repositories.clone(),
            places,
            tracked: project.tracked,
            row: row.clone(),
            machines: self.machine_sessions(&row, cx),
        };
        page.update(cx, |page, cx| page.set(data, cx));
        self.say_crew(cx);
        self.feed_composer(self.front.as_deref(), &name, cx);
        if self
            .details_of
            .as_ref()
            .is_none_or(|(asked, then)| *asked != name || *then != work)
        {
            self.details_of = Some((name.clone(), work));
            self.details_asked += 1;
            self.actions.send(Command::Details(name));
        }
    }

    /// The sessions of `project` on the machines whose page of it is not shown, as the one list
    /// has them (`docs/remote.md`, "One list of every machine"): one block a machine, in the order
    /// the project's row marks them, this machine's own while another machine's page is shown.
    fn machine_sessions(&self, project: &str, cx: &App) -> Vec<crate::project::MachineSessions> {
        let list = &self.snapshot;
        let Some(row) = list.projects.iter().find(|p| p.name == project) else {
            return Vec::new();
        };
        let this = list.this_machine.clone().unwrap_or_default();
        let line = |id: &str, title: &str, mark, active_at, cx: &App| {
            self.sessions.get(id).map(|row| SessionLine {
                id: id.to_owned(),
                title: title.to_owned(),
                agents: 1,
                mark,
                active_at,
                status: row.read(cx).status(),
                leads: Vec::new(),
                pilot: None,
                question: None,
            })
        };
        let mut blocks = Vec::new();
        for home in &row.homes {
            let shown = match (&self.front, home.here) {
                (None, here) => here,
                (Some(front), _) => *front == home.machine,
            };
            if shown {
                continue;
            }
            let mut sessions: Vec<SessionLine> = match home.here {
                true => list
                    .sessions
                    .iter()
                    .filter(|s| s.project == project && !s.ended && s.pilot.is_none())
                    .filter_map(|s| line(&s.id, &s.title, s.mark, s.active_at, cx))
                    .collect(),
                false => list
                    .elsewhere
                    .iter()
                    .filter(|s| s.project == project && s.pilot.is_none())
                    .filter(|s| {
                        s.elsewhere
                            .as_ref()
                            .is_some_and(|there| there.listed && there.machine == home.machine)
                    })
                    .filter_map(|s| line(&s.id, &s.title, s.mark, s.active_at, cx))
                    .collect(),
            };
            // A machine with no session of it says nothing.
            if sessions.is_empty() {
                continue;
            }
            sessions.sort_by_key(|a| std::cmp::Reverse(a.active_at));
            blocks.push(crate::project::MachineSessions {
                machine: home.machine.clone(),
                icon: home.icon.clone(),
                colour: home.colour.clone(),
                state: match home.here || home.machine == this {
                    true => "this machine".to_owned(),
                    false => home.state.clone(),
                },
                offline: home.offline,
                sessions,
            });
        }
        blocks
    }

    /// Opens the project's Memory tab on what a session noted: its rail's line asks it.
    pub fn open_memory_of_session(
        &mut self,
        project: &str,
        session: &str,
        title: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open(Selection::Project(project.to_owned()), window, cx);
        if let Some(page) = self.main.read(cx).project_page().cloned()
            && page.read(cx).name() == project
        {
            let (session, title) = (session.to_owned(), title.to_owned());
            page.update(cx, |page, cx| page.show_memory_of(session, title, cx));
        }
        self.history.show_tab(project, Some(PageTab::Memory));
    }

    /// Opens the detail of a pull request or a ticket of the project, by its number or key
    /// (`#212`, `api#212`, `ABC-41`), as a source of the memory names it: the page's list of its
    /// kind, its detail over it.
    pub fn open_item_of(
        &mut self,
        project: &str,
        kind: &str,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.main.read(cx).project_page().cloned() else {
            return;
        };
        if page.read(cx).name() != project {
            return;
        }
        let (word, listed) = match kind {
            "pull" => ("pull", crate::items::Kind::Pulls),
            _ => ("ticket", crate::items::Kind::Tickets),
        };
        let items = page.read(cx).items().clone();
        items.update(cx, |items, cx| items.choose(listed, cx));
        page.update(cx, |page, cx| page.choose(PageTab::Lists, cx));
        // A page just opened has its lists to read: the item opens once they are.
        items.update(cx, |items, cx| items.open_when_listed(word, key, cx));
        let _ = window;
    }
}
