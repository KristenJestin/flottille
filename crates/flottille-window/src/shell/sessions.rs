//! A session's page: made, given its drafts, its actions, and one started from the window.

use crate::state::{AgentState, Status};

use flottille_protocol::usage_limits::Room;
use gpui_kit::{App, AppContext as _, Context, Entity, Modifiers, Window};

use super::{STARTING, Selection, Shell, Starting};
use crate::actions::{Actions, Command, Reading};
use crate::composer::Choice;
use crate::kept::DraftKey;
use crate::model::Place;
use crate::page::Page;
use crate::session::{Chose, Opened, Reply, SessionPage};
use crate::session_link::PullRequest;

/// The title of a session being started, as the daemon gives one before its agent names it: the
/// first line of its message.
fn title_of(message: &str) -> String {
    message
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("New session")
        .to_owned()
}

/// A session the daemon started that its list does not have yet.
pub(super) struct JustStarted {
    pub(super) row: String,
    pub(super) title: String,
    pub(super) project: String,
    pub(super) place: Place,
    pub(super) status: Entity<Status>,
}

/// Where a session of a project starts, and so which machine's page of it opens (#1266).
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Start {
    /// On this machine (`None`) or another.
    On(Option<String>),
    /// Several machines can, this one cannot: the start asks which, on the page of `page`.
    Ask {
        page: Option<String>,
        machines: Vec<String>,
    },
    /// This machine lacks the project and none of the row's machines is there to start it: it
    /// starts nowhere else, whatever another machine's project is called (#1439).
    Nowhere { machines: Vec<String> },
}

/// What quotes the selection of a conversation with `q`: `Ctrl+Shift+Q`.
pub(super) const QUOTE_KEYS: Modifiers = Modifiers {
    control: true,
    alt: false,
    shift: true,
    platform: false,
    function: false,
};

/// How long the row of a session started on another machine stands for it, in ms, while that
/// machine does not list it: its lists come through this machine's daemon within seconds.
pub(super) const STARTED_LISTED_WITHIN: u64 = 60_000;

impl Shell {
    /// Whether the session's composer holds a draft: what the field holds once its page was
    /// opened and the daemon answered, what the daemon kept when the window opened until then.
    pub(super) fn draft_held(&self, session: &str, cx: &App) -> bool {
        let listed = self.listed_drafts.contains(session);
        self.replies.get(session).map_or(listed, |reply| {
            let reply = reply.read(cx);
            reply.holds_draft() || (!reply.draft_was_read() && listed)
        })
    }

    /// Every row says whether its composer holds a draft.
    pub(super) fn say_drafts(&self, cx: &mut Context<Self>) {
        let ids: Vec<String> = self.sessions.keys().cloned().collect();
        for id in ids {
            self.say_draft(&id, cx);
        }
    }

    /// Tells a session's row whether its composer holds a draft; the row says it as a pencil
    /// while the session is not the open one.
    fn say_draft(&self, session: &str, cx: &mut Context<Self>) {
        let held = self.draft_held(session, cx);
        if let Some(row) = self.sessions.get(session)
            && row.read(cx).draft() != held
        {
            row.update(cx, |row, cx| row.set_draft(held, cx));
        }
    }

    /// The composer of a session whose page was opened.
    pub fn reply_of(&self, session: &str) -> Option<&Entity<Reply>> {
        self.replies.get(session)
    }

