//! A project's page: it shows and runs, it configures nothing (that is its Settings). Its header
//! (the name and folder, a read-only chip per repository with the branch it is on, which opens its
//! row in the settings, Settings and New workspace), the button that starts a session, then its
//! tabs: **Work**, one column of the project's places (`main` first, then the workspaces from the
//! newest), each with its sessions and the task runs going on there, the ended runs folded at the
//! bottom; **Pull requests**, **Tickets**, and **Progress** for a project that declares a tracker:
//! its milestones and their tickets (`progress.rs`). Each place is its own view: a session changing
//! redraws its block alone.

mod ended;
mod machine;
pub mod piece;
mod place;
pub mod work;

pub use ended::EndedRuns;
pub use machine::{MachineBlock, MachineSessions};
pub use place::{PlaceBlock, block_id, session_end_id, session_menu_id, session_row_id};

/// The block of the sessions of the machine `machine` on a shared project's page.
pub fn machine_block_id(machine: &str) -> ElementId {
    ElementId::Name(format!("machine-block-{machine}").into())
}

/// The time ago of the row of the session `id` of another machine.
pub fn machine_session_ago_id(id: &str) -> ElementId {
    ElementId::Name(format!("machine-session-ago-{id}").into())
}

/// The machine's icon on the row of the session `id` of another machine.
pub fn machine_session_mark_id(id: &str) -> ElementId {
    ElementId::Name(format!("machine-session-mark-{id}").into())
}

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_design_system::color::mix;
use gpui_design_system::motion::{Motion, PANEL};
use gpui_design_system::toast::uncovered;
use gpui_design_system::{
    Button, Chip, Field, Icon, PageHeader, Tabs, Toast, changing, enter, fade, follow_theme, icon,
    palette, presence, selectable, space, toast,
};
use gpui_kit::base::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, Focusable as _,
    InteractiveElement, IntoElement, ParentElement, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TestSupportExt as _, Window, div, point, px,
};

use crate::a11y::Told as _;
use crate::actions::{Command, Details, RepositoryStatus};
use crate::design::{self, Scale as _, radius};
use crate::items::{Kind, ProjectItems};
use crate::model::{Place, Preparation};
use crate::opening::{For, Opened, forget_edit};
use crate::progress::ProgressPage;
use crate::project_settings::Reveal;
use crate::repositories::ProjectRepositories;
use crate::routines::RoutinesTab;
use crate::runs::{CommandRow, arrange};
use crate::sentences::say;
use crate::shell::Selection;
use crate::tasks::{ProjectTasks, TaskInfo};

/// A session as its place lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionLine {
    pub id: String,
    pub title: String,
    pub agents: usize,
    pub mark: Option<crate::state::AgentState>,
    pub active_at: u64,
    /// The state its row in the tree reads: one state, held once.
    pub status: Entity<crate::state::Status>,
    /// The sessions it leads, each with its place.
    pub leads: Vec<(String, Place)>,
    /// The session that leads it, and its title.
    pub pilot: Option<(String, String)>,
    /// What it asks the user, while it waits for them: the question or the request.
    pub question: Option<String>,
}

/// What a place's block shows.
#[derive(Clone, Debug, PartialEq)]
pub struct PlaceData {
    pub place: Place,
    /// `from develop`; `main` has none, its name says what it is.
    pub meta: Option<String>,
    /// Its folder, which "Open in editor" opens.
    pub folder: String,
    /// `Ready` for `main`.
    pub preparation: Preparation,
    /// Each step of its preparation; none for `main`.
    pub steps: Vec<crate::model::SetupLine>,
    /// How long it took to be ready, from the request; none before, and for `main`.
    pub total_ms: Option<u64>,
    pub made: Vec<crate::model::SetupLine>,
    pub sessions: Vec<SessionLine>,
    /// Its teardown steps, which its removal's confirmation offers; none for `main`.
    pub teardown: Vec<crate::teardown::TeardownBox>,
    /// Its removal waits for its disk, which is not mounted.
    pub waits_for_disk: bool,
}

/// What the page shows of its project, as the shell's read gives it: the places in the order
/// Work lists them, `main` first, then the workspaces from the newest.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectData {
    pub name: String,
    pub folder: String,
    pub repositories: Vec<String>,
    pub places: Vec<PlaceData>,
    /// It declares a tracker: its Progress tab shows.
    pub tracked: bool,
    /// Its row in the list at the left, whose picture it has.
    pub row: String,
    /// Its sessions on the other machines that have it, one block a machine, this machine first
    /// when another machine's page of it is shown (#1266).
    pub machines: Vec<MachineSessions>,
}

/// A repository's name on the page: the project's own name for the folder itself. Never what an
/// element's id is made of, which is the path: a repository may bear the project's name.
pub fn repository_label(project: &str, path: &str) -> String {
    match path {
        "." => project.to_owned(),
        path => path.to_owned(),
    }
}

/// Whether the project's folder is its only repository: then the repositories are not "one among
/// several", and the screens that name the one a thing happens in have nothing to name.
pub fn only_at_root(repositories: &[String]) -> bool {
    matches!(repositories, [only] if only == ".")
}

/// A folder as the page shows it: under the home folder, from `~`.
pub(crate) fn home_relative(folder: &str) -> String {
    match std::env::var("HOME") {
        Ok(home) if !home.is_empty() && folder.starts_with(&format!("{home}/")) => {
            format!("~{}", &folder[home.len()..])
        }
        _ => folder.to_owned(),
    }
}

/// The tab of the page shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageTab {
    Work,
    /// One of the lists: which one is the items' own.
    Lists,
    /// The milestones of the tracker and their tickets.
    Progress,
    /// The project's routines, their pages and results.
    Routines,
    /// The memory of its work, while it is on in the project.
    Memory,
    /// What was done in it between two days.
    Done,
}

/// What the tabs say of the lists, kept so that the page is drawn again only when it changes.
#[derive(Clone, Debug, Default, PartialEq)]
struct ListsSaid {
    counts: [usize; 2],
    chosen: Option<Kind>,
    /// The results of its routines not opened yet: the Routines tab's count.
    unread: usize,
    /// Whether the memory is on in the project, once read: its tab shows while it is.
    memory: Option<bool>,
}

