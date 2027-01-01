//! What the daemon tells, given to the parts it touches.

use crate::state::AgentState;
use std::collections::HashMap;

use gpui_design_system::{Toast, toast};
use gpui_kit::{App, AppContext as _, Context, Entity, Window};

use super::answers::refused_save;
use super::elsewhere::share_refused_toast;
use super::opener::is_address;
use super::pages::{of_a_page, of_this_machine_s_pages};
use super::settings::unread_words;
use super::top_bar::described;
use super::{Selection, Shell, now_ms};
use crate::actions::{Command, Outcome};
use crate::link::Update;
use crate::model::{Forged, LinkShown, Snapshot};
use crate::page::Page;
use crate::tree::{EndedNode, MachineNode, OwnLine, ProjectNode};

/// Has the row `node` say `project` as it is now, on the machines `homes`: GPUI Fast takes any
/// update of an entity for a change, so only what changed is touched.
fn say_project(
    node: &Entity<ProjectNode>,
    project: &crate::model::Project,
    homes: &[crate::model::Home],
    commands: usize,
    waits: bool,
    cx: &mut App,
) {
    if node.read(cx).commands() != commands {
        node.update(cx, |node, cx| node.set_commands(commands, cx));
    }
    if node.read(cx).mark().is_some() != waits {
        node.update(cx, |node, cx| node.set_waits(waits, cx));
    }
    let (title, apart) = (project.title(), project.apart.as_deref());
    if !node.read(cx).says(title, apart, homes) {
        node.update(cx, |node, cx| {
            node.set_look(title, apart, homes.to_vec(), cx)
        });
    }
}

impl Shell {
    /// For a scenario of the window: `update` comes as one of its links' would, taken at the next
    /// poll.
    #[cfg(feature = "test-support")]
    pub fn send_update(&self, update: Update) {
        let _ = self.sender.unbounded_send(update);
    }

    pub(super) fn apply(&mut self, update: Update, window: &mut Window, cx: &mut Context<Self>) {
        if self.answer_a_launch_shown(&update, window, cx) {
            return;
        }
        self.say_not_read(&update, cx);
        match update {
            Update::Machine { machine, update } => self.apply_of(machine, *update, window, cx),
            // This machine's: what fills its pages goes to them, wherever they wait.
            update if self.front.is_some() && of_this_machine_s_pages(&update) => {
                self.on_pages(None, cx, |shell, cx| shell.take(update, window, cx));
            }
            update => self.take(update, window, cx),
        }
    }

    /// What the machine of a launch a page shows in its launcher's page answered to what the page
    /// asked of it (its Stop, an answer, a picture): it goes to that page, as a local one's does,
    /// whichever machine's pages are in front. Whether it did.
    fn answer_a_launch_shown(
        &mut self,
        update: &Update,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (machine, outcome) = match update {
            Update::Machine { machine, update } => match update.as_ref() {
                Update::Done(outcome) => (Some(machine.as_str()), outcome),
                _ => return false,
            },
            Update::Done(outcome) => (None, outcome),
            _ => return false,
        };
        let (Outcome::Stopped { session, .. }
        | Outcome::QuestionAnswered { session, .. }
        | Outcome::ImageRead { session, .. }
        | Outcome::Answered { session, .. }
        | Outcome::RequestShown { session, .. }
        | Outcome::Allowing { session, .. }
        | Outcome::LineChecked { session, .. }
        | Outcome::LineStarted { session, .. }) = outcome
        else {
            return false;
        };
        // What answers a request goes to the page that holds it, shown or not.
        let request = matches!(
            outcome,
            Outcome::Answered { .. } | Outcome::Allowing { .. } | Outcome::RequestShown { .. }
        );
        let Some(page) = self
            .open_pages()
            .chain(self.kept_pages.values())
            .find(|page| {
                let page = page.read(cx);
                page.shows_launch(machine, session)
                    || (request && page.watches_launch(machine, session))
            })
            .cloned()
        else {
            return false;
        };
        let key = |number| crate::session::RequestKey {
            origin: crate::session::Origin::Machine(machine.map(str::to_owned)),
            number,
        };
        match outcome.clone() {
            Outcome::Stopped { refused, .. } => {
                page.update(cx, |page, cx| page.stop_answered(refused, cx));
            }
            Outcome::LineChecked { ask, read, .. } => {
                page.update(cx, |page, cx| page.line_checked(ask, read, cx));
            }
            Outcome::LineStarted { ask, started, .. } => {
                page.update(cx, |page, cx| page.line_started(ask, started, cx));
            }
            Outcome::QuestionAnswered {
                session,
                seq,
                delivery,
                refused,
            } => {
                if refused.is_none() {
                    crate::question_card::answers_sent(&session, seq, delivery, cx);
                }
                page.update(cx, |page, cx| {
                    page.question_answered(seq, refused, window, cx)
                });
            }
            Outcome::ImageRead { name, image, .. } => {
                page.update(cx, |page, cx| page.picture_read(name, image, cx));
            }
            Outcome::Answered {
                number,
                decision,
                refused,
                ..
            } => {
                let key = key(number);
                page.update(cx, |page, cx| page.answered(key, decision, refused, cx));
            }
            Outcome::RequestShown { number, text, .. } => {
                let key = key(number);
                page.update(cx, |page, cx| page.request_shown(key, text, cx));
            }
            Outcome::Allowing {
                number,
                at,
                step,
                why,
                ..
            } => {
                let key = key(number);
                page.update(cx, |page, cx| page.allowing(key, at, step, why, cx));
            }
            _ => {}
        }
        true
    }