    /// The open session's page, made the first time, and kept while the same session is open.
    pub(super) fn session_for(
        &mut self,
        page: &Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<SessionPage>> {
        let Page::Session {
            id,
            title,
            header,
            place,
            status,
        } = page
        else {
            // A modal over the page (Settings, a project's settings) leaves the page under it as
            // it is, held here: its updates and answers are still its own (#2143).
            if !matches!(page, Page::Settings | Page::ProjectSettings { .. }) {
                self.session_page = None;
            }
            return None;
        };
        // A session of another machine is known here by its row: its id there is its page's.
        let agent = self.agent_of(id);
        let subject = self.snapshot.session(id).and_then(|s| s.subject.clone());
        let led = self.led_lines_of(id);
        if let Some(open) = self.session_page.clone()
            && open.read(cx).id() == agent
        {
            if open.read(cx).subject() != subject.as_ref() {
                open.update(cx, |open, cx| open.set_subject(subject, cx));
            }
            if open.read(cx).led() != led.as_slice() {
                open.update(cx, |open, cx| open.set_leads(led, cx));
            }
            open.update(cx, |open, cx| {
                open.set_title(title, header, cx);
                open.set_status(status.clone(), cx);
            });
            return Some(open);
        }
        // The page that stands in for a session being started, come back to.
        if let Some(standing) = self
            .standing
            .iter()
            .find(|page| page.read(cx).id() == agent)
            .cloned()
        {
            self.session_page = Some(standing.clone());
            return Some(standing);
        }
        // Shown before, it followed its session meanwhile: it is shown at once.
        if let Some(kept) = self.kept_pages.get(id).cloned() {
            if kept.read(cx).subject() != subject.as_ref() {
                kept.update(cx, |kept, cx| kept.set_subject(subject, cx));
            }
            if kept.read(cx).led() != led.as_slice() {
                kept.update(cx, |kept, cx| kept.set_leads(led, cx));
            }
            kept.update(cx, |kept, cx| kept.set_title(title, header, cx));
            // Its machine's providers, when no read of them came yet (#1784).
            if self.providers_unread() {
                self.actions.send(Command::ReadProviders);
            }
            self.chose_on(&kept, id, cx);
            self.session_page = Some(kept.clone());
            return Some(kept);
        }
        if let Some(bot) = self.snapshot.bot(id).cloned() {
            let page = self.bot_page(bot, status.clone(), window, cx);
            self.chose_on(&page, id, cx);
            self.session_page = Some(page.clone());
            self.sight_waiting(cx);
            return Some(page);
        }
        let (project, started_by, led_by, child_of, folder) = match self.snapshot.session(id) {
            Some(session) => {
                let project = session.project.clone();
                let folder = match place {
                    None => self
                        .snapshot
                        .projects
                        .iter()
                        .find(|p| p.name == project)
                        .map(|p| p.folder.clone()),
                    Some(name) => self
                        .snapshot
                        .workspaces
                        .iter()
                        .find(|w| w.project == project && &w.name == name)
                        .map(|w| w.folder.clone()),
                };
                (
                    project,
                    session.started_by.clone(),
                    session.led_by.clone(),
                    session.child_of.clone(),
                    folder,
                )
            }
            // Its row is all this window holds of it: its page reads the rest there. One just
            // started is not listed yet: its page opens all the same (#1579).
            None => match &self.just_started {
                Some(started) if started.row == *id => {
                    (started.project.clone(), None, None, None, None)
                }
                _ => (
                    self.snapshot.elsewhere(id)?.project.clone(),
                    None,
                    None,
                    None,
                    None,
                ),
            },
        };
        let opened = Opened {
            id: agent.clone(),
            title: title.clone(),
            header: header.clone(),
            project,
            place: place.clone(),
            folder: folder.map(Into::into),
            started_by,
            led_by,
            child_of,
        };
        let this = cx.entity().downgrade();
        // Its machine's actions, taken now: what the page asks goes there for good (#1271).
        let machine = self.machine_of(&Selection::Session(id.clone()), cx);
        let asks = self
            .actions_of(machine.as_deref())
            .unwrap_or_else(|| self.actions.clone());
        let project = opened.project.clone();
        let reply = self.reply_for(id, &agent, &project, machine.clone(), window, cx);
        if self.providers.known {
            let mode = reply.read(cx).mode.clone();
            let chosen = self.providers.judge.is_some();
            let open = self.providers.environments_open;
            mode.update(cx, |mode, cx| {
                mode.set_judge_chosen(chosen, cx);
                mode.set_environments_open(open, cx);
            });
        }
        let (follow, layout, status) = (self.follow.clone(), self.layout, status.clone());
        let dock = self
            .docks
            .entry(id.clone())
            .or_insert_with(|| cx.new(|_| crate::ask_dock::AskDock::new()))
            .clone();
        // Its machine's providers, never read yet when no page of it read them: its picker offers
        // what that machine does (#1784).
        if self.providers_unread() {
            asks.send(Command::ReadProviders);
        }
        let asked = (machine.clone(), asks);
        let page = cx.new(|cx| {
            SessionPage::new(this, opened, status, reply, dock, follow, asked, layout, cx)
        });
        let providers = self.providers.clone();
        let blocked = self.snapshot.session(id).and_then(|s| s.blocked.clone());
        page.update(cx, |page, cx| {
            page.set_providers(&providers, cx);
            page.set_subject(subject, cx);
            page.set_leads(led, cx);
            page.set_blocked(blocked, cx);
        });
        let left = self.session_page.clone();
        self.chose_on(&page, id, cx);
        self.session_page = Some(page.clone());
        // Another machine's, it enters staggered, as a page that shows up.
        if agent != *id {
            page.update(cx, |page, cx| page.arrive(cx));
        }
        // It is kept, following its session, with the one left before it on the same machine,
        // this one too: opened again, a session shows what its page holds at once.
        self.kept_pages.retain(|_, kept| {
            kept.read(cx).machine() != machine.as_deref() || left.as_ref() == Some(kept)
        });
        self.kept_pages.insert(id.clone(), page.clone());
        // The rail's Run a task lists the project's tasks.
        let project = page.read(cx).project().to_owned();
        self.actions.send(Command::Tasks { project });
        Some(page)
    }

    /// The composer of the session of the row `row`, its root `agent` on `machine`: made the first
    /// time, its draft read then.
    pub(super) fn reply_for(
        &mut self,
        row: &str,
        agent: &str,
        project: &str,
        machine: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Reply> {
        if let Some(reply) = self.replies.get(row) {
            return reply.clone();
        }
        let asks = self
            .actions_of(machine.as_deref())
            .unwrap_or_else(|| self.actions.clone());
        let (shell, project) = (cx.entity().downgrade(), project.to_owned());
        let (session, its, on) = (agent.to_owned(), asks.clone(), machine.clone());
        let extensions = self.extensions.downgrade();
        let reply = cx.new(|cx| {
            Reply::new(shell, its, on, session, project, window, cx).with_extensions(extensions)
        });
        self._drafts.push(cx.observe(&reply, |shell, reply, cx| {
            let session = reply.read(cx).session().to_owned();
            shell.say_draft(&session, cx);
        }));
        self.replies.insert(row.to_owned(), reply.clone());
        // What this machine keeps of its draft comes back as an `Outcome::Draft`, said of the
        // machine whose actions asked (the keeper always asks this one).
        asks.send(Command::DraftRead {
            key: DraftKey::Session {
                machine,
                agent: agent.to_owned(),
            },
        });
        reply
    }

    /// The composer of a session launched to last, shown in its launcher's page (#1696): the one
    /// its own page would have, under its row `row`, its id `agent` in `project` on `machine`.
    pub(crate) fn launched_reply(
        &mut self,
        row: &str,
        agent: &str,
        project: &str,
        machine: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Reply> {
        // Its row's project, else the one its tree says: its `/` commands are its project's.
        let project = self
            .snapshot
            .session(row)
            .or_else(|| self.snapshot.elsewhere(row))
            .map_or_else(|| project.to_owned(), |session| session.project.clone());
        self.reply_for(row, agent, &project, machine, window, cx)
    }

    /// The page that stands in for the session whose start said `id`, shown or not, while it
    /// still waits: answers come in any order, each finds its own page by the id it carries.
    pub(super) fn standing_in(&self, id: Option<&str>, cx: &App) -> Option<Entity<SessionPage>> {
        let id = id?;
        self.standing
            .iter()
            .find(|page| {
                let read = page.read(cx);
                read.id() == id && read.start(cx) == Some(crate::loading::Start::Asked)
            })
            .cloned()
    }

    /// The agent the history shows on the session page `page`, of the row `row`.
    pub(super) fn chose_on(
        &mut self,
        page: &Entity<SessionPage>,
        row: &str,
        cx: &mut Context<Self>,
    ) {
        let row = row.to_owned();
        self._chose = Some(cx.subscribe(page, move |shell, _, Chose(agent), _| {
            shell.history.show_agent(&row, agent);
        }));
    }

    /// The id on its machine of the session of the row `id`: another machine's row names it.
    pub(super) fn agent_of(&self, id: &str) -> String {
        self.snapshot
            .elsewhere(id)
            .and_then(|session| session.elsewhere.as_ref())
            .filter(|there| !there.here)
            .map_or_else(|| id.to_owned(), |there| there.agent.clone())
    }

    /// The row of the session `agent` an answer names: another machine's answers name its own
    /// id there, and its composer is kept under its row's (#1271).
    pub(super) fn row_answered(&self, agent: &str) -> String {
        match &self.answering {
            Some(machine) => crate::model::elsewhere_id(machine, agent),
            None => agent.to_owned(),
        }
    }

    /// The actions of the pages of `machine` (`None`: this one), wherever they wait: what a page
    /// of that machine asks goes there, whichever machine's page is shown then (#1271).
    ///
    /// While another machine's answer is taken aside ([`Shell::on_pages`]), `self.actions` are
    /// that machine's and the front's wait outside `sides`: this answers wrongly for the front
    /// then. Pages ask through their [`crate::commands::ShellOf`] from clicks, timers and defers,
    /// outside that update, so nothing is known to ask it there.
    pub(super) fn actions_of(&self, machine: Option<&str>) -> Option<Actions> {
        if machine == self.front.as_deref() {
            return Some(self.actions.clone());
        }
        self.sides
            .get(&machine.map(str::to_owned))
            .map(|pages| pages.actions.clone())
    }

    /// Asks the daemon of `machine` (`None`: this one), whichever machine's page is shown.
    pub fn perform_on(&self, machine: Option<&str>, command: Command) {
        if let Some(actions) = self.actions_of(machine) {
            actions.send(command);
        }
    }

    /// Asks this machine's daemon, whichever machine's page is shown: what the list, its rows
    /// and the bell ask is this machine's.
    pub(super) fn perform_here(&self, command: Command) {
        match self.front {
            None => self.actions.send(command),
            Some(_) => match self.sides.get(&None) {
                Some(pages) => pages.actions.send(command),
                None => self.actions.send(command),
            },
        }
    }

    /// Asks the daemon, off the UI thread; the answer comes back as an update.
    pub fn perform(&self, command: Command) {
        self.actions.send(command);
    }

    /// Asks the daemon to keep `choice` as the appearance, what of it differs from the one shown
    /// before, or what it keeps when there is none. Each request is numbered; the window only
    /// believes the answer to the latest.
    pub fn ask_appearance(
        &mut self,
        choice: Option<(
            gpui_design_system::Appearance,
            Option<gpui_design_system::Appearance>,
        )>,
    ) {
        self.appearance_asked += 1;
        let seq = self.appearance_asked;
        self.actions.send(match choice {
            Some((appearance, before)) => Command::AppearanceSet {
                appearance,
                before,
                seq,
            },
            None => Command::AppearanceRead { seq },
        });
    }

    /// A place's "New session here": the composer, set to start there.
    pub fn compose_in(
        &mut self,
        project: &str,
        choice: Choice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(composer) = self.composer_of(project).cloned() {
            composer.update(cx, |composer, cx| composer.choose(choice, window, cx));
        }
    }

    /// "End session" in a session's row: the confirmation, which counts the agents that end.
    pub fn ask_end_of(&mut self, session: &str, cx: &mut Context<Self>) {
        let Some(found) = self.snapshot.session(session) else {
            // A session of another machine, of its list or one an agent of this machine launched
            // there (#1520): it alone ends, through its machine.
            if self.snapshot.elsewhere(session).is_some_and(|found| {
                !found.ended && found.elsewhere.as_ref().is_some_and(|t| !t.here)
            }) {
                self.sidebar
                    .update(cx, |sidebar, cx| sidebar.ask_end(session.to_owned(), 1, cx));
            }
            return;
        };
        let (id, count) = (found.id.clone(), found.live);
        self.perform_here(Command::ReadEnding {
            session: id.clone(),
        });
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.ask_end(id, count, cx));
    }

    /// "Detach from …" in the row of a session an agent started: the session becomes the
    /// user's alone, and the result is a toast.
    pub fn detach_of(&mut self, session: &str, cx: &mut Context<Self>) {
        let Some(from) = self
            .snapshot
            .session(session)
            .and_then(|found| found.started_by.clone())
        else {
            return;
        };
        self.perform_here(Command::Detach {
            session: session.to_owned(),
            from,
        });
        cx.notify();
    }

    /// "Stays open: never closed for inactivity" in a session's row: pins it, or unpins a pinned
    /// one, on the row's machine under its id there, as `rename_of` renames it; the result is a
    /// toast.
    pub fn pin_of(&mut self, row: &str, window: &mut Window, cx: &mut Context<Self>) {
        let found = self.snapshot.session(row).or(self.snapshot.elsewhere(row));
        let Some(pinned) = found.map(|found| found.pinned) else {
            return;
        };
        let machine = self.machine_of(&Selection::Session(row.to_owned()), cx);
        self.ensure_pages(machine.as_deref(), window, cx);
        self.perform_on(
            machine.as_deref(),
            Command::Pin {
                session: self.agent_of(row),
                pinned: !pinned,
            },
        );
        cx.notify();
    }

    /// The session of `row` goes on on `place`, asked of its own machine.
    pub fn go_on_of(&mut self, row: &str, place: &Room, cx: &mut Context<Self>) {
        let machine = self.machine_of(&Selection::Session(row.to_owned()), cx);
        let asked = crate::limit_bar::goes_on(self.agent_of(row), place);
        self.perform_on(machine.as_deref(), asked);
    }

    /// "Resume" in an ended session's row.
    pub fn resume_of(&mut self, session: &str, cx: &mut Context<Self>) {
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.resuming(session, cx));
        self.perform_here(Command::Resume {
            session: session.to_owned(),
        });
    }

    /// The names of the projects of `machine` (`None`: this one), as last read of it: none of
    /// another machine whose projects were never read.
    pub fn projects_on(&self, machine: Option<&str>) -> Vec<String> {
        let shown = machine
            .is_none()
            .then_some(self.snapshot.projects.as_slice());
        let projects = self.projects_of(machine).or(shown).unwrap_or_default();
        projects.iter().map(|p| p.name.clone()).collect()
    }

    /// The projects of `machine` (`None`: this one), as last read of it; `None` while they never
    /// were.
    pub(crate) fn projects_of(&self, machine: Option<&str>) -> Option<&[crate::model::Project]> {
        let read = match machine {
            None => self.read.as_ref(),
            Some(name) => self.copies.get(name).and_then(|copy| copy.read.as_ref()),
        };
        read.map(|read| read.projects.as_slice())
    }

    /// The pull request the window read of the workspace `workspace` of `project` on `machine`
    /// (`None`: this one).
    pub fn pull_request_of(
        &self,
        machine: Option<&str>,
        project: &str,
        workspace: &str,
    ) -> Option<&PullRequest> {
        self.pulls.get(&(
            machine.map(str::to_owned),
            project.to_owned(),
            workspace.to_owned(),
        ))
    }

    /// The session a bot's conversation is told by, on whichever machine it runs.
    pub(super) fn bot_session(&self, id: &str) -> Option<String> {
        let bot = self.snapshot.bot(id)?;
        Some(match &bot.machine {
            None => id.to_owned(),
            Some(machine) => crate::model::elsewhere_id(machine, id),
        })
    }

    /// Asks the daemon to mark a session's unread notifications read, once for each.
    pub(super) fn read_session(&mut self, session: &str) {
        let there: Vec<(String, u64)> = self
            .bell_items()
            .into_iter()
            .filter_map(|(machine, item)| Some((machine?.to_owned(), item)))
            .filter(|(_, item)| !item.read && item.session.as_deref() == Some(session))
            .map(|(machine, item)| (machine, item.id))
            .filter(|marked| !self.marked_there.contains(marked))
            .collect();
        if let Some((machine, _)) = there.first() {
            let agent = session
                .strip_suffix(&format!("@{machine}"))
                .unwrap_or(session)
                .to_owned();
            let machine = machine.clone();
            let ids = there
                .into_iter()
                .filter(|(of, _)| *of == machine)
                .map(|(_, id)| id)
                .collect();
            self.read_there(&machine, Reading::Session(agent), ids);
            return;
        }
        let unread: Vec<u64> = self
            .snapshot
            .bell
            .iter()
            .filter(|item| !item.read && item.session.as_deref() == Some(session))
            .map(|item| item.id)
            .filter(|id| !self.marked.contains(id))
            .collect();
        if !unread.is_empty() {
            self.marked.extend(unread);
            self.perform_here(Command::ReadNotifications(Reading::Session(
                session.to_owned(),
            )));
        }
    }

    /// The pages that stand in for sessions asked and not started yet, oldest first.
    pub fn standing(&self) -> &[Entity<SessionPage>] {
        &self.standing
    }

    /// A session is asked from the composer of `project` of `machine` (`None`: this one): the id
    /// of the page that stands in for it until the daemon answers, which the start carries and
    /// its answer says again (#1579). Asked again from the page of a start that was refused ("Try
    /// again"), that page waits again; from its project's page, a page of its own is to open
    /// ([`Shell::starting`]), and those refused there before are left for good; from anywhere
    /// else, none.
    pub fn stand_in(
        &mut self,
        project: &str,
        machine: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        if let Some(page) = self.session_page.clone()
            && self.standing.contains(&page)
            && self.selected == Some(Selection::Session(page.read(cx).id().to_owned()))
            && matches!(
                page.read(cx).start(cx),
                Some(crate::loading::Start::Refused(_))
            )
            && page.read(cx).project() == project
            && page.read(cx).machine() == machine
        {
            page.update(cx, |page, cx| page.start_asked(cx));
            return Some(page.read(cx).id().to_owned());
        }
        if !self.pages_shown()
            || self.selected != Some(Selection::Project(project.to_owned()))
            || machine != self.front.as_deref()
        {
            return None;
        }
        // Sent anew, a start refused before is not one to come back to.
        self.standing.retain(|page| {
            let read = page.read(cx);
            !(read.project() == project
                && read.machine() == machine
                && matches!(read.start(cx), Some(crate::loading::Start::Refused(_))))
        });
        self.starts_made += 1;
        Some(format!("{STARTING}{}", self.starts_made))
    }

    /// The page of the session asked as `starting.id` opens now, standing in for it with its
    /// place and its message, until the daemon answers (#1579): once, a page already waiting
    /// under that id stays as it is.
    pub fn starting(&mut self, starting: Starting, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .standing
            .iter()
            .any(|page| page.read(cx).id() == starting.id)
        {
            return;
        }
        let id = starting.id.clone();
        let folder = match &starting.place {
            None => self
                .pages()
                .projects
                .iter()
                .find(|p| p.name == starting.project)
                .map(|p| p.folder.clone()),
            Some(name) => self
                .pages()
                .workspaces
                .iter()
                .find(|w| w.project == starting.project && &w.name == name)
                .map(|w| w.folder.clone()),
        };
        let opened = Opened {
            id: id.clone(),
            title: title_of(&starting.message),
            header: title_of(&starting.message),
            project: starting.project.clone(),
            place: starting.place.clone(),
            folder: folder.map(Into::into),
            started_by: None,
            led_by: None,
            child_of: None,
        };
        let this = cx.entity().downgrade();
        let machine = starting.machine.clone();
        let asks = self
            .actions_of(machine.as_deref())
            .unwrap_or_else(|| self.actions.clone());
        let (on, its, project) = (machine.clone(), asks.clone(), starting.project.clone());
        let (shell, session) = (this.clone(), id.clone());
        let reply = cx.new(|cx| {
            let mut reply = Reply::new(shell, its, on, session, project, window, cx);
            reply.hold_sends();
            reply
        });
        let status = cx.new(|_| Status::new(AgentState::Running));
        let dock = cx.new(|_| crate::ask_dock::AskDock::new());
        let (follow, layout) = (self.follow.clone(), self.layout);
        let (message, pictures) = (starting.message.clone(), starting.pictures.clone());
        let page = cx.new(|cx| {
            SessionPage::starting(
                this,
                opened,
                (&message, pictures),
                status,
                reply,
                dock,
                follow,
                (machine, asks),
                layout,
                cx,
            )
        });
        let providers = self.providers.clone();
        page.update(cx, |page, cx| page.set_providers(&providers, cx));
        self.session_page = Some(page.clone());
        self.standing.push(page);
        // A place of the history, which becomes the session's once it started.
        self.select(Selection::Session(id), window, cx);
    }

    /// "New session": the composer that starts one is on the project page.
    pub fn new_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let project = match &self.selected {
            Some(Selection::Project(name)) => Some(name.clone()),
            Some(Selection::Session(id)) => self.snapshot.session(id).map(|s| s.project.clone()),
            // A bot has no project: the first shown is the composer's.
            Some(Selection::Bot(_)) => None,
            Some(Selection::ProjectSettings(name)) => Some(name.clone()),
            Some(Selection::Settings | Selection::Services | Selection::WhatsNew) | None => None,
        }
        // A hidden project's page can be open (a notification opens it), and no session starts
        // there.
        .filter(|project| !self.is_hidden(project))
        .or_else(|| self.first_shown());
        if let Some(project) = project {
            self.open(Selection::Project(project.clone()), window, cx);
            if let Some(composer) = self.composer_of(&project).cloned() {
                composer.update(cx, |composer, cx| composer.focus_end(window, cx));
            }
        } else if self.read.is_some() {
            // There is none to start it in: one is made on the way.
            self.add_project_for_session(Default::default(), window, cx);
        }
    }
}