pub struct ProjectPage {
    shell: crate::commands::ShellOf,
    name: String,
    folder: String,
    repositories: Vec<String>,
    branches: Vec<(String, Option<String>)>,
    blocks: Vec<Entity<PlaceBlock>>,
    /// Where each block was last drawn, and whether it asks something: kept here as `places` is.
    sights: Vec<(crate::sight::Placed, Rc<Cell<bool>>)>,
    /// The place of each block, kept here: reading a block while drawing the page would draw the
    /// page again each time the block changes.
    places: Vec<Place>,
    /// The blocks as drawn: one that comes unfolds, one that goes folds away.
    place_rows: gpui_design_system::Listing<Place>,
    /// The blocks of its other machines' sessions, and their machines as drawn.
    machine_blocks: HashMap<String, Entity<MachineBlock>>,
    machines: Vec<String>,
    machine_rows: gpui_design_system::Listing<String>,
    new_workspace: Entity<NewWorkspace>,
    /// The dialog that starts a session draws the form, over itself.
    workspace_elsewhere: bool,
    /// Its tasks and runs, and the run drawer.
    tasks: Entity<ProjectTasks>,
    ended: Entity<EndedRuns>,
    /// Its repositories as the daemon lists them, read for the new-workspace form's rules; they
    /// are listed and changed in the settings.
    repositories_section: Entity<ProjectRepositories>,
    /// Its pull requests and tickets.
    items: Entity<ProjectItems>,
    /// Its routines: read when the page opens, for the count on the tab.
    routines: Entity<RoutinesTab>,
    /// Its memory: whether it is on is read when the page opens, for its tab.
    memory: Entity<crate::memory::MemoryTab>,
    /// What was done in it, read when its tab is first shown.
    done: Entity<crate::done::DoneTab>,
    /// Its work, which takes the place of the header, the tabs and the Work tab where the page is its
    /// work ([`work::as_page`]).
    work: Option<Entity<work::WorkPage>>,
    /// Whether the project declares a tracker: its Progress tab shows.
    tracked: bool,
    /// What the Progress tab shows, read when the tab is chosen and dropped when it is left.
    progress: Option<Entity<ProgressPage>>,
    tab: PageTab,
    /// A tab was chosen since the page opened: its content enters at once, not after the
    /// page's own entrance.
    switched: bool,
    lists: ListsSaid,
    narrow: bool,
    /// The page's scroll, which a "leads" link moves to a place, smoothly.
    scroll: ScrollHandle,
    scrolling: Option<Motion>,
    _subscriptions: Vec<Subscription>,
    /// How many times it was drawn: the tests count them.
    renders: usize,
}

impl ProjectPage {
    pub fn new(
        shell: crate::commands::ShellOf,
        name: String,
        new_workspace: Entity<NewWorkspace>,
        cx: &mut Context<Self>,
    ) -> Self {
        let tasks = {
            let (shell, project) = (shell.clone(), name.clone());
            cx.new(|cx| ProjectTasks::new(shell, project, cx))
        };
        // Asked once the shell, which is making this page, is no longer being updated.
        let reading = tasks.clone();
        cx.defer(move |cx| reading.update(cx, |tasks, cx| tasks.read(cx)));
        let repositories_section = {
            let (shell, project) = (shell.clone(), name.clone());
            cx.new(|_| ProjectRepositories::new(shell, project))
        };
        let reading = repositories_section.clone();
        cx.defer(move |cx| reading.update(cx, |section, cx| section.read(cx)));
        let items = {
            let (shell, project) = (shell.clone(), name.clone());
            cx.new(|_| ProjectItems::new(shell, project))
        };
        let reading = items.clone();
        cx.defer(move |cx| reading.update(cx, |items, cx| items.read(cx)));
        let routines = {
            let (shell, project) = (shell.clone(), name.clone());
            cx.new(|cx| RoutinesTab::new(shell, project, cx))
        };
        let reading = routines.clone();
        cx.defer(move |cx| reading.update(cx, |routines, cx| routines.read(cx)));
        let memory = {
            let (shell, project) = (shell.clone(), name.clone());
            cx.new(|cx| crate::memory::MemoryTab::new(shell, project, cx))
        };
        let reading = memory.clone();
        cx.defer(move |cx| reading.update(cx, |memory, cx| memory.read_settings(cx)));
        let done = {
            let of = crate::done::Of::Project(name.clone());
            let shell = shell.clone();
            cx.new(|cx| crate::done::DoneTab::new(shell, of, cx))
        };
        let ended = {
            let tasks = tasks.downgrade();
            cx.new(|cx| EndedRuns::new(tasks, cx))
        };
        let work = work::as_page(cx).then(|| {
            let (shell, project, page) = (shell.clone(), name.clone(), cx.entity().downgrade());
            cx.new(|cx| work::WorkPage::new(shell, page, project, cx))
        });
        let subscriptions = vec![
            cx.observe(&tasks, |page, _, cx| page.runs_moved(cx)),
            // Drawn again only as the form goes to the dialog of a new session or comes back.
            cx.observe(&new_workspace, |page, form, cx| {
                let elsewhere = form.read(cx).is_in_a_dialog();
                if page.workspace_elsewhere != elsewhere {
                    page.workspace_elsewhere = elsewhere;
                    cx.notify();
                }
            }),
            cx.observe(&items, |page, _, cx| page.lists_moved(cx)),
            cx.observe(&routines, |page, routines, cx| {
                page.lists_moved(cx);
                if let Some(work) = page.work.clone() {
                    let listed = routines.read(cx).routines().to_vec();
                    work.update(cx, |work, cx| work.set_routines(&listed, cx));
                }
            }),
            cx.observe(&memory, |page, _, cx| page.lists_moved(cx)),
        ];
        Self {
            shell,
            name,
            folder: String::new(),
            repositories: Vec::new(),
            branches: Vec::new(),
            blocks: Vec::new(),
            sights: Vec::new(),
            places: Vec::new(),
            place_rows: gpui_design_system::Listing::default(),
            machine_blocks: HashMap::new(),
            machines: Vec::new(),
            machine_rows: gpui_design_system::Listing::default(),
            workspace_elsewhere: new_workspace.read(cx).is_in_a_dialog(),
            new_workspace,
            tasks,
            ended,
            repositories_section,
            items,
            routines,
            memory,
            done,
            work,
            tracked: false,
            progress: None,
            tab: PageTab::Work,
            switched: false,
            lists: ListsSaid::default(),
            narrow: false,
            scroll: ScrollHandle::new(),
            scrolling: None,
            _subscriptions: subscriptions,
            renders: 0,
        }
    }

    /// The machine the page is of (`None`: this one).
    pub fn machine(&self) -> Option<&str> {
        self.shell.machine()
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn tasks(&self) -> &Entity<ProjectTasks> {
        &self.tasks
    }

    pub fn repositories(&self) -> &Entity<ProjectRepositories> {
        &self.repositories_section
    }

    pub fn items(&self) -> &Entity<ProjectItems> {
        &self.items
    }

    /// Its routines.
    pub fn routines(&self) -> &Entity<RoutinesTab> {
        &self.routines
    }

    /// Its memory.
    pub fn memory(&self) -> &Entity<crate::memory::MemoryTab> {
        &self.memory
    }

    /// What was done in it.
    pub fn done(&self) -> &Entity<crate::done::DoneTab> {
        &self.done
    }

    /// Its work, where the page is its work.
    pub fn work(&self) -> Option<&Entity<work::WorkPage>> {
        self.work.as_ref()
    }

    /// The room the page has.
    pub(crate) fn set_width(&mut self, width: gpui_kit::Pixels, cx: &mut Context<Self>) {
        if let Some(work) = self.work.clone() {
            work.update(cx, |work, cx| work.set_width(width, cx));
        }
    }

    /// Shows the Memory tab on what the session `session` noted: the rail's line asks it.
    pub fn show_memory_of(&mut self, session: String, title: String, cx: &mut Context<Self>) {
        self.switched = true;
        self.choose(PageTab::Memory, cx);
        self.memory
            .update(cx, |memory, cx| memory.filter_session(session, title, cx));
    }

    /// The page is scrolled: on the Memory and Done tabs, within a screen of its end, the next page
    /// of the list comes.
    fn near_the_end(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.tab, PageTab::Memory | PageTab::Done) {
            return;
        }
        let left = self.scroll.max_offset().y + self.scroll.offset().y;
        if left < self.scroll.bounds().size.height {
            match self.tab {
                PageTab::Done => self.done.update(cx, |done, cx| done.load_more(cx)),
                _ => self.memory.update(cx, |memory, cx| memory.load_more(cx)),
            }
        }
    }

