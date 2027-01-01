//! The user's other machines: what each lists beside this one's, what is asked of them, where a
//! session, a project or a bot of theirs is reached.

use std::sync::Arc;

use gpui_design_system::Toast;
use gpui_kit::{App, AppContext as _, Context, Entity, Window};

use super::sessions::{STARTED_LISTED_WITHIN, Start};
use super::{Selection, Shell, now_ms};
use crate::actions::{Actions, Command, Reading};
use crate::link::{self, Seen};
use crate::machines::Machines;
use crate::machines_page::MachinesSection;
use crate::model::Snapshot;
use crate::session::{Follow, SessionPage};

impl Shell {
    /// What this machine's daemon said of the user's machines.
    pub(super) fn machines_news(
        &mut self,
        news: crate::machines::News,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let read = matches!(news, crate::machines::News::Read(_));
        self.machines
            .update(cx, |section, cx| section.news(news, window, cx));
        self.say_held(cx);
        self.say_build(cx);
        self.forget_gone_machines(window, cx);
        // A key a page could not read (a locked keyring) is read again at each news of the
        // machines, as the bells' is: its pages ask again (#1981).
        if self.key.is_none() && std::mem::take(&mut self.key_refused) {
            self.draw_pages_again(cx);
        }
        self.follow_bells(window, cx);
        if let Some(lists) = self.machines.read(cx).machines().map(|read| &read.lists) {
            // Listed by its machine, or never in a while: its row is the machine's, or none.
            let now = now_ms();
            self.started_there.retain(|(machine, started)| {
                now.saturating_sub(started.created_at) < STARTED_LISTED_WITHIN
                    && !lists.machines.iter().any(|(name, listed)| {
                        name == machine && listed.iter().any(|s| s.id == started.id)
                    })
            });
        }
        self.share_remote_agents(cx);
        // The sessions on other machines, or their state, may have changed: their rows follow.
        if read && let Some(last) = self.read.clone() {
            let merged = self.with_elsewhere(last, cx);
            if merged != self.snapshot {
                self.show(merged, window, cx);
                // A machine's look or state changed: its bots' marks in the switcher follow, and
                // what was not read of them while it was off is read once it is back.
                self.offer_bots(cx);
                self.read_bots(cx);
            }
        }
        // A machine that went off or came back is said by the composer's picker.
        self.share_composer_machines(cx);
    }

    /// What the pages read of the launches on other machines, less those the user is closing: a
    /// launch whose machine is off stays in the list until it is back, but leaves every row at once.
    pub(super) fn share_remote_agents(&self, cx: &mut Context<Self>) {
        let Some(read) = self.machines.read(cx).machines() else {
            return;
        };
        let mut launched = crate::model::remote_agents(read);
        launched.retain(|remote| !self.closing.contains(&remote.key));
        launched.extend(crate::model::launched_here(&self.snapshot, read));
        if cx
            .try_global::<crate::model::RemoteAgents>()
            .is_none_or(|now| now.0 != launched)
        {
            cx.set_global(crate::model::RemoteAgents(launched));
            cx.refresh_windows();
        }
    }