    /// An update of another machine's connections: what its pages asked fills its pages only,
    /// and a read of it is kept for its projects' pages. Its link's own words (cut, not
    /// answering, its events) are no news of this machine's daemon.
    fn apply_of(
        &mut self,
        machine: String,
        update: Update,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // What the window keeps (drafts, even of another machine's sessions, and folds), its
        // appearance and its build are asked of this machine's daemon whichever page asks: no
        // word of that machine.
        let here = matches!(
            &update,
            Update::Done(
                Outcome::Draft { .. }
                    | Outcome::DraftWritten { .. }
                    | Outcome::WindowKept { .. }
                    | Outcome::Appearance { .. }
                    | Outcome::Update { .. }
                    | Outcome::Tunnel(_)
            )
        );
        // Its link's own words (cut, waiting), and what this machine keeps of its sessions, are
        // no answer of that machine.
        let link_s = matches!(
            &update,
            Update::Disconnected(..)
                | Update::StoreUpdating(_)
                | Update::Finishing(_)
                | Update::NotAnswering(_)
                | Update::Session {
                    update: crate::session_link::SessionUpdate::Ghost(_),
                    ..
                }
        );
        if !here && !link_s && self.front.as_deref() == Some(machine.as_str()) {
            self.heard(cx);
        }
        match update {
            Update::Snapshot(read, _) => self.copied(machine, read, window, cx),
            Update::Bell(read) => self.bell_read(machine, read, cx),
            Update::EndedThere(read) => self.ended_read(machine, read, window, cx),
            Update::UpdateShown(shown) => self.machines.update(cx, |section, cx| {
                section.update_told(&machine, &shown, cx);
            }),
            Update::BotChanged(id) => self.bot_changed(&id, cx),
            Update::NotReadThere(ids) => {
                for id in ids {
                    self.marked_there.remove(&(machine.clone(), id));
                }
            }
            Update::Session { .. } => self.take(update, window, cx),
            // A link one of its sessions showed is offered as one of this machine's is.
            Update::Link(link) => self.linked(link, Some(machine), cx),
            // What fills its pages (its answers, its events) goes to them, wherever they wait.
            update if of_this_machine_s_pages(&update) => {
                self.on_pages(Some(machine), cx, |shell, cx| {
                    shell.take(update, window, cx)
                })
            }
            _ => {}
        }
    }