    /// Shows the Memory tab with the entry `entry` unfolded.
    pub fn show_memory_entry(&mut self, entry: String, cx: &mut Context<Self>) {
        self.switched = true;
        self.choose(PageTab::Memory, cx);
        self.memory
            .update(cx, |memory, cx| memory.reveal(&entry, cx));
    }

    /// Shows the Routines tab on the list of the project's routines.
    pub fn show_routines(&mut self, cx: &mut Context<Self>) {
        self.switched = true;
        self.choose(PageTab::Routines, cx);
        self.routines
            .update(cx, |routines, cx| routines.show_list(cx));
    }

    /// Shows the Routines tab with only the routines the bot `id`, named `name`, owns (#2042).
    pub fn show_routines_of(&mut self, id: &str, name: &str, cx: &mut Context<Self>) {
        self.switched = true;
        self.choose(PageTab::Routines, cx);
        self.routines
            .update(cx, |routines, cx| routines.show_only(id, name, cx));
    }

    /// Shows the Routines tab on the page of the routine `id`.
    pub fn show_routine(&mut self, id: &str, cx: &mut Context<Self>) {
        self.switched = true;
        self.choose(PageTab::Routines, cx);
        self.routines
            .update(cx, |routines, cx| routines.show_routine(id, cx));
    }

    /// Shows the Routines tab on the result of a run.
    pub fn show_routine_result(&mut self, routine: &str, run: u64, cx: &mut Context<Self>) {
        self.switched = true;
        self.choose(PageTab::Routines, cx);
        self.routines
            .update(cx, |routines, cx| routines.open_result(routine, run, cx));
    }

    /// Shows the Routines tab on the result of the run a notification is about (`session` is
    /// the run's, `name` its routine's).
    pub fn show_routine_notified(&mut self, session: &str, name: &str, cx: &mut Context<Self>) {
        self.switched = true;
        self.choose(PageTab::Routines, cx);
        self.routines
            .update(cx, |routines, cx| routines.open_run_of(session, name, cx));
    }

    pub fn ended(&self) -> &Entity<EndedRuns> {
        &self.ended
    }

    pub fn renders(&self) -> usize {
        self.renders
    }

    pub fn tab(&self) -> PageTab {
        self.tab
    }

    /// The places' blocks, in the order Work lists them.
    pub fn blocks(&self) -> &[Entity<PlaceBlock>] {
        &self.blocks
    }

    pub fn block(&self, place: &Place, cx: &gpui_kit::App) -> Option<Entity<PlaceBlock>> {
        self.blocks
            .iter()
            .find(|block| &block.read(cx).data().place == place)
            .cloned()
    }

    /// The Progress tab's page, while that tab is the one shown.
    pub fn progress(&self) -> Option<&Entity<ProgressPage>> {
        self.progress.as_ref()
    }

    /// Shows Work, the lists, or Progress (a project that declares no tracker has none). Opening
    /// Progress reads it, as its page did when it opened; leaving it drops what it held.
    pub fn choose(&mut self, tab: PageTab, cx: &mut Context<Self>) {
        let tab = match tab {
            PageTab::Progress if !self.tracked => PageTab::Work,
            tab => tab,
        };
        if self.tab == tab {
            return;
        }
        self.tab = tab;
        forget_edit(cx);
        // An item asked from elsewhere opens in its list alone: another tab leaves it.
        self.items.update(cx, |items, _| items.forget_wanted());
        self.progress = match tab {
            PageTab::Progress => {
                let (shell, name) = (self.shell.clone(), self.name.clone());
                let made = cx.new(|cx| ProgressPage::new(shell, name, cx));
                let reading = made.clone();
                cx.defer(move |cx| reading.update(cx, |page, cx| page.read(cx)));
                Some(made)
            }
            _ => None,
        };
        cx.notify();
    }

    /// Each repository and the branch it is on, once known: the header's chips, drawn for a
    /// project of several repositories.
    pub fn chips(&self) -> Vec<String> {
        self.chip_parts()
            .into_iter()
            .map(|(_, label, branch)| match branch {
                Some(branch) => format!("{label} · {branch}"),
                None => label,
            })
            .collect()
    }

    /// Each repository's path, its name and its branch.
    fn chip_parts(&self) -> Vec<(String, String, Option<String>)> {
        self.repositories
            .iter()
            .map(|path| {
                let branch = self
                    .branches
                    .iter()
                    .find(|(p, _)| p == path)
                    .and_then(|(_, branch)| branch.clone());
                (path.clone(), repository_label(&self.name, path), branch)
            })
            .collect()
    }

    pub fn set_narrow(&mut self, narrow: bool, cx: &mut Context<Self>) {
        if self.narrow != narrow {
            self.narrow = narrow;
            cx.notify();
        }
    }

    /// The blocks of the other machines' sessions, each unfolding as its machine comes to have
    /// the project and folding away as it goes.
    fn machine_items(&mut self, cx: &mut Context<Self>) -> Vec<gpui_kit::AnyElement> {
        let (at, reduce) = (cx.background_executor().now(), cx.reduce_motion());
        self.machine_rows.sync(
            self.machines
                .iter()
                .map(|name| (name.clone(), name.clone())),
            at,
            reduce,
        );
        // A block that leaves keeps its sessions until it has folded away.
        let drawn: Vec<String> = self.machine_rows.rows().map(|r| r.key.to_owned()).collect();
        self.machine_blocks.retain(|name, _| drawn.contains(name));
        self.machine_rows
            .rows()
            .filter_map(|row| {
                let block = self.machine_blocks.get(row.key)?.clone();
                Some(
                    gpui_design_system::Item::new(
                        ElementId::Name(format!("machine-item-{}", row.key).into()),
                        row.placement,
                        block,
                    )
                    .gap(space::SM)
                    .into_any_element(),
                )
            })
            .collect()
    }

    /// The blocks of the other machines' sessions, by machine.
    pub fn machine_block(&self, machine: &str) -> Option<&Entity<MachineBlock>> {
        self.machine_blocks.get(machine)
    }

    /// Brings the page up to `data`; a block whose data did not change is not drawn again.
    pub fn set(&mut self, data: ProjectData, cx: &mut Context<Self>) {
        let mut changed = self.folder != data.folder || self.repositories != data.repositories;
        self.folder = data.folder;
        self.repositories = data.repositories;
        if let Some(work) = self.work.clone() {
            work.update(cx, |work, cx| work.set_head(&data.row, &self.folder, cx));
        }
        // The tracker was taken off while its tab was shown: the page goes back to Work.
        changed |= self.tracked != data.tracked;
        self.tracked = data.tracked;
        if !self.tracked && self.tab == PageTab::Progress {
            self.choose(PageTab::Work, cx);
        }
        let mut old = std::mem::take(&mut self.blocks);
        let mut blocks = Vec::new();
        let places: Vec<Place> = data.places.iter().map(|p| p.place.clone()).collect();
        changed |= self.places != places;
        self.places = places;
        for place in data.places {
            let at = old
                .iter()
                .position(|block| block.read(cx).data().place == place.place);
            let block = match at {
                Some(at) => old.remove(at),
                None => {
                    let (shell, page) = (self.shell.clone(), cx.entity().downgrade());
                    let (project, tasks) = (self.name.clone(), self.tasks.downgrade());
                    let first = place.clone();
                    cx.new(|cx| PlaceBlock::new(shell, page, project, tasks, first, cx))
                }
            };
            if block.read(cx).data() != &place {
                block.update(cx, |block, cx| block.set(place, cx));
            }
            blocks.push(block);
        }
        self.sights = (blocks.iter())
            .map(|block| (block.read(cx).placed(), block.read(cx).asks()))
            .collect();
        self.blocks = blocks;
        let machines: Vec<String> = data.machines.iter().map(|m| m.machine.clone()).collect();
        changed |= self.machines != machines;
        self.machines = machines;
        for sessions in data.machines {
            match self.machine_blocks.get(&sessions.machine) {
                Some(block) => block.update(cx, |block, cx| block.set(sessions, cx)),
                None => {
                    let (shell, name) = (self.shell.clone(), sessions.machine.clone());
                    let block = cx.new(|_| MachineBlock::new(shell, sessions));
                    self.machine_blocks.insert(name, block);
                }
            }
        }
        self.runs_moved(cx);
        if changed {
            cx.notify();
        }
    }