    /// Lets go of what the window holds of each machine no longer among the user's (#1271): its
    /// pages and their dialogs, its copy and its link, the kept page of its session.
    fn forget_gone_machines(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A read that failed lists no machine: none of them is gone for it.
        let Some(read) = self
            .machines
            .read(cx)
            .machines()
            .filter(|read| read.off.is_none())
        else {
            return;
        };
        let kept: Vec<String> = self
            .kept_pages
            .values()
            .filter_map(|page| page.read(cx).machine().map(str::to_owned))
            .collect();
        let mut gone: Vec<String> = self
            .sides
            .keys()
            .flatten()
            .chain(self.copies.keys())
            .chain(self.bells.keys())
            .chain(self.ended_there.keys())
            // All that is left of one removed while it was off.
            .chain(self.heard_there.keys())
            .chain(self.reaches.keys().flatten())
            .chain(self.front.iter())
            .chain(kept.iter())
            .filter(|machine| read.machine(machine).is_none())
            .cloned()
            .collect();
        gone.sort();
        gone.dedup();
        for machine in gone {
            // Its page shown: this machine's pages come in front, on its first project.
            if self.front.as_deref() == Some(machine.as_str()) {
                self.bring(None, window, cx);
                self.selected = None;
                self.session_page = None;
                self.under_page = None;
                self.project_settings = None;
                // The first of this machine's projects, never a page that says there is none.
                self.show_next(self.first_shown(), window, cx);
            }
            if let Some(pages) = self.sides.remove(&Some(machine.clone())) {
                let settings = pages.settings.read(cx);
                let owners = [
                    settings.vault().entity_id(),
                    settings.sign_in().entity_id(),
                    settings.accounts().entity_id(),
                    settings.connections().entity_id(),
                    settings.about().entity_id(),
                    settings.travelled_folder().entity_id(),
                    settings.workspaces_folder().entity_id(),
                    settings.title_rule().entity_id(),
                    settings.memory().entity_id(),
                ];
                self.shared
                    .modals
                    .update(cx, |modals, cx| modals.forget(&owners, cx));
            }
            self.copies.remove(&machine);
            let rang = self.bells.remove(&machine).is_some();
            // What the window heard there goes with the machine (#2143).
            self.heard_there.remove(&machine);
            if self.ended_there.remove(&machine).is_some() || rang {
                self.ring(cx);
            }
            self.unlisted.remove(&machine);
            if self.connection_request.read(cx).machine() == Some(machine.as_str()) {
                self.connection_request
                    .update(cx, |dialog, cx| dialog.forget(cx));
            }
            self.kept_pages
                .retain(|_, page| page.read(cx).machine() != Some(machine.as_str()));
            self.started_there.retain(|(of, _)| *of != machine);
            // What a page showed of it is let go: its link stops reaching for it.
            self.reaches.remove(&Some(machine.clone()));
            // Its bot's page goes from under a session of another machine.
            if (self.under_page.as_ref())
                .is_some_and(|page| page.read(cx).machine() == Some(machine.as_str()))
            {
                self.under_page = None;
            }
            let pages: Vec<_> = self
                .open_pages()
                .chain(self.kept_pages.values())
                .cloned()
                .collect();
            for page in pages {
                page.update(cx, |page, cx| page.forget_launches_of(&machine, cx));
            }
        }
    }

    /// `read`, this machine's, with the sessions this machine's agents started on others under
    /// their pilots and those of every other machine (`docs/remote.md`, "One list of every
    /// machine"): the list is this machine's, whichever machine a page shows.
    pub(super) fn with_elsewhere(&self, read: Snapshot, cx: &App) -> Snapshot {
        let mut merged = self.merged(read, cx);
        merged.gather_limits(&crate::limit_bar::clock_now());
        merged
    }

    fn merged(&self, mut read: Snapshot, cx: &App) -> Snapshot {
        // What the user just chose stays over what a read says until one begun since says it.
        for bot in &mut read.bots {
            if let Some(chosen) = self.work_chosen.get(&bot.id) {
                bot.show_work = chosen.shown();
            }
        }
        let Some(machines) = self.machines.read(cx).machines() else {
            return read;
        };
        let mut merged = match self.started_there.is_empty() {
            true => read.with_elsewhere(machines).with_lists(machines, None),
            false => {
                let mut machines = machines.clone();
                for (machine, started) in &self.started_there {
                    if let Some((_, listed)) = machines
                        .lists
                        .machines
                        .iter_mut()
                        .find(|(name, _)| name == machine)
                        && !listed.iter().any(|session| session.id == started.id)
                    {
                        listed.push(started.clone());
                    }
                }
                read.with_elsewhere(&machines).with_lists(&machines, None)
            }
        };
        merged
            .elsewhere
            .retain(|session| !self.closing.contains(&session.id));
        // What ended on another machine, as it answered: a row of "Ended" only, never one its
        // list or a launch here already has.
        let mut machines: Vec<&String> = self.ended_there.keys().collect();
        machines.sort();
        for machine in machines {
            for session in &self.ended_there[machine] {
                if merged.elsewhere(&session.id).is_none() {
                    merged.elsewhere.push(session.clone());
                }
            }
        }
        merged
    }

    /// Shows what was last read here merged with what other machines said, when that changed.
    pub(super) fn show_merged(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(last) = self.read.clone() {
            let merged = self.with_elsewhere(last, cx);
            if merged != self.snapshot {
                self.show(merged, window, cx);
            }
        }
    }

