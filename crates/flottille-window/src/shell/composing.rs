//! What the dialog that starts a session (`new_session.rs`) is on: the composer of a project on a
//! machine, made the first time, told what there is to start in, and kept with what is written in
//! it. Nothing moves behind the dialog, but the page of the very project whose machine is changed
//! in it.

use gpui_kit::{App, Context, Entity, Window};

use super::sessions::Start;
use super::{Selection, Shell};
use crate::actions::Command;
use crate::composer::{Choice, Composer, PlaceChoice, ProjectChoice};
use crate::machines::{holding, project_choices, said_or};
use crate::model::{Preparation, Project};
use crate::new_session::{NewSession, On};
use crate::project::home_relative;
use crate::sentences::{say, say_count};

/// Where the dialog goes, and how.
struct Goes {
    on: On,
    /// The place in the project, when one is asked.
    place: Option<Choice>,
    /// What is written in it goes there too.
    carries: bool,
    /// The page behind is the project's: it becomes the one of its machine.
    follows: bool,
}

impl Goes {
    fn to(on: On) -> Self {
        Self {
            on,
            place: None,
            carries: false,
            follows: false,
        }
    }
}

impl Shell {
    /// The dialog that starts a session.
    pub fn new_session_form(&self) -> &Entity<NewSession> {
        &self.new_session
    }