    /// What the daemon says beyond the shell's read: branches, lines changed, where each
    /// repository stands, pull requests and tickets.
    pub fn set_details(&mut self, details: &Details, cx: &mut Context<Self>) {
        if details.project != self.name {
            return;
        }
        if let Some(work) = self.work.clone() {
            work.update(cx, |work, cx| work.set_changes(&details.changes, cx));
        }
        if self.branches != details.branches {
            self.branches = details.branches.clone();
            let folder = self.branches.first().and_then(|(_, branch)| branch.clone());
            self.routines
                .update(cx, |routines, cx| routines.set_branch(folder, cx));
            cx.notify();
        }
        let several = !only_at_root(&self.repositories);
        let mut in_workspace = HashMap::new();
        for block in &self.blocks {
            let Some(name) = block.read(cx).data().place.clone() else {
                continue;
            };
            let facts = place::Facts {
                changes: details.changes.get(&name).copied(),
                pulls: details.pulls.get(&name).cloned().unwrap_or_default(),
                statuses: details.statuses.get(&name).cloned().unwrap_or_default(),
                ticket: details.tickets.get(&name).cloned(),
                pulls_pending: details.pending_pulls.contains(&name),
                ticket_pending: details.pending_tickets.contains(&name),
            };
            for pull in &facts.pulls {
                in_workspace.insert(
                    (pull.repository.clone(), pull.number.to_string()),
                    name.clone(),
                );
            }
            block.update(cx, |block, cx| block.set_facts(facts, several, cx));
        }
        self.items
            .update(cx, |items, cx| items.set_workspaces(in_workspace, cx));
    }

    /// The tasks or the runs changed: each place gets the task runs going on there, and the
    /// fold the last ones that ended. The page itself is not drawn again.
    fn runs_moved(&mut self, cx: &mut Context<Self>) {
        let tasks = self.tasks.read(cx);
        let listed: Vec<TaskInfo> = tasks.tasks().map(<[_]>::to_vec).unwrap_or_default();
        let rows = tasks.commands().read(cx).rows().to_vec();
        let arranged = arrange(&rows);
        let running: Vec<CommandRow> = arranged.running.into_iter().cloned().collect();
        let ended: Vec<CommandRow> = arranged.kept.into_iter().cloned().collect();
        for (block, place) in self.blocks.iter().zip(&self.places) {
            let here: Vec<CommandRow> = running
                .iter()
                .filter(|row| &row.workspace == place)
                .cloned()
                .collect();
            block.update(cx, |block, cx| {
                block.set_tasks(&listed, cx);
                block.set_runs(here, cx);
            });
        }
        self.ended.update(cx, |view, cx| view.set(ended, cx));
    }

    /// What the lists say changed: the tabs are drawn again only then.
    fn lists_moved(&mut self, cx: &mut Context<Self>) {
        let items = self.items.read(cx);
        let said = ListsSaid {
            counts: items.counts(),
            chosen: Some(items.tab()),
            unread: self.routines.read(cx).unread(),
            memory: self.memory.read(cx).known(),
        };
        if self.lists != said {
            self.lists = said;
            cx.notify();
        }
    }

    /// Scrolls Work smoothly to the block of `place`, which is highlighted for a moment.
    pub fn scroll_to(&mut self, place: &Place, cx: &mut Context<Self>) {
        let Some(block) = self.block(place, cx) else {
            return;
        };
        if let Some(at) = block.read(cx).bounds() {
            let frame = self.scroll.bounds();
            let offset = self.scroll.offset();
            let max = self.scroll.max_offset();
            let target = (offset.y - (at.origin.y - frame.origin.y) + space::XL)
                .min(px(0.))
                .max(-max.y);
            let now = cx.background_executor().now();
            let mut motion = Motion::settled(f32::from(offset.y));
            motion.animate(f32::from(target), PANEL, now, cx.reduce_motion());
            self.scrolling = Some(motion);
        }
        block.update(cx, |block, cx| block.highlight(cx));
        cx.notify();
    }

    /// The times move on: a block is drawn again only when one of its texts changes.
    pub fn tick(page: &Entity<Self>, now: u64, cx: &mut gpui_kit::App) {
        let done = page.read(cx).done.clone();
        done.update(cx, |done, cx| done.tick(now, cx));
        if let Some(work) = page.read(cx).work.clone() {
            work.update(cx, |work, cx| work.tick(now, cx));
        }
        for block in page.read(cx).blocks.clone() {
            if block.read(cx).times_changed(now) {
                block.update(cx, |_, cx| cx.notify());
            }
        }
        for block in page
            .read(cx)
            .machine_blocks
            .values()
            .cloned()
            .collect::<Vec<_>>()
        {
            if block.read(cx).times_changed(now) {
                block.update(cx, |_, cx| cx.notify());
            }
        }
    }
}