    /// The machines whose ended sessions are not listed, in one line of "Ended".
    pub(super) fn say_unlisted(&mut self, cx: &mut Context<Self>) {
        let said = (!self.unlisted.is_empty()).then(|| {
            self.unlisted
                .values()
                .cloned()
                .collect::<Vec<_>>()
                .join(" · ")
        });
        if let Some(group) = self.ended.clone()
            && group.read(cx).unlisted() != said.as_deref()
        {
            group.update(cx, |group, cx| group.set_unlisted(said, cx));
        }
    }

    /// Asks `machine` to mark notifications read, on its bell link's connection; the link reads
    /// its centre again on the event that follows.
    /// `ids` are those it marks, put in `marked_there` until it says they were not.
    pub(super) fn read_there(&mut self, machine: &str, reading: Reading, ids: Vec<u64>) {
        let Some(bell) = self.bells.get(machine) else {
            return;
        };
        let updates = link::Updates::from(self.sender.clone()).of(machine);
        link::read_there(bell.connect.clone(), reading.params(), ids.clone(), updates);
        self.marked_there
            .extend(ids.into_iter().map(|id| (machine.to_owned(), id)));
    }

    /// Opens the session `agent` of `machine`: its page is that machine's, read on its own
    /// connection, while the rest of the window stays as it is.
    pub fn open_elsewhere(
        &mut self,
        machine: String,
        agent: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = crate::model::elsewhere_id(&machine, &agent);
        self.open(Selection::Session(id), window, cx);
    }

    /// Opens the session `agent` of this machine.
    pub fn open_here(&mut self, agent: String, window: &mut Window, cx: &mut Context<Self>) {
        self.open(Selection::Session(agent), window, cx);
    }

    /// The Machines section of Settings.
    pub fn machines(&self) -> &Entity<MachinesSection> {
        &self.machines
    }

    /// Says to every page whether the machine in front takes changes now ([`crate::machines::Held`]),
    /// when that changed.
    pub(super) fn say_held(&mut self, cx: &mut Context<Self>) {
        if let Some(machines) = self.machines.read(cx).machines().cloned() {
            crate::machines::note_builds(&machines, cx);
        }
        let holding =
            crate::machines::holding(self.front.as_deref(), self.machines.read(cx).machines());
        let was = crate::machines::held(cx);
        if was != holding {
            // Back, its providers that could not be read while it was off are read now (#1784).
            let back = was.is_some_and(|was| was.offline)
                && !holding.as_ref().is_some_and(|holding| holding.offline);
            if back && self.providers_unread() {
                self.actions.send(Command::ReadProviders);
            }
            cx.set_global(crate::machines::Held(holding));
            cx.refresh_windows();
        }
    }

    /// The line over the pages of the machine in front when it runs another build than this one
    /// (`docs/remote.md`, "The version"): what this window reads of it may be missing or hidden.
    pub(super) fn say_build(&mut self, cx: &mut Context<Self>) {
        let said = self.front.as_deref().and_then(|front| {
            let read = self.machines.read(cx).machines()?;
            read.machine(front)?
                .build_line(read.this_version.as_deref()?)
        });
        self.main
            .update(cx, |main, cx| main.set_machine_build(said, cx));
    }

    /// The online machine among the homes of the row `row`, while this machine has no such
    /// project (#1439): a project of that name on a machine the row does not mark is another
    /// project, and is never reached from it.
    fn machine_of_project(&self, row: &str, cx: &App) -> Option<String> {
        let machines = self.machines.read(cx).machines()?;
        self.snapshot
            .projects
            .iter()
            .find(|project| project.name == row)?
            .homes
            .iter()
            .find(|home| !home.here && machines.machine(&home.machine).is_some_and(|m| m.online()))
            .map(|home| home.machine.clone())
    }

