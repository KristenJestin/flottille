//! The dialogs of the window: a project added, a session renamed, what a task's run asks.

use gpui_kit::{AppContext as _, Context, Entity, Window};

use super::{Selection, Shell};
use crate::actions::Command;
use crate::add_project::{AddProject, Then};
use crate::composer::Composer;
use crate::kept::DraftKey;
use crate::page::Page;
use crate::project::NewWorkspace;
use crate::project_settings::ProjectSettingsPage;
use crate::rename::RenameSession;
use crate::settings::frame::{Frame, Went};
use crate::tree::ProjectNode;

pub(super) type Forms = (Entity<Composer>, Entity<NewWorkspace>);

impl Shell {
    /// The composer of a project whose page was opened.
    pub fn composer_of(&self, project: &str) -> Option<&Entity<Composer>> {
        self.forms.get(project).map(|(composer, _)| composer)
    }

    pub fn new_workspace_of(&self, project: &str) -> Option<&Entity<NewWorkspace>> {
        self.forms.get(project).map(|(_, form)| form)
    }

    /// The composer and form of the page's project, made the first time.
    pub(super) fn forms_for(
        &mut self,
        page: &Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Forms> {
        let Page::Project { name } = page else {
            return None;
        };
        let forms = self.forms_of(name, window, cx);
        let machine = self.pages_machine();
        self.feed_composer(machine.as_deref(), name, cx);
        Some(forms)
    }

    /// The composer and form of the project `name` of the machine whose pages these are, made the
    /// first time.
    pub(super) fn forms_of(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Forms {
        let this = cx.entity().downgrade();
        let machine = self.pages_machine();
        let drafted_on = machine.clone();
        let made = !self.forms.contains_key(name);
        let forms = self.forms.entry(name.to_owned()).or_insert_with(|| {
            let (a, b) = (
                crate::commands::ShellOf::on(this.clone(), machine.clone()),
                crate::commands::ShellOf::on(this, machine),
            );
            (
                cx.new(|cx| Composer::new(a, name.to_owned(), window, cx)),
                cx.new(|cx| NewWorkspace::new(b, name.to_owned(), window, cx)),
            )
        });
        if made {
            // What the daemon keeps of its draft comes back as an `Outcome::Draft`.
            self.actions.send(Command::DraftRead {
                key: DraftKey::Project {
                    machine: drafted_on,
                    name: name.to_owned(),
                },
            });
        }
        forms.clone()
    }

    /// The form that makes a workspace of `project` on `machine`, once it was made.
    pub(crate) fn workspace_form_on(
        &self,
        machine: Option<&str>,
        project: &str,
    ) -> Option<Entity<NewWorkspace>> {
        self.forms_on(machine, project).map(|(_, form)| form)
    }

    /// The open project's settings page, made the first time, and kept while the same project's
    /// settings are open; opened, it asks the daemon for them.
    pub(super) fn project_settings_for(
        &mut self,
        page: &Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<ProjectSettingsPage>> {
        let Page::ProjectSettings { name } = page else {
            self.project_settings = None;
            self.main
                .update(cx, |main, cx| main.set_project_frame(None, cx));
            return None;
        };
        if let Some(open) = self.project_settings.clone()
            && open.read(cx).name() == name
        {
            self.frame_project_settings(&open, window, cx);
            return Some(open);
        }
        let this = cx.entity().downgrade();
        let this = crate::commands::ShellOf::on(this, self.pages_machine());
        let made = cx.new(|cx| ProjectSettingsPage::new(this, name.clone(), window, cx));
        // The shell is being updated here: it asks the daemon itself, not through the page.
        self.perform(Command::ReadProjectSettings(name.clone()));
        self.perform(Command::RulesRead {
            project: Some(name.clone()),
        });
        self.perform(Command::WorkspacesFolderRead {
            project: Some(name.clone()),
        });
        self.perform(Command::NotificationSettingsRead);
        // The Tracker's dialog says the state of its key, and lends it to a connection.
        self.perform(Command::Vault);
        self.perform(Command::FeatureKeys);
        self.project_settings = Some(made.clone());
        self.feed_project_settings(cx);
        self.frame_project_settings(&made, window, cx);
        if let Some((_, at)) = self.reveal_asked.take_if(|(project, _)| project == name) {
            if let Some(frame) = self.main.read(cx).project_frame().cloned() {
                let (subject, place) = at.place();
                frame.update(cx, |frame, cx| frame.lead_to(subject, place, window, cx));
            }
            made.update(cx, |page, cx| page.reveal(at, cx));
        }
        Some(made)
    }

    /// The settings `page` in the frame of the main area, while the settings are pages. The same
    /// project's, of another machine or made again, keep the frame, which stays on its subject.
    fn frame_project_settings(
        &mut self,
        page: &Entity<ProjectSettingsPage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !crate::settings::frame::as_page(cx) {
            return;
        }
        let name = page.read(cx).name().to_owned();
        let there = self.main.read(cx).project_frame().cloned();
        if let Some(frame) = there.filter(|frame| frame.read(cx).page().read(cx).name() == name) {
            frame.update(cx, |frame, cx| frame.set_page(page.clone(), cx));
            return;
        }
        let page = page.clone();
        let frame = cx.new(|cx| Frame::new(page, window, cx));
        // Made again while it is shown, its machine read anew, it is where it was.
        let there = self.history.current().filter(
            |visit| matches!(&visit.selection, Selection::ProjectSettings(shown) if *shown == name),
        );
        let there = there.and_then(|visit| visit.subject);
        frame.update(cx, |frame, cx| {
            if there.is_some() {
                frame.stand(there, window, cx);
            }
            frame.take_focus(window, cx)
        });
        cx.subscribe(&frame, |shell, _, went: &Went, _| {
            shell.history.show_subject(went.0)
        })
        .detach();
        self.main
            .update(cx, |main, cx| main.set_project_frame(Some(frame), cx));
    }

    /// The form that adds a project.
    pub fn add_project_form(&self) -> &Entity<AddProject> {
        &self.add_project
    }

    /// Opens the form that adds a project.
    pub fn add_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_panels(window, cx);
        let asks_machine = self
            .machines
            .read(cx)
            .machines()
            .is_some_and(|read| crate::machines::choices(read).len() > 1);
        let machine = self.front.clone();
        self.add_project
            .update(cx, |form, cx| form.open(asks_machine, machine, window, cx));
        self.read_folders(cx);
    }

    /// Opens the form that adds a project on `machine`, over the form it is asked from, which
    /// `then` gives it to.
    pub fn add_project_for(
        &mut self,
        machine: Option<String>,
        then: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reach_then(machine.clone(), window, cx, move |shell, window, cx| {
            shell.ensure_pages(machine.as_deref(), window, cx);
            shell
                .add_project
                .update(cx, |form, cx| form.open_for(machine, then, window, cx));
            shell.read_folders(cx);
        });
    }

    /// Opens the form that adds a project for a new session, over its dialog when it is open: the
    /// dialog then goes to that project, with what is written in it.
    pub fn add_project_for_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let machine = match self.composed(cx) {
            Some((machine, _)) => machine.clone(),
            None => self.front.clone(),
        };
        let there = machine.clone();
        let then: Then = Box::new(move |shell, name, window, cx| {
            shell.awaited = Some((there, name));
            shell.show_awaited(window, cx);
        });
        self.add_project_for(machine, then, window, cx);
    }

    /// A folder of another machine a message wrote (`crate::inline_paths`): that machine's folder
    /// picker (the form that adds a project, at its folder step) opens on it, listed by
    /// `project.folders` as any folder of that machine is.
    pub fn browse_folder_of(
        &mut self,
        machine: String,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_panels(window, cx);
        // A bot's conversation of this machine names a folder of one never shown yet: reached first.
        self.reach_then(
            Some(machine.clone()),
            window,
            cx,
            move |shell, window, cx| {
                shell.ensure_pages(Some(&machine), window, cx);
                shell.add_project.update(cx, |form, cx| {
                    form.open(false, Some(machine.clone()), window, cx)
                });
                shell.perform_on(
                    Some(&machine),
                    Command::ProjectFolders {
                        machine: Some(machine.clone()),
                        path: Some(path),
                    },
                );
            },
        );
    }

    /// The folders the machine of the form offers to add a project from: another machine's from
    /// its home, this one's beside its first project, the others being picked with the system's
    /// dialog.
    pub(super) fn read_folders(&mut self, cx: &mut Context<Self>) {
        let form = self.add_project.read(cx);
        if !form.is_open() {
            return;
        }
        let machine = form.machine().map(str::to_owned);
        let path = match machine {
            Some(_) => None,
            None => {
                let own = self.read.as_ref().unwrap_or(&self.snapshot);
                let first = own.projects.first().map(|project| project.folder.as_str());
                let beside = first.and_then(|folder| std::path::Path::new(folder).parent());
                let Some(beside) = beside else {
                    return;
                };
                Some(beside.display().to_string())
            }
        };
        self.perform_on(
            machine.as_deref(),
            Command::ProjectFolders {
                machine: machine.clone(),
                path,
            },
        );
    }

    /// The dialog that asks the values of a task's parameters before it runs.
    pub fn run_params(&self) -> &Entity<crate::run_params::RunParams> {
        &self.run_params
    }

    /// The dialog that renames a session.
    pub fn rename_form(&self) -> &Entity<RenameSession> {
        &self.rename
    }

    /// "Rename…" in a session's row or header: the dialog, its field holding the words its header
    /// and row show (#1661).
    pub fn rename_of(&mut self, row: &str, window: &mut Window, cx: &mut Context<Self>) {
        let found = self.snapshot.session(row).or(self.snapshot.elsewhere(row));
        let Some(title) = found.map(|s| self.header_of(s)) else {
            return;
        };
        // Renamed on the row's machine, under its id there, whichever machine's page is shown.
        let machine = self.machine_of(&Selection::Session(row.to_owned()), cx);
        self.ensure_pages(machine.as_deref(), window, cx);
        let (agent, asks) = (self.agent_of(row), self.actions_of(machine.as_deref()));
        self.rename
            .update(cx, |form, cx| form.open(&agent, &title, asks, window, cx));
    }

    /// The row of this machine's project `name` with no settings file, in the section of `machine`
    /// while the projects are shown by machine.
    pub fn unconfigured_project(
        &self,
        name: &str,
        machine: Option<&str>,
    ) -> Option<&Entity<ProjectNode>> {
        self.gone
            .get(&(name.to_owned(), machine.map(str::to_owned)))
    }

    /// Closes Settings or a project's settings: the page under the modal, of the machine it was
    /// of, is in front again as it was, never drawn anew.
    pub fn close_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.shows_modal(cx) {
            return;
        }
        crate::opening::forget_edit(cx);
        let (machine, selection) = self.behind.take().unwrap_or((self.front.clone(), None));
        self.bring(machine, window, cx);
        // A copy read for the modal (another machine's project's settings) ends with it, as when
        // another page is shown: only a project's page of the machine in front keeps its own.
        let of_a_project = matches!(selection, Some(Selection::Project(_)));
        let (front, composed) = (self.front.clone(), self.composed_on(cx));
        self.copies.retain(|machine, _| {
            let it = Some(machine.as_str());
            (of_a_project && front.as_deref() == it) || composed.as_deref() == it
        });
        self.selected = selection;
        let tab = self.settings.read(cx).tab();
        self.selected_on = Some((self.front.clone(), tab));
        self.main.update(cx, |main, cx| main.close_modal(cx));
        self.hold_shown_page(cx);
        self.highlight(cx);
        self.say_reading(cx);
        self.refresh_project(cx);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Opens the settings of the project of a row of the sidebar, on the machine its row opens
    /// the project on: a project of another machine has that machine's (Machines are one).
    pub fn open_project_settings_of_row(
        &mut self,
        row: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let machine = self.machine_of(&Selection::Project(row.to_owned()), cx);
        let name = self
            .name_on(row, machine.as_deref())
            .unwrap_or_else(|| row.to_owned());
        let selection = Selection::ProjectSettings(name);
        self.leave_panels(window, cx);
        if machine == self.front {
            self.select(selection, window, cx);
        } else {
            self.reach(machine, selection, window, cx);
        }
    }
}

/// How long a hold whose connection was lost waits before it is taken again.
const HOLD_AGAIN: std::time::Duration = std::time::Duration::from_secs(2);

impl Shell {
    /// The page shown, as the host of dialogs knows it.
    pub(super) fn place(&self) -> crate::modals::Place {
        (self.front.clone(), self.selected.clone())
    }

    /// Holds this machine's update back while a dialog is open (`dialogs`), lets go once none is;
    /// a hold whose daemon went away (restarted, or out of reach) is taken again.
    pub(super) fn hold_update(&mut self, open: bool) {
        if !open {
            self.update_hold = None;
            return;
        }
        let lost = self
            .update_hold
            .as_ref()
            .is_some_and(|(hold, taken)| !hold.is_held() && taken.elapsed() >= HOLD_AGAIN);
        if self.update_hold.is_none() || lost {
            self.update_hold = Some((
                crate::actions::hold_update(self.hold_connect.as_ref().unwrap_or(&self.local)),
                std::time::Instant::now(),
            ));
        }
    }
}