    fn take(&mut self, update: Update, window: &mut Window, cx: &mut Context<Self>) {
        match update {
            // What a page of a machine no longer in front asked: its page is gone. A project's
            // settings are made again with that machine, since they missed this answer.
            Update::Done(outcome)
                if !self.pages_shown()
                    && of_a_page(&outcome)
                    && !self.for_the_dialog(&outcome, cx) =>
            {
                self.project_settings = None;
                if let Some((_, said, why)) = refused_save(&outcome) {
                    toast(Toast::failure(said).detail(why), cx);
                }
            }
            // Another machine's alone, said of it ([`Shell::apply_of`]).
            Update::Machine { .. }
            | Update::Bell(_)
            | Update::EndedThere(_)
            | Update::NotReadThere(_) => {}
            Update::Machines(news) => self.machines_news(*news, window, cx),
            Update::Closed {
                machine,
                agent,
                refused,
            } => self.closed(machine, agent, refused, window, cx),
            Update::Disconnected(..) => {
                self.set_online(false, cx);
                self.set_updating(false, cx);
                self.set_finishing(false, cx);
                self.waiting_for_the_daemon(false, cx);
                self.texts_due = true;
            }
            Update::StoreUpdating(_) => {
                self.set_online(false, cx);
                self.set_updating(true, cx);
                self.set_finishing(false, cx);
                self.waiting_for_the_daemon(false, cx);
                self.texts_due = true;
            }
            Update::Finishing(_) => {
                self.set_online(false, cx);
                self.set_updating(false, cx);
                self.set_finishing(true, cx);
                self.waiting_for_the_daemon(false, cx);
                self.texts_due = true;
            }
            Update::NotAnswering(since) => self
                .main
                .update(cx, |main, cx| main.set_not_answering(since, cx)),
            // The link subscribed to the events before it read: an edit made before that is in
            // what the pages read, not in the events, so they read it again.
            Update::Snapshot(snapshot, _) => {
                self.set_online(true, cx);
                self.set_updating(false, cx);
                self.set_finishing(false, cx);
                self.waiting_for_the_daemon(false, cx);
                self.main.update(cx, |main, cx| main.set_read(cx));
                if !std::mem::replace(&mut self.following, true) {
                    self.tell_window_presence(window);
                }
                self.read = Some(snapshot.clone());
                self.settle_work_chosen();
                let snapshot = self.with_elsewhere(snapshot, cx);
                self.show(snapshot, window, cx);
                self.sync_bots(window, cx);
                self.reopen_now(window, cx);
                if std::mem::take(&mut self.texts_due) {
                    self.read_texts(cx);
                }
            }
            Update::Kept(folds, arrangement, drafts, hidden, hidden_bots) => {
                let by_machine = folds.by_machine;
                let projects = std::mem::replace(&mut self.hidden, hidden) != self.hidden;
                let bots_before = std::mem::replace(&mut self.hidden_bots, hidden_bots);
                let bots = bots_before != self.hidden_bots;
                let hid = projects || bots;
                self.starts = folds.starts.clone();
                self.rails = folds.rails.clone();
                self.rail_sections = folds.sections.clone();
                self.folded_asks = folds.asks.clone();
                cx.set_global(crate::limit_bar::ClosedLimits(folds.limits.clone()));
                let (own, projects_open) = (folds.sessions_open, folds.projects_open);
                self.sidebar.update(cx, |sidebar, cx| {
                    sidebar.set_sections_open(
                        own.unwrap_or(true),
                        projects_open.unwrap_or(true),
                        cx,
                    )
                });
                self.list_as_kept(folds.closed, window, cx);
                if !std::mem::replace(&mut self.kept_read, true) {
                    self.page_as_kept(folds.page.clone());
                    self.reopen_now(window, cx);
                }
                self.kept = folds;
                // A bot's rail waits for it to draw its sections.
                for page in self.open_pages().cloned().collect::<Vec<_>>() {
                    let rail = page.read(cx).rail().clone();
                    rail.update(cx, |_, cx| cx.notify());
                }
                // What the daemon keeps of how the projects are shown comes after the first rows.
                // It is read once, as the window opens: another window's later changes are seen by
                // the windows opened after them.
                self.arrangement_kept = arrangement;
                let now = self.arrangement_now();
                let moved = std::mem::replace(&mut self.arrangement, now) != self.arrangement;
                if std::mem::replace(&mut self.by_machine, by_machine) != by_machine || hid {
                    self.rearrange(window, cx);
                    self.hidden_changed(window, cx);
                    self.leave_newly_hidden_bot(&bots_before, window, cx);
                } else if moved {
                    self.show_arrangement(cx);
                }
                self.keep_arrangement();
                self.listed_drafts = drafts;
                self.say_drafts(cx);
            }
            Update::Done(outcome) => self.done(outcome, window, cx),
            Update::Providers(read, providers) => self.set_providers(read, providers, cx),
            Update::TextChanged { judge: true, .. } => self.actions.send(Command::JudgeRead),
            Update::AboutChanged => self.actions.send(Command::AboutRead),
            Update::SharedChanged => self.actions.send(Command::AllSettingsRead),
            Update::DeveloperChanged => {
                self.actions.send(Command::DeveloperRead);
                self.actions.send(Command::TimingsFollow);
            }
            Update::FindingsChanged => {
                self.actions.send(Command::FindingsRead);
                self.actions.send(Command::FindingsIssuesRead);
            }
            Update::UpdateShown(shown) => self.update_shown(&shown, cx),
            Update::WhatsNewShown(shown) => self.whats_new_shown(&shown, cx),
            Update::ToolResultsChanged => self.actions.send(Command::ToolResultsRead),
            // A machine's own setting changed: whether it follows all machines is read too.
            Update::CompactionChanged => {
                self.actions.send(Command::CompactionRead);
                self.actions.send(Command::AllSettingsRead);
            }
            Update::SessionsChanged => {
                self.actions.send(Command::SessionsRead);
                self.actions.send(Command::AllSettingsRead);
            }
            Update::VaultChanged => self.actions.send(Command::Vault),
            Update::KeysChanged => self.actions.send(Command::FeatureKeys),
            Update::BotChanged(id) => self.bot_changed(&id, cx),
            Update::BotTouched(id) => self.bot_touched(&id, cx),
            Update::ProgramSignIn { login, state, why } => {
                let section = self.settings.read(cx).sign_in().clone();
                section.update(cx, |section, cx| section.changed(&login, &state, why, cx));
            }
            Update::SignIn { said, name, why } => {
                let section = self.settings.read(cx).connections().clone();
                section.update(cx, |section, cx| {
                    section.sign_in_said(&said, &name, why, cx)
                });
            }
            Update::ShareRefused {
                name,
                why,
                answered,
                kept_here,
            } => gpui_design_system::toast(
                share_refused_toast(&name, &why, answered, kept_here.as_deref()),
                cx,
            ),
            Update::ServicesChanged => {
                let services = self.settings.read(cx).services().read(cx);
                let shown = self.main.read(cx).services_page().is_some() || services.in_settings();
                if self.pages_shown() && shown {
                    self.actions.send(Command::Services);
                }
            }
            // A default that changed changes the folder every project shows, so the open
            // project's section reads again too.
            Update::WorkspacesFolderChanged { project } => {
                self.actions.send(Command::WorkspacesFolderRead {
                    project: project.clone(),
                });
                if project.is_none() {
                    self.actions.send(Command::AllSettingsRead);
                }
                if let Some(open) = self
                    .project_settings
                    .as_ref()
                    .map(|page| page.read(cx).name())
                    && project.as_deref().is_none_or(|name| name != open)
                {
                    self.actions.send(Command::WorkspacesFolderRead {
                        project: Some(open.to_owned()),
                    });
                }
            }
            Update::NotificationSettingsChanged => {
                self.actions.send(Command::NotificationSettingsRead)
            }
            Update::AppearanceChanged => self.ask_appearance(None),
            Update::Extensions => {
                self.extensions
                    .update(cx, |registry, cx| registry.changed(cx));
                let connections = self.settings.read(cx).connections().clone();
                connections.update(cx, |section, cx| section.read(cx));
            }
            Update::Forged(forged) => self.forged(forged, cx),
            Update::News(news) => self.news(news, cx),
            Update::Link(link) => self.linked(link, None, cx),
            Update::Rang(rang) => self.rang(rang, window, cx),
            Update::Prompted(agent) => self.spoke(&agent),
            // A bot's face alone: that bot's face changes, nothing is read again.
            Update::BotFace(face) => {
                let its = |bot: &&mut crate::model::Bot| {
                    bot.id == face.bot
                        && bot.machine == face.machine
                        && ((bot.expression.as_deref(), bot.unread_since)
                            != (Some(face.expression.as_str()), face.unread_since)
                            || bot.last != face.last)
                };
                let set = |bot: &mut crate::model::Bot| {
                    bot.expression = Some(face.expression.clone());
                    bot.unread_since = face.unread_since;
                    bot.last = face.last.clone();
                };
                // In the last read too, which the next news of the machines shows again: it would
                // else put back the face of before, for a page opened then to show (#2317).
                if let Some(bot) = (self.read.as_mut()).and_then(|r| r.bots.iter_mut().find(its)) {
                    set(bot);
                }
                if let Some(bot) = self.snapshot.bots.iter_mut().find(its) {
                    set(bot);
                    self.sync_bots(window, cx);
                }
            }
            Update::BotReaction(reaction) => crate::bots::say_reaction(reaction, cx),
            Update::Routines { project } => {
                if let Some(routines) = self.project_routines_of(&project, cx) {
                    routines.update(cx, |routines, cx| routines.changed(cx));
                }
                // A bot's settings open list its routines as they are now.
                if let Some(id) = self.bot_settings.read(cx).bot_id().map(str::to_owned) {
                    let machine = self.snapshot.bot(&id).and_then(|bot| bot.machine.clone());
                    self.ask_bot(
                        "routine.list",
                        serde_json::json!({}),
                        crate::bots::Then::Routines(id),
                        machine,
                        cx,
                    );
                }
            }
            Update::Memory {
                name,
                project,
                data,
            } => self.memory_changed(&name, project.as_deref(), &data, cx),
            // Another machine's page of a project of that name may be shown.
            Update::Items { .. } if !self.pages_shown() => {}
            Update::Items { project, item } => {
                if let Some(page) = self.main.read(cx).progress_page(cx)
                    && page.read(cx).project() == project
                {
                    page.update(cx, |page, cx| page.changed(cx));
                }
                if let Some(items) = self.project_items_of(&project, cx) {
                    items.update(cx, |items, cx| items.changed(item, cx));
                }
            }
            Update::Work { .. } if !self.pages_shown() => {}
            Update::Work { project } => {
                if let Some(work) = self.work_of(&project, cx) {
                    work.update(cx, |work, cx| work.read(cx));
                }
            }
            Update::TextChanged { project, .. } => {
                // A project's editor shows the global rules above its own.
                if project.is_none()
                    && let Some(open) = self
                        .project_settings
                        .as_ref()
                        .map(|page| page.read(cx).name().to_owned())
                {
                    self.actions.send(Command::RulesRead {
                        project: Some(open),
                    });
                }
                // The bots' text follows the sessions' until they have one.
                if project.is_none() && self.selected == Some(Selection::Settings) {
                    self.settings
                        .clone()
                        .update(cx, |page, cx| page.read_bots(cx));
                }
                self.actions.send(Command::RulesRead { project })
            }
            // The open page's link and those of the other machines' pages kept are listened to:
            // what an older one sends is dropped.
            Update::Session { token, update } => {
                let page = self
                    .open_pages()
                    .chain(self.kept_pages.values())
                    .find(|page| page.read(cx).takes(token))
                    .cloned();
                // The page drawn takes its own, held or not: a page drawn is never deaf.
                let page = page.or_else(|| {
                    let shown = self.main.read(cx).session_page().cloned()?;
                    shown.read(cx).takes(token).then(|| {
                        self.hold_shown_page(cx);
                        shown
                    })
                });
                match page {
                    Some(page) => page.update(cx, |page, cx| page.apply(token, update, cx)),
                    // Late words of a link whose page is gone are expected; a page that still
                    // shows its conversation and gets nothing is not: the log tells them apart.
                    None => self.log.info(format!(
                        "an update no page takes was dropped: {} (link {token})",
                        update.kind()
                    )),
                }
            }
        }
    }