    /// The names of the machines the row `row` marks, in its order.
    fn homes_of(&self, row: &str) -> Vec<String> {
        self.snapshot
            .projects
            .iter()
            .find(|project| project.name == row)
            .map(|project| {
                project
                    .homes
                    .iter()
                    .map(|home| home.machine.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The name the machine `machine` (`None`: this one) has the project of the projects' row
    /// `row` by: the one the sidebar grouped in that row ([`crate::model::Project::name_on`]),
    /// `None` when the row does not mark that machine. A name no row bears (a project added a
    /// moment ago, not listed yet) is a project of this machine only.
    pub(super) fn name_on(&self, row: &str, machine: Option<&str>) -> Option<String> {
        match self.snapshot.projects.iter().find(|p| p.name == row) {
            Some(project) => project.name_on(machine).map(str::to_owned),
            None => machine.is_none().then(|| row.to_owned()),
        }
    }

    /// The projects' row of the project the machine `machine` (`None`: this one) has by `name`;
    /// `name` when no row is.
    pub(super) fn row_of(&self, machine: Option<&str>, name: &str) -> String {
        self.snapshot
            .projects
            .iter()
            .find(|project| project.name_on(machine) == Some(name))
            .map_or_else(|| name.to_owned(), |project| project.name.clone())
    }

    /// The machines the row of the project the machine in front has by `name` marks: those its
    /// switches offer (#1410).
    pub fn project_homes(&self, name: &str) -> Vec<crate::model::Home> {
        let row = self.row_of(self.front.as_deref(), name);
        self.snapshot
            .projects
            .iter()
            .find(|project| project.name == row)
            .map(|project| project.homes.clone())
            .unwrap_or_default()
    }

    /// Tells the composer of the open project's page the machines that have its project: it
    /// draws them from what it is told, reading neither the shell nor the machines (#2006).
    pub(super) fn share_composer_machines(&self, cx: &mut Context<Self>) {
        let Some(page) = self.main.read(cx).project_page() else {
            return;
        };
        let name = page.read(cx).name().to_owned();
        let Some(composer) = self.composer_of(&name).cloned() else {
            return;
        };
        let shown = crate::machines::shown_machine(cx);
        let homes = self.project_homes(&name);
        let choices = self
            .machines
            .read(cx)
            .machines()
            .map(|read| crate::machines::project_choices(read, &homes, shown.as_deref()))
            .unwrap_or_default();
        composer.update(cx, |composer, cx| composer.set_machines(choices, cx));
    }

    /// The machine of the page shown, when it is not this one.
    pub fn machine_shown(&self) -> Option<String> {
        self.front.clone()
    }

    /// Shows Settings of the machine `name` (`None`: this one), every request signed with the
    /// device key. One that is off, or needs an update, is said so and not shown.
    pub fn choose_machine(
        &mut self,
        name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The name that machine has the page's project by; `None` when the row does not mark it.
        let there = |project: &str| {
            let row = self.row_of(self.front.as_deref(), project);
            self.name_on(&row, name.as_deref())
        };
        let selection = match &self.selected {
            Some(Selection::Settings) | None => Selection::Settings,
            // A project's page or settings: that machine's of the same project, by its name
            // there. A machine the row does not mark shows its Settings: a project of the same
            // name there is another project (#1439).
            Some(Selection::Project(project)) => there(project)
                .map(Selection::Project)
                .unwrap_or(Selection::Settings),
            Some(Selection::ProjectSettings(project)) => there(project)
                .map(Selection::ProjectSettings)
                .unwrap_or(Selection::Settings),
            // Another page: that machine's page of it.
            Some(selected) => selected.clone(),
        };
        self.reach(name, selection, window, cx);
    }

    /// Shows the page of `project` of the machine `name` (`None`: this one): the composer's
    /// picker chose where the session starts, and that machine's page of the project is where it
    /// starts. One that is off is said so and not shown, as `choose_machine` does.
    pub fn choose_machine_for(
        &mut self,
        name: Option<String>,
        project: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The choice is the project's from now on: its page opens there, and asks no more.
        let this = self
            .machines
            .read(cx)
            .machines()
            .and_then(|read| read.this.clone());
        let row = self.row_of(self.front.as_deref(), project);
        if let Some(chosen) = name.clone().or(this) {
            self.starts.insert(row.clone(), chosen);
            self.sidebar_changed(cx);
        }
        let there = self
            .name_on(&row, name.as_deref())
            .unwrap_or_else(|| project.to_owned());
        self.reach(name, Selection::Project(there), window, cx);
    }

    /// Where a session of `project` starts (#1266): on this machine when it has the project and
    /// can run an agent; else on the one machine online that can; when several can and this one
    /// cannot, on the one the user chose for it, while it still can, else the start asks which.
    pub(super) fn start_on(&self, project: &str, cx: &App) -> Start {
        let own = self.read.as_ref().unwrap_or(&self.snapshot);
        let ours = |name: &str| own.projects.iter().any(|p| p.name == name);
        let Some(machines) = self.machines.read(cx).machines() else {
            return Start::On(None);
        };
        // Only the machines the row marks, each by the name the row holds of it (#1410).
        let here = self.name_on(project, None).is_some_and(|name| ours(&name));
        let can = |name: &str| {
            machines
                .machine(name)
                .is_some_and(|machine| machine.runs() && machine.online())
                && self.name_on(project, Some(name)).is_some()
        };
        if here && self.this_can_run(machines) {
            return Start::On(None);
        }
        let others: Vec<String> = machines
            .runners()
            .map(|machine| machine.name.clone())
            .filter(|name| can(name))
            .collect();
        match others.as_slice() {
            [] if here => Start::On(None),
            [] => match (self.machine_of_project(project, cx), self.homes_of(project)) {
                (Some(machine), _) => Start::On(Some(machine)),
                // A row that marks no machine is this one's alone.
                (None, homes) if homes.is_empty() => Start::On(None),
                (None, machines) => Start::Nowhere { machines },
            },
            [one] => Start::On(Some(one.clone())),
            // What the user answered when it was asked, while that machine still can.
            several => match self.starts.get(project) {
                Some(chosen) if several.contains(chosen) => Start::On(Some(chosen.clone())),
                Some(chosen) if here && Some(chosen) == machines.this.as_ref() => Start::On(None),
                _ => Start::Ask {
                    page: (!here).then(|| several[0].clone()),
                    machines: several.to_vec(),
                },
            },
        }
    }

    /// Whether this machine runs agents: its role lets it. Its providers are not looked at: the
    /// page that opens would change as they are read, and the composer says itself when none is
    /// ready.
    fn this_can_run(&self, machines: &crate::machines::Machines) -> bool {
        machines
            .this
            .as_deref()
            .and_then(|this| machines.members.iter().find(|member| member.name == this))
            .is_none_or(|member| member.role == "runner")
    }

    /// The machine of the page `selection` names: a session's row says it; a project is this
    /// machine's when it has one of that name; a project's settings are those of
    /// the page they were opened from, and Settings the machine chosen in it.
    pub(super) fn machine_of(&self, selection: &Selection, cx: &App) -> Option<String> {
        match selection {
            Selection::Bot(id) => self.snapshot.bot(id).and_then(|bot| bot.machine.clone()),
            Selection::Session(id) => self
                .snapshot
                .elsewhere(id)
                .and_then(|session| session.elsewhere.as_ref())
                .filter(|there| !there.here)
                .map(|there| there.machine.clone()),
            // The list has a group for a project another machine only has: this machine's own
            // read says whether it is this one's.
            Selection::Project(project) => match self.start_on(project, cx) {
                Start::On(machine) => machine,
                Start::Ask { page, .. } => page,
                // Nothing opens: `open` says so.
                Start::Nowhere { .. } => None,
            },
            Selection::ProjectSettings(_) | Selection::Settings => self.front.clone(),
            Selection::Services | Selection::WhatsNew => None,
        }
    }

    /// Shows `selection`, a page of `machine` (`None`: this one). Nothing switches: the machine's
    /// pages are brought in front, at once once its key was read, and the page reads what it
    /// shows on that machine's own connection. One that is off is said so and not shown.
    pub(super) fn reach(
        &mut self,
        machine: Option<String>,
        selection: Selection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let to = machine.clone();
        // A session of a machine that is off opens from its ghost (`docs/remote.md`, "Machines
        // are one"): its page says the machine is off, and what is sent waits for it.
        let off_too = matches!(selection, Selection::Session(_));
        self.reach_with(machine, off_too, window, cx, move |shell, window, cx| {
            // A modal of another machine: the page under it is the one shown now, of the machine
            // in front now. A reach refused never gets here, and records nothing.
            if shell.is_modal(&selection, cx) && !shell.shows_modal(cx) {
                shell.behind = Some((shell.front.clone(), shell.selected.clone()));
            }
            shell.bring(to, window, cx);
            shell.select(selection, window, cx);
        });
    }

    /// Runs `then` once `machine` (`None`: this one) can be asked: at once once its key was
    /// read, after the read otherwise. A choice still reading the key gives way to this one, and
    /// so does any page opened meanwhile ([`Shell::open`]). One that is off is said so, and
    /// `then` is not run.
    pub(super) fn reach_then(
        &mut self,
        machine: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    ) {
        self.reach_with(machine, false, window, cx, then);
    }

    /// [`Shell::reach_then`], that runs `then` for a machine that is off too when `off_too`.
    fn reach_with(
        &mut self,
        machine: Option<String>,
        off_too: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    ) {
        self.choosing = None;
        let Some(name) = machine else {
            then(self, window, cx);
            return;
        };
        let read: Option<Machines> = self.machines.read(cx).machines().cloned();
        let found = read.as_ref().and_then(|read| read.machine(&name)).cloned();
        if let Some(found) = found.filter(|found| !off_too && !found.online()) {
            let detail = found
                .reason
                .clone()
                .unwrap_or_else(|| format!("{} is {}", found.name, found.state_words()));
            gpui_design_system::toast(
                gpui_design_system::Toast::failure(format!("{name} cannot be shown"))
                    .detail(detail),
                cx,
            );
            return;
        }
        if self.key.is_some() {
            then(self, window, cx);
            return;
        }
        // Read once, off the UI thread: a locked keyring holds the read until it is unlocked.
        let remote = self.remote.clone();
        self.choosing = Some(cx.spawn_in(window, async move |this, cx| {
            let key = cx.background_spawn(async move { remote.key() }).await;
            this.update_in(cx, |shell, window, cx| match key {
                Ok(key) => {
                    shell.key_read(key, cx);
                    then(shell, window, cx);
                }
                Err(why) => gpui_design_system::toast(
                    gpui_design_system::Toast::failure(format!("{name} cannot be shown"))
                        .detail(why),
                    cx,
                ),
            })
            .ok();
        }));
    }

    /// The machine chosen in Add project: the project is added there, while the page behind
    /// stays, its own machine's (#1271). One that is off is said so and not chosen.
    pub fn choose_machine_to_add(
        &mut self,
        name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chosen = name.clone();
        self.reach_then(name, window, cx, move |shell, window, cx| {
            shell.ensure_pages(chosen.as_deref(), window, cx);
            shell
                .add_project
                .update(cx, |form, cx| form.set_machine(chosen, cx));
            shell.read_folders(cx);
        });
    }

    /// What the window heard of `machine` (its bell link's last event), made the first time.
    pub(super) fn heard_of(&mut self, machine: &str) -> Arc<Seen> {
        self.heard_there
            .entry(machine.to_owned())
            .or_default()
            .clone()
    }

    /// Shows in `page`, its launcher's page, a launch of `machine` (`None`: this one) that is
    /// not of the page's machine: it opens there as an agent of the page's own tree does, and is
    /// read and stopped on its machine through the same paths (#1537, `docs/remote.md`,
    /// "Machines are one").
    pub fn show_launch(
        &mut self,
        page: &Entity<SessionPage>,
        machine: Option<String>,
        launch: crate::session::Launch,
        cx: &mut Context<Self>,
    ) {
        let reach = self.reach_of(machine.clone());
        page.update(cx, |page, cx| page.show_launch(machine, launch, reach, cx));
    }

    /// The actions and the way to read `machine` (`None`: this one), made once: what a page reads
    /// and asks of a launch of that machine goes by them.
    pub fn reach_of(&mut self, machine: Option<String>) -> (Actions, Follow) {
        if let Some(reach) = self.reaches.get(&machine) {
            return reach.clone();
        }
        let reach = self.connections_to(machine.as_deref());
        // Another machine is reached signed with the device key, its ghost read beside it: one
        // made before the key is read reaches this machine alone, and is not kept.
        if machine.is_none() || self.key.is_some() {
            self.reaches.insert(machine, reach.clone());
        }
        reach
    }

    /// Whether `machine` (`None`: this one) can be reached now: another machine once the device
    /// key is read. Until then the key is read, off the UI thread, and the pages kept are drawn
    /// again once it is, so that they make their links then (#1974): with every other machine
    /// off, nothing else reads it. A key that cannot be read is not read again here, which would
    /// draw the pages again and again, until the next news of the machines.
    pub(crate) fn can_reach(&mut self, machine: Option<&str>, cx: &mut Context<Self>) -> bool {
        if machine.is_none() || self.key.is_some() {
            return true;
        }
        if self.key_reading.is_none() && !self.key_refused {
            let remote = self.remote.clone();
            self.key_reading = Some(cx.spawn(async move |this, cx| {
                let key = cx.background_spawn(async move { remote.key() }).await;
                this.update(cx, |shell, cx| {
                    shell.key_reading = None;
                    match key {
                        Ok(key) => shell.key_read(key, cx),
                        Err(_) => shell.key_refused = true,
                    }
                })
                .ok();
            }));
        }
        false
    }

    /// Keeps the device key, whichever read it, and draws the pages kept again: one that waited
    /// for it makes its links then (#1981).
    pub(super) fn key_read(&mut self, key: flottille_link::DeviceKey, cx: &mut Context<Self>) {
        self.key.get_or_insert(Arc::new(key));
        self.key_refused = false;
        self.draw_pages_again(cx);
    }

    /// The machine (`None`: this one) and the id there of the session of the row `row`.
    pub fn launch_of_row(&self, row: &str) -> Option<(Option<String>, String)> {
        if self.snapshot.session(row).is_some() {
            return Some((None, row.to_owned()));
        }
        let there = self.snapshot.elsewhere(row)?.elsewhere.as_ref()?;
        let machine = (!there.here).then(|| there.machine.clone());
        Some((machine, there.agent.clone()))
    }
}

/// The toast of a value of all machines the hub did not keep. One it does not keep at all (a hub
/// of before it) stayed on this machine, as a save online says it: the value shared, or this
/// machine's own when it changed since.
pub(super) fn share_refused_toast(
    name: &str,
    why: &str,
    answered: bool,
    kept_here: Option<&str>,
) -> Toast {
    match kept_here {
        Some("own") => {
            Toast::failure(format!("{name} was not shared with all machines")).detail(format!(
                "{} This machine's own {name}, changed since, stays.",
                crate::all_settings::hub_lacks(name)
            ))
        }
        Some(_) => Toast::failure("Saved on this machine only")
            .detail(crate::all_settings::hub_lacks(name)),
        None => Toast::failure(format!("{name} was not shared with all machines"))
            .detail(share_refused_detail(why, answered)),
    }
}

/// What the toast of a value of all machines the hub kept not says: one it did not answer for is
/// likely kept at the next session, one it refused is not until what it said is fixed.
fn share_refused_detail(why: &str, answered: bool) -> String {
    if answered {
        format!(
            "The hub refused it: {why}. It stays on this machine: once that is fixed, change it \
             again to share it."
        )
    } else {
        format!(
            "The hub did not keep it ({why}). It stays on this machine, sent again at the next \
             session to the hub."
        )
    }
}

#[cfg(test)]
mod share_refused_tests {
    use super::{share_refused_detail, share_refused_toast};

    #[test]
    fn a_value_the_hub_does_not_keep_says_which_value_stays_here() {
        let shared = share_refused_toast("rules", "the hub does not keep it", true, Some("shared"));
        assert!(
            shared.title().ends_with(" on this machine only"),
            "{}",
            shared.title()
        );
        assert_eq!(
            shared.second_line(),
            Some("The hub does not keep rules yet: update the hub to share it.")
        );
        let own = share_refused_toast("rules", "the hub does not keep it", true, Some("own"));
        assert_eq!(own.title(), "rules was not shared with all machines");
        let detail = own.second_line().unwrap_or_default();
        assert!(detail.contains("update the hub to share it"), "{detail}");
        assert!(
            detail.contains("own rules, changed since, stays"),
            "{detail}"
        );
        let refused = share_refused_toast("rules", "the hub cannot write", true, None);
        assert_eq!(refused.title(), "rules was not shared with all machines");
    }

    #[test]
    fn a_refusal_says_what_to_do_and_a_hub_that_did_not_answer_says_it_is_sent_again() {
        let refused = share_refused_detail("the hub cannot write", true);
        assert!(refused.contains("change it again"), "{refused}");
        assert!(!refused.contains("sent again"), "{refused}");
        let silent = share_refused_detail("the hub did not answer in time", false);
        assert!(
            silent.contains("sent again at the next session"),
            "{silent}"
        );
    }
}