impl Render for ProjectPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        crate::timings::built::<Self>(cx);
        // A "leads" link moves the page to a place over `PANEL`.
        if let Some(motion) = self.scrolling {
            let now = cx.background_executor().now();
            let offset = self.scroll.offset();
            self.scroll
                .set_offset(point(offset.x, px(motion.value(now))));
            match motion.is_running(now) {
                true => window.request_animation_frame(),
                false => self.scrolling = None,
            }
        }
        if let Some(work) = self.work.clone().filter(|_| self.tab == PageTab::Work) {
            return self.as_work(work, cx);
        }
        let pad = if self.narrow { space::LG } else { space::XXL };
        // Synced on every frame, also while another tab is shown, so that a block that left
        // meanwhile does not fold away when Work comes back.
        let machine_items = self.machine_items(cx);
        let key = |part: &str| ElementId::Name(format!("enter-{}-{part}", self.name).into());
        let new_workspace = self.new_workspace.clone();
        // A project of one repository has no chip: its folder is its repository.
        let several = self.repositories.len() > 1;
        let chips =
            self.chip_parts()
                .into_iter()
                .filter(|_| several)
                .map(|(path, label, branch)| {
                    let (shell, project, at) =
                        (self.shell.clone(), self.name.clone(), path.clone());
                    let chip = Chip::new(
                        ElementId::Name(format!("repository-chip-{path}").into()),
                        Icon::Folder,
                        SharedString::from(label),
                    )
                    .on_click(move |_, window, cx| {
                        let at = Reveal::Repository(at.clone());
                        shell
                            .update(cx, |shell, cx| {
                                shell.open_project_settings_at(&project, at, window, cx)
                            })
                            .ok();
                    });
                    match branch {
                        Some(branch) => chip.faint(SharedString::from(format!("· {branch}"))),
                        None => chip,
                    }
                });
        let header = {
            let (shell, name) = (self.shell.clone(), self.name.clone());
            let mut header = PageHeader::new("project-header", self.name.clone())
                .path(home_relative(&self.folder))
                .action(
                    "project-settings",
                    "Settings",
                    Some(crate::glyphs::SLIDERS),
                    move |window, cx| {
                        let selection = Selection::ProjectSettings(name.clone());
                        shell
                            .update(cx, |shell, cx| shell.open(selection, window, cx))
                            .ok();
                    },
                )
                .action(
                    "new-workspace",
                    "New workspace",
                    Some(Icon::Plus),
                    move |window, cx| new_workspace.update(cx, |form, cx| form.open(window, cx)),
                );
            for chip in chips {
                header = header.below(chip);
            }
            header
        };

        let new_session = {
            let (shell, name) = (self.shell.clone(), self.name.clone());
            Button::secondary("project-new-session", say!("new_session.title"))
                .leading(Icon::Plus)
                .on_click(move |_, window, cx| {
                    shell
                        .update(cx, |shell, cx| shell.new_session_in(&name, window, cx))
                        .ok();
                })
        };

        // The tabs: Work, the two lists, and Progress while the project declares a tracker.
        let progress_at = 3;
        let routines_at = progress_at + usize::from(self.tracked);
        let memory_at = routines_at + 1;
        // Shown until the daemon says the memory is off: a link that opens it before the first
        // read finds it there.
        let remembers = self.lists.memory != Some(false)
            && (self.lists.memory == Some(true) || self.tab == PageTab::Memory);
        let done_at = memory_at + usize::from(remembers);
        // A tab that left takes the page back to Work.
        if self.tab == PageTab::Memory && !remembers {
            self.tab = PageTab::Work;
        }
        let chosen = match (self.tab, self.lists.chosen) {
            (PageTab::Work, _) => 0,
            (PageTab::Lists, Some(Kind::Tickets)) => 2,
            (PageTab::Lists, _) => 1,
            (PageTab::Progress, _) => progress_at,
            (PageTab::Routines, _) => routines_at,
            (PageTab::Memory, _) => memory_at,
            (PageTab::Done, _) => done_at,
        };
        let (shell, project) = (self.shell.clone(), self.name.clone());
        let this = cx.entity().downgrade();
        let items = self.items.clone();
        let tracked = self.tracked;
        let tabs = Tabs::new("project-tabs", "Project", chosen)
            .tab("work", "Work")
            .counted("pulls", "Pull requests", self.lists.counts[0].to_string())
            .counted("tickets", "Tickets", self.lists.counts[1].to_string())
            .when(self.tracked, |tabs| tabs.tab("progress", "Progress"))
            // Always counted: the kit scales the count in and out as results come and are opened.
            .counted(
                "routines",
                "Routines",
                match self.lists.unread {
                    0 => String::new(),
                    unread => unread.to_string(),
                },
            )
            .when(remembers, |tabs| tabs.tab("memory", "Memory"))
            .tab("done", "Done")
            .on_choose(move |at, _, cx| {
                let tab = match at {
                    0 => PageTab::Work,
                    at if at == progress_at && tracked => PageTab::Progress,
                    at if at == routines_at => PageTab::Routines,
                    at if at == memory_at && remembers => PageTab::Memory,
                    at if at == done_at => PageTab::Done,
                    _ => PageTab::Lists,
                };
                match at {
                    1 => items.update(cx, |items, cx| items.choose(Kind::Pulls, cx)),
                    2 => items.update(cx, |items, cx| items.choose(Kind::Tickets, cx)),
                    _ => {}
                }
                this.update(cx, |page, cx| {
                    page.switched = true;
                    page.choose(tab, cx);
                })
                .ok();
                // Not inside the page's own update: the shell keeps the history, and feeds the
                // Progress page the sessions it shows.
                shell
                    .update(cx, |shell, cx| shell.tab_chosen(&project, tab, cx))
                    .ok();
            });

        let shown = match self.tab {
            PageTab::Work => {
                let (at, reduce) = (cx.background_executor().now(), cx.reduce_motion());
                let places: Vec<(String, Place)> = self
                    .places
                    .iter()
                    .map(|place| (crate::tree::place_name(place).to_owned(), place.clone()))
                    .collect();
                self.place_rows.sync(places, at, reduce);
                let blocks: Vec<_> = self
                    .place_rows
                    .rows()
                    .filter_map(|row| {
                        let at = self.places.iter().position(|p| p == row.value)?;
                        Some((row.key.to_owned(), at, row.placement))
                    })
                    .collect();
                div()
                    .id("project-work")
                    .flex()
                    .flex_col()
                    .gap(space::SM)
                    // Those out of sight are not built: a project may have a hundred workspaces.
                    .children(blocks.into_iter().map(|(key, at, placement)| {
                        let (placed, asks) = self.sights[at].clone();
                        let again = self.blocks[at].downgrade();
                        let id = ElementId::Name(format!("place-sight-{key}").into());
                        let block = crate::sight::in_sight(id, self.blocks[at].clone())
                            .placed(placed)
                            .asks(asks)
                            .returns(move |cx| {
                                again.update(cx, |block, _| block.returns()).ok();
                            });
                        gpui_design_system::Item::new(
                            ElementId::Name(format!("place-item-{key}").into()),
                            placement,
                            block,
                        )
                        .gap(space::SM)
                    }))
                    .children(machine_items)
                    .child(self.ended.clone())
                    .test_support()
                    .into_any_element()
            }
            PageTab::Lists => self.items.clone().into_any_element(),
            PageTab::Progress => match &self.progress {
                Some(progress) => progress.clone().into_any_element(),
                None => div().into_any_element(),
            },
            PageTab::Routines => self.routines.clone().into_any_element(),
            PageTab::Memory => self.memory.clone().into_any_element(),
            PageTab::Done => self.done.clone().into_any_element(),
        };
        let shown_key = match chosen {
            0 => "work",
            1 => "pulls",
            2 => "tickets",
            at if at == progress_at && self.tracked => "progress",
            at if at == routines_at => "routines",
            at if at == memory_at && remembers => "memory",
            _ => "done",
        };
        let column = div()
            .max_w(space::COLUMN + pad * 2.)
            .w_full()
            .mx_auto()
            .px(pad)
            .pt(space::XXL)
            .pb(space::XXXL)
            .flex()
            .flex_col()
            .gap(space::XXL)
            .child(enter(key("header"), 0, header))
            // What starts something is held while the machine in front takes no change; the tabs
            // still read.
            .child(enter(
                key("new-session"),
                1,
                crate::machines::hold_unless_off(
                    div()
                        .id("project-new-session-held")
                        .flex()
                        .child(new_session),
                    window,
                    cx,
                ),
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space::LG)
                    .child(enter(key("tabs"), 2, tabs))
                    // The tab's content enters again each time it is chosen.
                    .child(enter(
                        key(shown_key),
                        if self.switched { 0 } else { 3 },
                        crate::machines::hold_unless_covered(
                            div().id("project-shown-held").child(shown),
                            window,
                            cx,
                        ),
                    )),
            )
            // The form's dialog stays in the tree whatever the tab.
            .when(!self.workspace_elsewhere, |d| {
                d.child(self.new_workspace.clone())
            });
        div()
            .id("project-page-frame")
            .relative()
            .size_full()
            .child(
                div()
                    .id("project-page")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    // The memory's next page is read as its list's end comes into sight.
                    .on_scroll(cx.listener(|page, _, _, cx| page.near_the_end(cx)))
                    .child(column),
            )
            // The detail of a run slides in over the page, which keeps its scroll beneath it.
            .child(self.tasks.read(cx).drawer().clone())
            .into_any_element()
    }
}