    /// Brings every row up to `snapshot`, creating and dropping rows as needed. A row whose data
    /// did not change is not drawn again.
    pub(super) fn show(&mut self, snapshot: Snapshot, window: &mut Window, cx: &mut Context<Self>) {
        let now = now_ms();
        let this = cx.entity().downgrade();
        // A hidden project keeps its rows and its sessions' (a notification still opens its
        // session): it is only not put in the sidebar, whose list folds its row away. One where
        // something waits for the user is there until it is answered: nothing else would say it.
        let waits = snapshot.projects_that_need_the_user();
        let hidden: Vec<String> = (self.hidden.iter())
            .filter(|name| !waits.contains(*name))
            .cloned()
            .collect();
        let mut projects = HashMap::new();
        let mut sessions = HashMap::new();
        let mut project_nodes = Vec::new();
        // A workspace that is gone takes its pull request with it, each checked against its own
        // machine's list: another machine's that was never read keeps its own (#1271).
        let copies = &self.copies;
        self.pulls
            .retain(|(machine, project, name), _| match machine {
                None => snapshot.workspace(project, name).is_some(),
                Some(machine) => copies
                    .get(machine)
                    .and_then(|copy| copy.read.as_ref())
                    .is_none_or(|read| read.workspace(project, name).is_some()),
            });
        let grouped = self.by_machine && snapshot.homes.len() > 1;
        let mut section_nodes = Vec::new();
        let mut sections = HashMap::new();
        let mut machine_projects = HashMap::new();
        let mut gone = HashMap::new();
        // The user's own sessions, of every project, in one flat list: those of a hidden project
        // are hidden with it.
        let summaries = crate::leads::summaries_of(&snapshot);
        let own = snapshot.own_sessions(&hidden);
        let rows = self.session_rows(own.iter().copied(), &snapshot.homes, &mut sessions, now, cx);
        described(&own, &rows, &summaries, cx);
        let mut lines = Vec::new();
        if grouped {
            for home in &snapshot.homes {
                let its = own.iter().zip(&rows);
                let mut its = its
                    .filter(|(session, _)| snapshot.machine_of(session) == home.machine)
                    .map(|(_, row)| OwnLine::Session(row.clone()))
                    .peekable();
                if its.peek().is_some() {
                    lines.push(OwnLine::Machine(home.clone()));
                    lines.extend(its);
                }
            }
        } else {
            lines.extend(rows.into_iter().map(OwnLine::Session));
        }
        let list = self.sidebar.read(cx).own().clone();
        if list.read(cx).rows() != lines {
            list.update(cx, |list, cx| list.set(lines, cx));
            // Its heading counts them.
            self.sidebar.update(cx, |_, cx| cx.notify());
        }
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.measure_own(cx));
        // Whether one of them waits for the user in `project`, on `machine` alone or on any.
        let waits_in = |project: &str, machine: Option<&str>| {
            own.iter().any(|session| {
                session.project == project
                    && session.mark == Some(AgentState::NeedsYou)
                    && machine.is_none_or(|machine| snapshot.machine_of(session) == machine)
            })
        };
        if grouped {
            // One section for each machine, each with the projects it has.
            for home in &snapshot.homes {
                let mut nodes = Vec::new();
                let mut hid = 0;
                for project in snapshot
                    .projects
                    .iter()
                    .filter(|project| project.homes.iter().any(|h| h.machine == home.machine))
                {
                    let key = (project.name.clone(), home.machine.clone());
                    let node = self.machine_projects.remove(&key).unwrap_or_else(|| {
                        let this = this.clone();
                        let (name, machine) = key.clone();
                        cx.new(|cx| ProjectNode::new(name, Some(machine), this, cx))
                    });
                    // Its commands run on the machine this was read from.
                    let commands =
                        match snapshot.this_machine.as_deref() == Some(home.machine.as_str()) {
                            true => project.commands,
                            false => 0,
                        };
                    let waits = waits_in(&project.name, Some(&home.machine));
                    say_project(
                        &node,
                        project,
                        std::slice::from_ref(home),
                        commands,
                        waits,
                        cx,
                    );
                    match hidden.contains(&project.name) {
                        true => hid += 1,
                        false => nodes.push(node.clone()),
                    }
                    machine_projects.insert(key, node);
                }
                if snapshot.homes.first() == Some(home) {
                    for (key, node) in self.unconfigured_nodes(&snapshot, Some(&home.machine), cx) {
                        nodes.push(node.clone());
                        gone.insert(key, node);
                    }
                }
                let nodes_empty = nodes.is_empty();
                let section = self.sections.remove(&home.machine).unwrap_or_else(|| {
                    let this = this.clone();
                    let open = self
                        .kept
                        .machines
                        .get(&home.machine)
                        .copied()
                        .unwrap_or(true);
                    let home = home.clone();
                    cx.new(|cx| MachineNode::new(home, this, open, cx))
                });
                if section.read(cx).home() != home || section.read(cx).projects(cx) != nodes {
                    section.update(cx, |section, cx| section.set(home.clone(), nodes, cx));
                }
                // A machine whose projects are all hidden has no section: it folds away with them.
                if !(nodes_empty && hid > 0) {
                    section_nodes.push(section.clone());
                }
                sections.insert(home.machine.clone(), section);
            }
        } else {
            for project in &snapshot.projects {
                let node = self.projects.remove(&project.name).unwrap_or_else(|| {
                    let name = project.name.clone();
                    let this = this.clone();
                    cx.new(|cx| ProjectNode::new(name, None, this, cx))
                });
                let waits = waits_in(&project.name, None);
                say_project(&node, project, &project.homes, project.commands, waits, cx);
                if !hidden.contains(&project.name) {
                    project_nodes.push(node.clone());
                }
                projects.insert(project.name.clone(), node);
            }
            // The projects with no file go after the user's own list, to be removed.
            for (key, node) in self.unconfigured_nodes(&snapshot, None, cx) {
                project_nodes.push(node.clone());
                gone.insert(key, node);
            }
        }
        self.machine_projects = machine_projects;
        self.gone = gone;
        self.grouped = grouped;
        self.bots_view(snapshot.homes.clone(), cx);
        for section in self.sections.values().cloned().collect::<Vec<_>>() {
            if !section.read(cx).projects(cx).is_empty() {
                section.update(cx, |section, cx| {
                    section.set(section.home().clone(), Vec::new(), cx)
                });
            }
        }
        self.sections = sections;
        // The ended sessions leave their places for one folded group at the foot of the others.
        let mut ended = snapshot.ended_sessions();
        ended.retain(|session| !self.hidden.contains(&session.project));
        let rows = self.session_rows(
            ended.iter().copied(),
            &snapshot.homes,
            &mut sessions,
            now,
            cx,
        );
        // A machine whose ended sessions are not listed is said by the group, rows or none.
        let present = !rows.is_empty() || !self.unlisted.is_empty();
        if self.ended.is_none() && present {
            let open = self.kept.ended.unwrap_or(false);
            self.ended = Some(cx.new(|cx| EndedNode::new(this.clone(), open, cx)));
        }
        if let Some(group) = self.ended.clone() {
            if !group.read(cx).holds(&rows, cx) {
                group.update(cx, |group, cx| group.set(rows, cx));
            }
            self.sidebar
                .update(cx, |sidebar, cx| sidebar.set_ended(group, present, cx));
        }
        self.say_unlisted(cx);
        self.bots_sessions(&snapshot, &summaries, &mut sessions, now, cx);
        // What an agent launched has no row of the sidebar (#1537), nor a routine's run (#1893),
        // but a row all the same, never drawn: its state, for its page opened from its launcher's
        // panel, the Routines tab, a link or a notification.
        let launched: Vec<&crate::model::Session> = snapshot
            .sessions
            .iter()
            .chain(&snapshot.elsewhere)
            .filter(|s| {
                (snapshot.launched(s) || snapshot.kept_by_routine(s))
                    && !sessions.contains_key(&s.id)
            })
            .collect();
        self.session_rows(
            launched.into_iter(),
            &snapshot.homes,
            &mut sessions,
            now,
            cx,
        );
        match grouped {
            true => {
                // The user's list folds away as it was, and its rows come back when it does: the
                // nodes stay, the projects that are gone from them.
                self.projects
                    .retain(|name, _| snapshot.projects.iter().any(|p| &p.name == name));
            }
            false => self.projects = projects,
        }
        self.sessions = sessions;
        let offered = snapshot.homes.len() > 1;
        let sidebar = self.sidebar.read(cx);
        // First, so that the rows below are taken (or kept, while shown by machine).
        if sidebar.is_by_machine() != grouped
            || sidebar.offers_grouping() != offered
            || !sidebar.has_menu()
        {
            self.sidebar.update(cx, |sidebar, cx| {
                sidebar.set_arrangement(grouped, offered, cx)
            });
        }
        let names: Vec<String> = snapshot
            .projects
            .iter()
            .map(|p| p.name.clone())
            .filter(|name| !hidden.contains(name))
            .collect();
        let arranged = self.arranged_rows(&names, &self.projects, cx);
        self.sidebar_changed(cx);
        // GPUI Fast takes any update for a change: touch the list only when it did.
        if !grouped && self.sidebar.read(cx).projects() != project_nodes {
            self.sidebar
                .update(cx, |sidebar, cx| sidebar.set_projects(project_nodes, cx));
        }
        if !grouped && self.sidebar.read(cx).arranged() != &arranged {
            self.sidebar
                .update(cx, |sidebar, cx| sidebar.set_arranged(arranged, cx));
        }
        if self.sidebar.read(cx).limits() != snapshot.limits {
            let limits = snapshot.limits.clone();
            self.sidebar
                .update(cx, |sidebar, cx| sidebar.set_limits(limits, cx));
        }
        if self.sidebar.read(cx).sections() != section_nodes {
            self.sidebar
                .update(cx, |sidebar, cx| sidebar.set_sections(section_nodes, cx));
        }