    /// "New session": the dialog, where something written in it waits, else on the project of the
    /// page shown, else on the first one.
    pub fn new_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_panels(window, cx);
        if let Some(on) = self.left_written(cx) {
            return self.compose(Goes::to(on), window, cx);
        }
        let front = self.front.as_deref();
        let row = match &self.selected {
            Some(Selection::Project(name) | Selection::ProjectSettings(name)) => {
                Some(self.row_of(front, name))
            }
            Some(Selection::Session(id)) => {
                let found = self.snapshot.session(id).or(self.snapshot.elsewhere(id));
                found.map(|session| session.project.clone())
            }
            // A bot has no project: the first shown is the dialog's.
            Some(
                Selection::Bot(_)
                | Selection::BotSessions(_)
                | Selection::Settings
                | Selection::Services
                | Selection::WhatsNew,
            )
            | None => None,
        }
        // A hidden project's page can be open (a notification opens it), and no session starts
        // there; nor in one that is gone, its page still there.
        .filter(|row| {
            let mut listed = self.snapshot.projects.iter();
            listed.any(|known| known.name == *row) && !self.is_hidden(row)
        })
        .or_else(|| self.first_shown());
        if let Some(row) = row {
            self.compose_row(&row, false, window, cx);
        } else if self.read.is_some() {
            // There is none to start it in: one is made on the way.
            self.add_project_for_session(window, cx);
        }
    }

    /// "New session" of the page of `project`, on the machine the page is of.
    pub fn new_session_in(&mut self, project: &str, window: &mut Window, cx: &mut Context<Self>) {
        let on = (self.front.clone(), project.to_owned());
        self.compose(Goes::to(on), window, cx);
    }

    /// A place's "New session here": the dialog, set to start there.
    pub fn compose_in(
        &mut self,
        project: &str,
        place: Choice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let on = (self.front.clone(), project.to_owned());
        let goes = Goes {
            place: Some(place),
            ..Goes::to(on)
        };
        self.compose(goes, window, cx);
    }

    /// The dialog opens again on the project `project` of `machine`, whose composer kept the
    /// message of a start that was refused.
    pub(crate) fn compose_again(
        &mut self,
        machine: Option<String>,
        project: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.compose(Goes::to((machine, project)), window, cx);
    }

    /// Another project chosen in the dialog, by its row in the list at the left: on the machine the
    /// dialog is on when it has it, and with what is written.
    pub fn compose_project(&mut self, row: &str, window: &mut Window, cx: &mut Context<Self>) {
        let machine = self.composed(cx).map(|(machine, _)| machine.clone());
        let there = machine.and_then(|machine| {
            let name = self.name_on(row, machine.as_deref())?;
            Some((machine, name))
        });
        match there {
            Some(on) => {
                let goes = Goes {
                    carries: true,
                    ..Goes::to(on)
                };
                self.compose(goes, window, cx);
            }
            None => self.compose_row(row, true, window, cx),
        }
    }

    /// Another machine chosen in the dialog for `project`: what is written goes with it. The page
    /// of that project, when it is the one behind, becomes that machine's.
    pub fn choose_machine_for(
        &mut self,
        name: Option<String>,
        project: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = self.composed(cx).and_then(|(machine, _)| machine.clone());
        let row = self.row_of(now.as_deref(), project);
        // The choice is the project's from now on: it starts there, and asks no more.
        let read = self.machines.read(cx).machines();
        let this = read.and_then(|read| read.this.clone());
        if let Some(chosen) = name.clone().or(this) {
            self.starts.insert(row.clone(), chosen);
            self.sidebar_changed(cx);
        }
        let there = self
            .name_on(&row, name.as_deref())
            .unwrap_or_else(|| project.to_owned());
        // Asked with no dialog open, it is the page alone.
        if self.composed(cx).is_none() {
            return self.reach(name, Selection::Project(there), window, cx);
        }
        let behind = Selection::Project(project.to_owned());
        let goes = Goes {
            carries: true,
            follows: now == self.front && self.selected.as_ref() == Some(&behind),
            ..Goes::to((name, there))
        };
        self.compose(goes, window, cx);
    }

    /// The dialog on the project of the row `row`, on the machine that starts it.
    fn compose_row(
        &mut self,
        row: &str,
        carries: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let machine = match self.start_on(row, cx) {
            Start::Nowhere { machines } => return self.say_nowhere(row, &machines, cx),
            Start::On(machine) | Start::Ask { page: machine, .. } => machine,
        };
        let name = self.name_on(row, machine.as_deref());
        let on = (machine, name.unwrap_or_else(|| row.to_owned()));
        let goes = Goes {
            carries,
            ..Goes::to(on)
        };
        self.compose(goes, window, cx);
    }

    /// The project a new session was made for is there: the dialog goes to it, with what was
    /// written before.
    pub(super) fn show_awaited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((machine, name)) = self.awaited.clone() else {
            return;
        };
        let own = self.read.as_ref().unwrap_or(&self.snapshot);
        // This machine's waits to be listed; another's is known by what is read for the dialog.
        if machine.is_none() && !own.projects.iter().any(|project| project.name == name) {
            return;
        }
        self.awaited = None;
        let goes = Goes {
            carries: self.new_session.read(cx).is_open(),
            ..Goes::to((machine, name))
        };
        self.compose(goes, window, cx);
    }

    /// Shows the dialog where it `goes`, once that machine can be asked. The machine in front is
    /// there already, even off: the dialog says it, and another is chosen in it.
    fn compose(&mut self, goes: Goes, window: &mut Window, cx: &mut Context<Self>) {
        let from = self.new_session.read(cx).composer().cloned();
        if goes.carries && from.is_some_and(|from| from.read(cx).is_scaling()) {
            let wait = gpui_design_system::Toast::failure(say!("new_session.scaling"));
            return gpui_design_system::toast(wait, cx);
        }
        let machine = goes.on.0.clone();
        if machine == self.front {
            return self.compose_now(goes, window, cx);
        }
        self.reach_then(machine, window, cx, move |shell, window, cx| {
            shell.compose_now(goes, window, cx)
        });
    }

    fn compose_now(&mut self, goes: Goes, window: &mut Window, cx: &mut Context<Self>) {
        let Goes {
            on: (machine, project),
            place,
            carries,
            follows,
        } = goes;
        if follows {
            self.bring(machine.clone(), window, cx);
            self.select(Selection::Project(project.clone()), window, cx);
        }
        self.ensure_pages(machine.as_deref(), window, cx);
        let in_front = machine == self.front;
        let mut made = None;
        self.on_pages(machine.clone(), cx, |shell, cx| {
            made = Some(shell.forms_of(&project, window, cx));
            if let Some(machine) = &machine {
                shell.copy_of(machine);
                if !shell.providers.known {
                    shell.actions.send(Command::ReadProviders);
                }
            }
            // What the form of a workspace proposes as each base: its page reads it otherwise.
            if in_front {
                shell.actions.send(Command::Repositories {
                    project: project.clone(),
                    method: "project.repositories",
                    params: serde_json::json!({"name": project}),
                    serial: 0,
                });
            }
        });
        let Some(forms) = made else {
            return;
        };
        let composer = forms.0.clone();
        let (from, open) = {
            let form = self.new_session.read(cx);
            (form.composer().cloned(), form.is_open())
        };
        let other = from.as_ref() != Some(&composer);
        if other || !open {
            // A mode chosen for one session never reaches the next.
            composer.update(cx, |composer, cx| composer.reset_mode(cx));
        }
        if let Some(from) = from.filter(|from| carries && other && !from.read(cx).is_sending()) {
            Composer::hand_over(&from, &composer, window, cx);
        }
        self.new_session
            .update(cx, |form, cx| form.show((machine, project), forms, cx));
        composer.update(cx, |composer, cx| {
            if let Some(place) = place {
                composer.choose(place, window, cx);
            }
            composer.focus_end(window, cx);
        });
        self.feed_new_session(cx);
    }

    /// The project the dialog is on, while it is open.
    pub(super) fn composed<'a>(&self, cx: &'a App) -> Option<&'a On> {
        let form = self.new_session.read(cx);
        form.on().filter(|_| form.is_open())
    }

    /// Whether what is read of `machine` is read for the dialog.
    pub(super) fn composed_on(&self, cx: &App) -> Option<String> {
        self.composed(cx).and_then(|(machine, _)| machine.clone())
    }

    /// Where the dialog was closed on something not asked yet, while that project is still there.
    fn left_written(&self, cx: &App) -> Option<On> {
        let form = self.new_session.read(cx);
        let (machine, project) = form.on()?;
        let written = form.composer()?.read(cx).holds_a_draft();
        let row = self.row_of(machine.as_deref(), project);
        let listed = self.snapshot.projects.iter().any(|known| known.name == row);
        (written && listed && !self.is_hidden(&row)).then(|| (machine.clone(), project.clone()))
    }

    /// Tells the dialog what there is now: its project's, and the projects it may go to. One whose
    /// project is gone is left for the first there is.
    pub(super) fn feed_new_session(&self, cx: &mut Context<Self>) {
        let Some((machine, project)) = self.composed(cx).cloned() else {
            return;
        };
        self.feed_composer(machine.as_deref(), &project, cx);
        let here = self.row_of(machine.as_deref(), &project);
        let projects = self.snapshot.projects.iter();
        let choices = projects
            .filter(|known| known.name == here || !self.is_hidden(&known.name))
            .map(|known| ProjectChoice {
                row: known.name.clone(),
                title: known.title().to_owned(),
                said: where_it_is(known),
                chosen: known.name == here,
            })
            .collect();
        if let Some(composer) = self.new_session.read(cx).composer().cloned() {
            composer.update(cx, |composer, cx| composer.set_projects(choices, cx));
        }
    }

    /// The dialog's project is gone from this machine: what is written goes to the first there is,
    /// or the dialog closes.
    pub(super) fn leave_a_project_gone(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let gone = self.composed(cx).is_some_and(|(machine, project)| {
            let listed = |known: &Project| known.name_on(None) == Some(project.as_str());
            machine.is_none()
                && self.awaited.is_none()
                && !self.snapshot.projects.iter().any(listed)
        });
        if !gone {
            return;
        }
        match self.first_shown() {
            Some(row) => self.compose_row(&row, true, window, cx),
            None => self.new_session.update(cx, |form, cx| form.close(cx)),
        }
    }

    /// Tells the composer of `project` on `machine`, and the form that makes its workspaces, what
    /// was read there: its places, what it starts on, the machines that have it.
    pub(super) fn feed_composer(
        &self,
        machine: Option<&str>,
        project: &str,
        cx: &mut Context<Self>,
    ) {
        let Some((composer, form)) = self.forms_on(machine, project) else {
            return;
        };
        let read = self.read_of(machine);
        let row = self.row_of(machine, project);
        let known = read.projects.iter().find(|known| known.name == project);
        let asking = match self.start_on(&row, cx) {
            Start::Ask { machines, .. } => Some(say!(
                "new_session.which_machine",
                machines = said_or(&machines)
            )),
            Start::On(_) | Start::Nowhere { .. } => None,
        };
        let rows = self.snapshot.projects.iter();
        let homes = rows
            .filter(|known| known.name == row)
            .flat_map(|known| known.homes.clone())
            .collect::<Vec<_>>();
        let machines = self.machines.read(cx).machines();
        let choices = machines
            .map(|read| project_choices(read, &homes, machine))
            .unwrap_or_default();
        let held = holding(machine, machines);
        let places = known.map(|_| {
            let workspaces = read.workspaces.iter().filter(|w| w.project == project);
            let mut places: Vec<PlaceChoice> = workspaces
                .map(|workspace| PlaceChoice {
                    workspace: Some(workspace.name.clone()),
                    ready: workspace.preparation == Preparation::Ready,
                })
                .collect();
            places.sort_by(|a, b| a.workspace.cmp(&b.workspace));
            places.insert(
                0,
                PlaceChoice {
                    workspace: None,
                    ready: true,
                },
            );
            places
        });
        let default = known.map_or((None, None), |known| {
            (known.provider.as_deref(), known.model.as_deref())
        });
        let (providers, last) = (self.providers_on(machine), self.last_pick.as_ref());
        composer.update(cx, |composer, cx| {
            composer.set_asking(asking, cx);
            composer.set_held(held, cx);
            composer.set_machines(choices, cx);
            if let Some(places) = places {
                composer.set_places(places, cx);
            }
            composer.set_providers(providers, default, last, cx);
        });
        if let Some(known) = known {
            form.update(cx, |form, cx| {
                let set = known.default_repositories.clone();
                form.set_repositories(known.repositories.clone(), set, cx);
                form.set_setup(&known.setup, cx);
            });
        }
    }
}

/// What the line of a project says under its name: its folder and what it holds, or the machines
/// that have it when this one does not.
fn where_it_is(project: &Project) -> String {
    if project.folder.is_empty() {
        let machines: Vec<&str> = (project.homes.iter())
            .map(|home| home.machine.as_str())
            .collect();
        return say!("new_session.there", machines = machines.join(", "));
    }
    say_count!(
        "new_session.holds",
        project.repositories.len() as u64,
        folder = home_relative(&project.folder)
    )
}