impl ProjectPage {
    /// The page as its work, with what the other tabs open over it.
    fn as_work(&self, work: Entity<work::WorkPage>, cx: &App) -> AnyElement {
        div()
            .id("project-page-frame")
            .relative()
            .size_full()
            .child(work)
            .when(!self.workspace_elsewhere, |d| {
                d.child(self.new_workspace.clone())
            })
            .child(self.tasks.read(cx).drawer().clone())
            .into_any_element()
    }
}

/// What a workspace's removal does, for its confirmation: with `left`, its folder, the removal waits
/// for a disk that is not mounted, and asked again forgets it without that disk.
pub(crate) fn removal_sentence(left: Option<&str>) -> String {
    match left {
        Some(left) => format!(
            "Its removal waits for its disk, which is not mounted. Flottille forgets it without the \
             disk: its files stay in {left} if the disk comes back, and its branches are kept."
        ),
        None => "Its folder goes, and each repository's branch that holds no commit of its own. \
                 Flottille removes it only once all its work is committed and pushed."
            .to_owned(),
    }
}

/// Why a workspace cannot be removed now, when it cannot: the sessions not ended that work in it
/// (`living`, by title), which Flottille never takes the place of, and the files not committed,
/// which it never forces. The daemon refuses the rest (commits not pushed) and says why. The card
/// and the session's rail ask the same.
pub(crate) fn removal_refused(
    project: &str,
    statuses: &[RepositoryStatus],
    living: &[String],
) -> Option<SharedString> {
    let mut why = Vec::new();
    if !living.is_empty() {
        let titles: Vec<String> = living.iter().map(|title| format!("“{title}”")).collect();
        why.push(format!(
            "Sessions work in it: {}. End them first: Flottille never removes a workspace an \
             agent works in.",
            titles.join(", ")
        ));
    }
    let dirty: Vec<(String, u64)> = statuses
        .iter()
        .filter_map(|status| {
            let files = status.uncommitted.filter(|files| *files > 0)?;
            Some((repository_label(project, &status.path), files))
        })
        .collect();
    if !dirty.is_empty() {
        let files: u64 = dirty.iter().map(|(_, files)| files).sum();
        let places: Vec<String> = dirty.into_iter().map(|(label, _)| label).collect();
        let (count, verb) = match files {
            1 => ("1 file".to_owned(), "is"),
            files => (format!("{files} files"), "are"),
        };
        why.push(format!(
            "{count} {verb} not committed in {}. Flottille never forces: commit or discard them \
             first.",
            places.join(", ")
        ));
    }
    (!why.is_empty()).then(|| SharedString::from(why.join(" ")))
}

/// A text field's frame in a form: 34 px, the field colours.
pub(crate) fn input_frame(
    id: impl Into<ElementId>,
    field: &Entity<InputState>,
    cx: &gpui_kit::App,
) -> impl IntoElement {
    let p = palette(cx);
    div()
        .id(id.into())
        .h(design::FIELD)
        .px(space::MD)
        .rounded(radius::CONTROL)
        .bg(p.field)
        .border_1()
        .border_color(p.field_line)
        .flex()
        .items_center()
        .mono_code()
        .child(Input::new(field))
        .child(uncovered("uncovered"))
        .test_support()
}

/// How long typing rests before the ticket typed is read.
const PREVIEW_AFTER: std::time::Duration = std::time::Duration::from_millis(300);