        // The forms in front are another machine's while one is: its own read keeps them.
        if self.front.is_none() {
            self.forms
                .retain(|name, _| snapshot.projects.iter().any(|p| &p.name == name));
        }
        // A bot's page is a conversation too: its composer and its dock are kept as a session's.
        let in_list = |id: &String| {
            snapshot.sessions.iter().any(|s| &s.id == id)
                || snapshot.elsewhere.iter().any(|s| &s.id == id)
                || snapshot.bots.iter().any(|bot| {
                    // Another machine's bot's composer is kept under its id there.
                    &bot.id == id
                        || bot.machine.as_ref().is_some_and(|machine| {
                            crate::model::elsewhere_id(machine, &bot.id) == *id
                        })
                })
        };
        // Listed, a session just started is a session as any other.
        if self.just_started.as_ref().is_some_and(|s| in_list(&s.row)) {
            self.just_started = None;
        }
        let just = self.just_started.as_ref().map(|s| s.row.clone());
        let listed = |id: &String| in_list(id) || just.as_ref() == Some(id);
        self.replies.retain(|id, _| listed(id));
        self.docks.retain(|id, _| listed(id));
        self.kept_pages.retain(|id, _| listed(id));
        let edited = snapshot.project_changes != self.snapshot.project_changes;
        let desktop_why = snapshot.desktop_why.clone();
        self.settings
            .update(cx, |page, cx| page.set_desktop(desktop_why, cx));
        // Its Projects lists them.
        if self.snapshot.projects != snapshot.projects
            && let Some(page) = self.settings_on(&None)
        {
            page.update(cx, |_, cx| cx.notify());
        }
        self.snapshot = snapshot;
        self.say_fleet(cx);
        self.highlight(cx);
        // A session detached from its pilot: its open page stops saying who led it.
        if let Some(page) = self.session_page.clone()
            && let Some(found) = self.snapshot.session(page.read(cx).id())
            && !page.read(cx).says_by(&found.started_by, &found.led_by)
        {
            let (started_by, led_by) = (found.started_by.clone(), found.led_by.clone());
            page.update(cx, |page, cx| page.set_by(started_by, led_by, cx));
        }
        // A session blocked by someone else, or no longer: its open page's Workspace section says it.
        if let Some(page) = self.session_page.clone()
            && let Some(found) = self.snapshot.session(page.read(cx).id())
            && page.read(cx).blocked() != found.blocked.as_ref()
        {
            let blocked = found.blocked.clone();
            page.update(cx, |page, cx| page.set_blocked(blocked, cx));
        }
        // What the open session is about changed: its page says it.
        if let Some(page) = self.session_page.clone()
            && let Some(found) = self.snapshot.session(page.read(cx).id())
            && page.read(cx).subject() != found.subject.as_ref()
        {
            let subject = found.subject.clone();
            page.update(cx, |page, cx| page.set_subject(subject, cx));
        }
        // What the sessions the open one leads do changed: its Agents say it. A session of
        // another machine is known here by its row's id, its page by its id there.
        if let Some(page) = self.session_page.clone() {
            let agent = page.read(cx).id().to_owned();
            let id = match &self.selected {
                Some(Selection::Session(row)) if self.agent_of(row) == agent => row.clone(),
                _ => agent,
            };
            let led = self.led_lines_of(&id);
            if page.read(cx).led() != led.as_slice() {
                page.update(cx, |page, cx| page.set_leads(led, cx));
            }
        }
        // A child launched here by an agent of another machine is a row of its launcher's page.
        self.share_remote_agents(cx);
        // The sessions on other machines are found there, not here: they are not in `sessions`.
        let read = self.snapshot.clone();
        let (hidden, bots) = (self.hidden.clone(), self.hidden_bots.clone());
        self.switcher.update(cx, |switcher, cx| {
            switcher.set_snapshot(&read, &hidden, &bots, cx)
        });
        self.ring(cx);