/// The new-workspace modal, which the header's New workspace and the composer's place open:
/// its name, its ticket (read as it is typed), the repositories it takes and their bases, its
/// branch, a box per setup step, and a button that creates it, as `flottille workspace create` does (the command line
/// keeps `--offline`; the window always fetches).
pub struct NewWorkspace {
    shell: crate::commands::ShellOf,
    project: String,
    form: Opened,
    name: Entity<InputState>,
    has_name: bool,
    /// The ticket it is linked to, if one is typed: `#123` or a Jira key.
    ticket: Entity<InputState>,
    /// The ticket typed and what its tracker said of it; `None` while it is read.
    preview: Option<(String, Option<Result<serde_json::Value, String>>)>,
    /// Each ticket typed is read once typing rests: only the last one asked is shown.
    previews: u64,
    /// The project's repositories, and the default set a workspace takes (all when none).
    repositories: Vec<String>,
    default_set: Option<Vec<String>>,
    /// The repositories chosen; the project's default set until one is changed.
    chosen: Vec<String>,
    /// The project's setup steps, each a box at its default, and the boxes as they are: only
    /// the steps left checked run (`docs/projects.md`, "The setup").
    steps: Vec<crate::teardown::TeardownBox>,
    steps_checked: Vec<bool>,
    /// Each repository's base rule, once the daemon said: what its base field proposes.
    rules: HashMap<String, Vec<String>>,
    /// The base branch typed for each repository, made when its row is first drawn: the rule
    /// when empty. With the rule its placeholder says.
    bases: HashMap<String, (Entity<InputState>, String)>,
    branch: Entity<InputState>,
    /// The name asked for, while the daemon makes it.
    creating: Option<String>,
    /// Opened from the composer's picker: the workspace made becomes the composer's place.
    for_composer: bool,
    /// The dialog that starts a session is open on its project, and draws it.
    in_a_dialog: bool,
    error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl NewWorkspace {
    /// The shell as the form's machine asks it: its project's page is of the same machine.
    pub fn shell(&self) -> &crate::commands::ShellOf {
        &self.shell
    }

    /// The form of one project: a name asked in it is answered in it.
    pub fn new(
        shell: crate::commands::ShellOf,
        project: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| {
            let mut name = InputState::new(window, cx).placeholder("for example login-fix");
            follow_theme(&mut name, cx);
            name
        });
        let ticket = cx.new(|cx| {
            let mut ticket = InputState::new(window, cx).placeholder("#123 or ABC-123");
            follow_theme(&mut ticket, cx);
            ticket
        });
        let branch = cx
            .new(|cx| crate::project_settings::styled_input("prefix/name by default", window, cx));
        let subscriptions = vec![
            cx.subscribe_in(&ticket, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.create(cx),
                InputEvent::Change => this.ticket_changed(window, cx),
                _ => {}
            }),
            cx.subscribe_in(&branch, window, |this, _, event, _, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.create(cx)
                }
            }),
            cx.subscribe_in(&name, window, |this, name, event, _, cx| match event {
                InputEvent::Change => {
                    let has = !name.read(cx).value().trim().is_empty();
                    if this.has_name != has {
                        this.has_name = has;
                        cx.notify();
                    }
                }
                InputEvent::PressEnter { .. } => this.create(cx),
                _ => {}
            }),
        ];
        Self {
            shell,
            project,
            form: Opened::default(),
            name,
            has_name: false,
            ticket,
            preview: None,
            previews: 0,
            repositories: Vec::new(),
            default_set: None,
            chosen: Vec::new(),
            steps: Vec::new(),
            steps_checked: Vec::new(),
            rules: HashMap::new(),
            bases: HashMap::new(),
            branch,
            creating: None,
            for_composer: false,
            in_a_dialog: false,
            error: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn name_field(&self) -> &Entity<InputState> {
        &self.name
    }

    pub fn ticket_field(&self) -> &Entity<InputState> {
        &self.ticket
    }

    pub fn branch_field(&self) -> &Entity<InputState> {
        &self.branch
    }

    /// The ticket typed and what its tracker said of it, once read.
    pub fn preview(&self) -> Option<&(String, Option<Result<serde_json::Value, String>>)> {
        self.preview.as_ref()
    }

    pub fn chosen(&self) -> &[String] {
        &self.chosen
    }

    /// The field a repository's base branch is typed in, once its row was drawn.
    pub fn base_field(&self, path: &str) -> Option<&Entity<InputState>> {
        self.bases.get(path).map(|(field, _)| field)
    }

    /// What a repository's base field proposes while it is empty, once drawn.
    pub fn base_said(&self, path: &str) -> Option<&str> {
        self.bases.get(path).map(|(_, said)| said.as_str())
    }

    /// Each repository's base rule, as the daemon read the project.
    pub fn set_rules(&mut self, rules: HashMap<String, Vec<String>>, cx: &mut Context<Self>) {
        if self.rules != rules {
            self.rules = rules;
            cx.notify();
        }
    }

    /// What a repository's base field says when it is empty: the project's rule.
    fn rule_said(&self, path: &str) -> String {
        match self.rules.get(path).map(Vec::as_slice) {
            Some([first, rest @ ..]) => {
                let rest: String = rest.iter().map(|b| format!(", else {b}")).collect();
                format!("base: {first}{rest}")
            }
            _ => "base: the project's rule".to_owned(),
        }
    }

    /// The base field of `path`, made the first time, its placeholder kept to the rule.
    fn base_of(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let said = self.rule_said(path);
        let (field, shown) = self.bases.entry(path.to_owned()).or_insert_with(|| {
            let field = cx.new(|cx| crate::project_settings::styled_input("", window, cx));
            (field, String::new())
        });
        let field = field.clone();
        if *shown != said {
            *shown = said.clone();
            field.update(cx, |field, cx| field.set_placeholder(said, window, cx));
        }
        field
    }

    /// The project's repositories and its default set, as the daemon last listed them.
    pub fn set_repositories(
        &mut self,
        repositories: Vec<String>,
        default_set: Option<Vec<String>>,
        cx: &mut Context<Self>,
    ) {
        if self.repositories == repositories && self.default_set == default_set {
            return;
        }
        self.chosen = default_set.clone().unwrap_or_else(|| repositories.clone());
        self.repositories = repositories;
        self.default_set = default_set;
        cx.notify();
    }

    /// The project's setup, as the daemon last listed it: each step's box at its default.
    pub fn set_setup(
        &mut self,
        setup: &[flottille_core::project::SetupStep],
        cx: &mut Context<Self>,
    ) {
        let steps = crate::teardown::TeardownBox::of_setup(setup);
        if self.steps == steps {
            return;
        }
        self.steps_checked = steps.iter().map(|step| step.checked).collect();
        self.steps = steps;
        cx.notify();
    }

    /// The setup steps the dialog offers.
    pub fn steps(&self) -> &[crate::teardown::TeardownBox] {
        &self.steps
    }

    /// Whether each setup step's box is checked.
    pub fn steps_checked(&self) -> &[bool] {
        &self.steps_checked
    }

    /// A setup step's box clicked.
    pub fn toggle_step(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(checked) = self.steps_checked.get_mut(index) {
            *checked = !*checked;
            cx.notify();
        }
    }

    /// Takes the repository, or leaves it out; at least one is taken.
    pub fn toggle_repository(&mut self, path: &str, cx: &mut Context<Self>) {
        if let Some(at) = self.chosen.iter().position(|p| p == path) {
            if self.chosen.len() > 1 {
                self.chosen.remove(at);
            }
        } else {
            self.chosen.push(path.to_owned());
            let order = &self.repositories;
            self.chosen
                .sort_by_key(|p| order.iter().position(|o| o == p).unwrap_or(usize::MAX));
        }
        cx.notify();
    }

    fn ticket_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.ticket.read(cx).value().trim().to_owned();
        self.previews += 1;
        if typed.is_empty() {
            self.preview = None;
            cx.notify();
            return;
        }
        self.preview = Some((typed.clone(), None));
        let asked = self.previews;
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(PREVIEW_AFTER).await;
            this.update(cx, |this, cx| {
                if this.previews == asked {
                    let command = Command::PreviewTicket {
                        project: this.project.clone(),
                        ticket: typed,
                    };
                    this.shell.perform(command, cx);
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// What the tracker said of a ticket typed; kept only for the ticket the field says now.
    pub fn previewed(
        &mut self,
        ticket: &str,
        read: Result<serde_json::Value, String>,
        cx: &mut Context<Self>,
    ) {
        if self.ticket.read(cx).value().trim() == ticket {
            self.preview = Some((ticket.to_owned(), Some(read)));
            cx.notify();
        }
    }

    pub fn is_open(&self) -> bool {
        self.form.is_open()
    }

    pub fn creating(&self) -> Option<&str> {
        self.creating.as_deref()
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Whether the dialog that starts a session draws it, rather than its project's page.
    pub(crate) fn is_in_a_dialog(&self) -> bool {
        self.in_a_dialog
    }

    pub(crate) fn set_in_a_dialog(&mut self, in_a_dialog: bool, cx: &mut Context<Self>) {
        if self.in_a_dialog != in_a_dialog {
            self.in_a_dialog = in_a_dialog;
            cx.notify();
        }
    }

    /// Opens its modal, the caret in the name.
    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.for_composer = false;
        self.show(window, cx);
    }

    /// Opens it from the composer's picker: the workspace it makes becomes the composer's place.
    pub fn open_for_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.for_composer = true;
        self.show(window, cx);
    }

    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form.open(());
        self.error = None;
        let focus = self.name.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Closes its modal: Escape, Cancel or a click outside. A name being made is still made.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.form.close();
        self.error = None;
        cx.notify();
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        if !self.has_name || self.creating.is_some() {
            return;
        }
        let name = self.name.read(cx).value().trim().to_owned();
        self.creating = Some(name.clone());
        self.error = None;
        let ticket = self.ticket.read(cx).value().trim().to_owned();
        let branch = self.branch.read(cx).value().trim().to_owned();
        let default = self
            .default_set
            .clone()
            .unwrap_or_else(|| self.repositories.clone());
        // The base typed for a repository taken; the others keep their rule.
        let bases = self
            .chosen
            .iter()
            .filter_map(|path| {
                let typed = self.bases.get(path)?.0.read(cx).value().trim().to_owned();
                (!typed.is_empty()).then(|| (path.clone(), typed))
            })
            .collect();
        let command = Command::CreateWorkspace {
            project: self.project.clone(),
            name,
            ticket: (!ticket.is_empty()).then_some(ticket),
            // The daemon's default set unless the user changed it.
            repositories: (self.chosen != default && !self.chosen.is_empty())
                .then(|| self.chosen.clone()),
            branch: (!branch.is_empty()).then_some(branch),
            bases,
            // The steps left checked, named: the defaults when the project has none.
            steps: (!self.steps.is_empty())
                .then(|| crate::teardown::chosen(&self.steps, &self.steps_checked)),
            asked: self.form.ask(self.for_composer),
        };
        self.shell.perform(command, cx);
        cx.notify();
    }

    /// What the daemon answered of the workspace `name`: made, and the dialog it was asked from
    /// closes; or refused, and it says why. Opened again since, what is typed in it stays. `true`
    /// when the workspace made is to become the composer's place.
    pub fn answered(
        &mut self,
        asked: For<bool>,
        name: &str,
        refused: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.creating = None;
        let its = self.form.answered(&asked, refused.is_none());
        let for_composer = refused.is_none() && asked.what;
        match refused {
            None => {
                if !self.form.is_open() {
                    self.name
                        .update(cx, |name, cx| name.set_value("", window, cx));
                    self.has_name = false;
                    self.ticket
                        .update(cx, |ticket, cx| ticket.set_value("", window, cx));
                    self.branch
                        .update(cx, |branch, cx| branch.set_value("", window, cx));
                    for (field, _) in self.bases.values() {
                        field.update(cx, |field, cx| field.set_value("", window, cx));
                    }
                    self.preview = None;
                    self.chosen = self
                        .default_set
                        .clone()
                        .unwrap_or_else(|| self.repositories.clone());
                    self.steps_checked = self.steps.iter().map(|step| step.checked).collect();
                }
            }
            Some(why) if its => self.error = Some(why.into()),
            Some(why) => toast(
                Toast::failure(format!("The workspace {name} was not created")).detail(why),
                cx,
            ),
        }
        cx.notify();
        for_composer
    }
}

impl NewWorkspace {
    /// What the ticket typed is: its tracker and title, or why it cannot be read.
    fn preview_line(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let p = palette(cx);
        let (typed, read) = self.preview.as_ref()?;
        let (text, color) = match read {
            None => (format!("Reading {typed}…"), p.faint),
            Some(Err(why)) => (why.clone(), p.fail),
            Some(Ok(read)) => match read["problem"].as_str() {
                Some(problem) => (problem.to_owned(), p.fail),
                None => (
                    format!(
                        "{} · {} {}: {}",
                        read["tracker_said"].as_str().unwrap_or_default(),
                        read["ticket"].as_str().unwrap_or_default(),
                        read["state"].as_str().unwrap_or_default(),
                        read["title"].as_str().unwrap_or_default()
                    ),
                    p.mute,
                ),
            },
        };
        Some(
            div()
                .id("new-workspace-ticket-preview")
                .text_detail()
                .text_color(color)
                .child(SharedString::from(text))
                .test_support(),
        )
    }
}

impl Render for NewWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let creating = self.creating.is_some();
        let this = cx.entity().downgrade();
        let repositories = {
            // A row per repository: taken or not (when there is a choice), and its base.
            let several = self.repositories.len() > 1;
            // The folder is the only repository: there is nothing to tell it from.
            let alone = only_at_root(&self.repositories);
            let rows: Vec<_> = self
                .repositories
                .clone()
                .into_iter()
                .map(|path| {
                    let taken = self.chosen.contains(&path);
                    let base = self.base_of(&path, window, cx);
                    let toggled = path.clone();
                    let chip = div()
                        .id(ElementId::Name(format!("new-workspace-take-{path}").into()))
                        .flex_none()
                        .w(px(140.))
                        .h(design::FIELD)
                        .px(space::SM)
                        .rounded(radius::CONTROL)
                        .border_1()
                        .flex()
                        .items_center()
                        .gap(space::SM)
                        .mono_code()
                        .when(several, |chip| chip.cursor_pointer())
                        // By shape as well as colour: a tick when it is taken.
                        .child(icon(if taken { Icon::Check } else { Icon::Plus }).size(px(12.)))
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(SharedString::from(repository_label(&self.project, &path))),
                        )
                        .when(several, |chip| {
                            chip.aria_label(SharedString::from(repository_label(
                                &self.project,
                                &path,
                            )))
                            .aria_selected(taken)
                            .presses(cx.listener(
                                move |this, _, _, cx| this.toggle_repository(&toggled, cx),
                            ))
                        });
                    let chip = selectable(chip, taken, move |d, hover, taken| {
                        d.bg(mix(p.hover.opacity(hover), p.card2, taken))
                            .border_color(mix(p.line2, p.focus_line, taken))
                            .text_color(mix(p.faint, p.text, taken))
                    });
                    // The chip's width and ink follow whether it names anything.
                    let named = fade(
                        ElementId::Name(format!("new-workspace-take-{path}-named").into()),
                        !alone,
                        PANEL,
                        window,
                        cx,
                    );
                    div()
                        .flex()
                        .items_start()
                        .child(
                            div()
                                .flex_none()
                                .overflow_hidden()
                                .w((px(140.) + space::SM) * named)
                                .pr(space::SM)
                                .opacity(named)
                                .when(named > 0., |d| d.child(chip)),
                        )
                        .child(div().flex_1().min_w_0().child(presence(
                            ElementId::Name(format!("new-workspace-base-{path}-block").into()),
                            taken,
                            input_frame(
                                ElementId::Name(format!("new-workspace-base-{path}").into()),
                                &base,
                                cx,
                            ),
                        )))
                })
                .collect();
            div()
                .id("new-workspace-repositories")
                .flex()
                .flex_col()
                .gap(space::SM)
                .children(rows)
        };
        let preview = self.preview_line(cx).map(IntoElement::into_any_element);
        let open = self.form.is_open();
        let modal = crate::dialogs::modal("new-workspace-modal", "New workspace", open, cx)
            .sentence("A branch of its own in each repository it takes.")
            .on_close(move |_, cx| {
                this.update(cx, |this, cx| this.close(cx)).ok();
            })
            .child(
                Field::new(
                    "new-workspace-name",
                    "Name",
                    input_frame("new-workspace-modal-name", &self.name, cx),
                )
                .error(self.error.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space::SM)
                    .child(
                        Field::new(
                            "new-workspace-ticket",
                            "Ticket",
                            input_frame("new-workspace-modal-ticket", &self.ticket, cx),
                        )
                        .optional(),
                    )
                    .children(preview),
            )
            .when(!self.repositories.is_empty(), |modal| {
                let label = if only_at_root(&self.repositories) {
                    "Base branch"
                } else {
                    "Repositories and their bases"
                };
                modal.child(changing("new-workspace-takes-block", label, move |label| {
                    Field::new("new-workspace-takes", label, repositories)
                        .hint("The base is the project's rule when left empty.")
                        .into_any_element()
                }))
            })
            .child(
                Field::new(
                    "new-workspace-branch",
                    "Branch",
                    input_frame("new-workspace-modal-branch", &self.branch, cx),
                )
                .optional()
                .hint("To resume a branch, name it."),
            )
            // One box per setup step at its default, unfolding with the dialog.
            .when(!self.steps.is_empty(), |modal| {
                let form = cx.entity().downgrade();
                modal.child(
                    div()
                        .id("new-workspace-steps")
                        .child(crate::teardown::boxes_of(
                            crate::teardown::Part::Setup,
                            "new-workspace",
                            &self.steps,
                            &self.steps_checked,
                            0,
                            move |index, _, cx| {
                                form.update(cx, |form, cx| form.toggle_step(index, cx)).ok();
                            },
                            cx,
                        ))
                        .test_support(),
                )
            })
            .action(
                Button::primary(
                    "create-workspace",
                    if creating { "Creating…" } else { "Create" },
                )
                .disabled(!self.has_name || creating)
                .on_click(cx.listener(|this, _, _, cx| this.create(cx))),
            );
        div().id("new-workspace-anchor").child(modal)
    }
}