        self.reshow(window, cx);
        self.read_bot_sessions(cx);
        self.open_run_read(window, cx);
        // A project's file was edited (by hand, or by the command line): its repositories as the
        // page shows them may no longer be.
        if edited && let Some(page) = self.main.read(cx).project_page().cloned() {
            let section = page.read(cx).repositories().clone();
            section.update(cx, |section, cx| section.read(cx));
        }
        if edited && let Some(page) = self.project_settings.clone() {
            let section = page.read(cx).repositories().clone();
            section.update(cx, |section, cx| section.read(cx));
        }
    }

    /// What was open is shown as it is now; the first project opens when nothing is.
    pub(super) fn reshow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.say_no_bot(cx);
        self.leave_a_project_gone(window, cx);
        self.show_awaited(window, cx);
        match self.selected.clone() {
            None => {
                if let Some(first) = self.first_shown() {
                    self.select(Selection::Project(first), window, cx);
                }
            }
            Some(selection) => {
                let page = self.page_of(&selection, cx);
                // Gone, it is not left as a page that is not known (#1579).
                if page == Page::Empty
                    && let Some(to) = self.landing(&selection, cx)
                {
                    return self.land(to, window, cx);
                }
                if self.main.read(cx).page() != &page || self.under_changed(&page, cx) {
                    self.show_page(page, window, cx);
                }
                self.say_reading(cx);
                self.refresh_project(cx);
            }
        }
    }

    /// While a project's page of another machine waits for that machine's first read, its pane
    /// says it is reading, never another machine's values.
    pub(super) fn say_reading(&mut self, cx: &mut Context<Self>) {
        // A project's settings wait for no read of the machine when its list of projects has the
        // project: their sections load as here. A project it does not list yet (just added) is
        // read from the machine itself.
        let project_page = match &self.selected {
            Some(Selection::Project(_)) => true,
            Some(selection @ Selection::ProjectSettings(_)) => !self.listed_there(selection, cx),
            _ => false,
        };
        let reading = project_page
            && self
                .front
                .as_ref()
                .is_some_and(|front| self.copies.get(front).is_none_or(|c| c.read.is_none()));
        self.main
            .update(cx, |main, cx| main.set_reading(reading, cx));
    }

    /// A ticket or a pull request an agent changed: its session's row is marked, unless the
    /// session is the one open, where it is in sight.
    fn forged(&mut self, forged: Forged, cx: &mut Context<Self>) {
        let session = self.snapshot.root_of(&forged.agent);
        if self.selected == Some(Selection::Session(session.clone())) {
            return;
        }
        self.news.insert(session, unread_words(&forged.said));
        self.ring(cx);
    }

    /// An agent handed the user a link: a toast offers it with an Open button, unless the session's
    /// conversation is on screen, where its card is. Links shared in a row are one toast, which
    /// counts them while it is on screen. Nothing opens until the click. `machine` is the one whose
    /// session showed it (`None`: this one): its toast opens it there, by the route its card takes.
    fn linked(&mut self, link: LinkShown, machine: Option<String>, cx: &mut Context<Self>) {
        let session = self.snapshot.root_of(&link.agent);
        // On screen is the conversation of the agent itself: a sub-agent's link, while the
        // root's conversation is shown, is not in sight.
        let on_screen = matches!(self.selected, Some(Selection::Session(_)))
            && self.pages_machine() == machine
            && self
                .session_page
                .as_ref()
                .is_some_and(|page| page.read(cx).shown() == link.agent);
        let sharing = self.sharing.entry(link.agent.clone()).or_default();
        if on_screen {
            sharing.end();
            return;
        }
        let mut key = format!("links-{}-{}", link.agent, sharing.row);
        if !sharing.links.is_empty() && !gpui_design_system::toast::shown(&key, cx) {
            sharing.end();
            key = format!("links-{}-{}", link.agent, sharing.row);
        }
        sharing.links.push(link);
        let shell = cx.entity().downgrade();
        let toast = match sharing.links.as_slice() {
            [only] => {
                let target = only.target.clone();
                let video = crate::shown_files::is_video(&target);
                let sent = video || crate::links_card::is_picture(&target);
                let link = crate::conversation::ShownLink {
                    title: only.title.clone(),
                    whence: only.whence.clone(),
                    target: target.clone(),
                    agent: only.agent.clone(),
                    seq: only.seq,
                    folder: only.folder,
                    program: only.program,
                    fragment: None,
                    machine: only.machine.clone(),
                };
                let there = machine.clone();
                let opens = move |window: &mut Window, cx: &mut App| {
                    crate::tunnels::open_link_then(&link, there.clone(), window, cx, |_| {})
                };
                // A file may be on another machine than the session that shows it.
                let of = only.machine.clone().or_else(|| machine.clone());
                match of.filter(|_| !is_address(&target)) {
                    // A picture or a video of another machine: that machine sends a copy.
                    Some(machine) if sent => {
                        let kind = if video { "video" } else { "picture" };
                        gpui_design_system::Toast::success(format!(
                            "The agent shares a {kind} of {machine}: {}",
                            only.name()
                        ))
                        .action(if video { "Play" } else { "Open" }, opens)
                    }
                    // Any other file of another machine opens as its line of the card does.
                    Some(machine) => gpui_design_system::Toast::success(format!(
                        "The agent shares a file of {machine}: {target}"
                    ))
                    .action("Open", opens),
                    None => gpui_design_system::Toast::success(format!(
                        "The agent shares a link: {}",
                        only.name()
                    ))
                    .action("Open", opens),
                }
            }
            shared => gpui_design_system::Toast::success(format!(
                "The agent shares {} links",
                shared.len()
            ))
            .action("Show", move |window, cx| {
                shell
                    .update(cx, |shell, cx| {
                        shell.open(Selection::Session(session.clone()), window, cx)
                    })
                    .ok();
            }),
        };
        gpui_design_system::toast(toast.keyed(key), cx);
    }
}
