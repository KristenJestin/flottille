//! The pages of each machine: made once it is looked at, swapped with the ones shown, kept to
//! their link.

use crate::state::AgentState;
use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{AppContext as _, Context, Entity, Window};

use super::forms::Forms;
use super::settings::settings_of;
use super::{Selection, Shell};
use crate::actions::{Actions, Command, Outcome};
use crate::extensions::Registry;
use crate::link::{self, Seen, Update};
use crate::model::{Preparation, Snapshot};
use crate::project_settings::ProjectSettingsPage;
use crate::providers::Providers;
use crate::rules::RulesEditor;
use crate::session::Follow;
use crate::settings::SettingsPage;

/// What the pages of one machine hold (#1271): the actions they ask it, the way its sessions
/// are followed, its Settings, the parts of Flottille it runs, its providers, and the forms and
/// pages of its projects, whose names another machine may share. The machine in front has its
/// own in the shell's fields; every other one's waits in `Shell::sides`, as it was left.
pub(super) struct Pages {
    pub(super) actions: Actions,
    pub(super) follow: Follow,
    pub(super) settings: Entity<SettingsPage>,
    rules: Entity<RulesEditor>,
    extensions: Entity<Registry>,
    providers: Providers,
    providers_read: u64,
    forms: HashMap<String, Forms>,
    project_settings: Option<Entity<ProjectSettingsPage>>,
    details_of: Option<(String, Work)>,
    /// Its Settings, its Features and its connections were read once.
    read: bool,
}

impl Pages {
    /// How a page of this machine follows it, and its providers.
    pub(super) fn ways(&self) -> (Follow, Providers) {
        (self.follow.clone(), self.providers.clone())
    }
}

/// What was read of another machine for its projects' pages, by a link of its own.
pub(super) struct Copied {
    pub(super) seen: Arc<Seen>,
    /// Dropped, its link sees nobody takes its updates any more, and ends.
    _end: link::End,
    pub(super) read: Option<Snapshot>,
}

/// What a page asked to show, read of its machine: dropped once that machine's pages are no
/// longer in front, since another machine's page of the same name may be shown.
pub(super) fn of_a_page(outcome: &Outcome) -> bool {
    matches!(
        outcome,
        Outcome::Details(_)
            | Outcome::ProjectSettings { .. }
            | Outcome::Convention { .. }
            | Outcome::CommitChecks { .. }
            | Outcome::MessageChecks { .. }
            | Outcome::Repositories { .. }
            | Outcome::Programs { .. }
            | Outcome::RemovalRead { .. }
            | Outcome::TicketPreview { .. }
            | Outcome::Commands { .. }
            | Outcome::CommandRead { .. }
            | Outcome::Skills { .. }
            | Outcome::SkillRead { .. }
            | Outcome::ClaudeFound { .. }
            | Outcome::Tasks { .. }
            | Outcome::Items { .. }
            | Outcome::Progress { .. }
            | Outcome::Item { .. }
            | Outcome::ProjectRuns { .. }
            | Outcome::Services { .. }
            | Outcome::ServiceOutput { .. }
            | Outcome::Setup { .. }
            | Outcome::Rules {
                project: Some(_),
                ..
            }
            | Outcome::WorkspacesFolder {
                project: Some(_),
                ..
            }
    )
}

/// What this machine's link and actions say that fills this machine's pages: taken with them
/// in front, wherever they wait, while another machine's are shown.
pub(super) fn of_this_machine_s_pages(update: &Update) -> bool {
    matches!(
        update,
        Update::Done(_)
            | Update::Providers(..)
            | Update::TextChanged { .. }
            | Update::AboutChanged
            | Update::SharedChanged
            | Update::DeveloperChanged
            | Update::FindingsChanged
            | Update::ToolResultsChanged
            | Update::CompactionChanged
            | Update::SessionsChanged
            | Update::VaultChanged
            | Update::KeysChanged
            | Update::ProgramSignIn { .. }
            | Update::SignIn { .. }
            | Update::ShareRefused { .. }
            | Update::WorkspacesFolderChanged { .. }
            | Update::NotificationSettingsChanged
            | Update::Extensions
            | Update::ServicesChanged
            | Update::Items { .. }
            | Update::Work { .. }
    )
}

/// What can change a project's details (its branches, its workspaces' lines): the project itself,
/// its workspaces and how far they are prepared, and its sessions' states (an agent changes files
/// while it works).
pub(super) type Work = (
    crate::model::Project,
    Vec<(String, Preparation)>,
    Vec<(String, Option<AgentState>)>,
);

impl Shell {
    /// The pages of `machine`, made the first time, where they wait when it is not in front.
    pub(super) fn ensure_pages(
        &mut self,
        machine: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let machine = machine.map(str::to_owned);
        if machine == self.front || self.sides.contains_key(&machine) {
            return;
        }
        let pages = self.pages_for(machine.as_deref(), window, cx);
        self.sides.insert(machine, pages);
    }

    /// Brings the pages of `machine` (`None`: this one) in front: its actions, its Settings, its
    /// providers and its projects' forms, made the first time (#1271). What the machine left in
    /// front held waits for it, as it was.
    pub(super) fn bring(
        &mut self,
        machine: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if machine == self.front {
            return;
        }
        // Another machine shown, however it was chosen: All machines is chosen again to be shown.
        cx.set_global(crate::settings::SettingsOfAll(false));
        // The tab of the Settings left is the one the next machine's shows.
        if self.selected == Some(Selection::Settings) {
            let tab = self.settings.read(cx).tab();
            self.selected_on = Some((self.front.clone(), tab));
        }
        let pages = match self.sides.remove(&machine) {
            Some(pages) => pages,
            None => self.pages_for(machine.as_deref(), window, cx),
        };
        let left = self.swap_pages(pages);
        let was = std::mem::replace(&mut self.front, machine);
        self.sides.insert(was, left);
        cx.set_global(crate::machines::Shown(self.front.clone()));
        self.remote.front(self.front.is_some());
        if cx.has_global::<crate::shown_files::ShownFiles>() {
            let connect = self.follow.connect.clone();
            cx.global_mut::<crate::shown_files::ShownFiles>()
                .reach_with(connect);
        }
        self.say_held(cx);
        let settings = self.settings.clone();
        self.main
            .update(cx, |main, cx| main.set_settings(settings, cx));
        self.listen(cx);
        // What rings becomes what does on the machine now shown.
        self.actions.send(Command::NotificationSettingsRead);
    }

    /// The connections to `machine` (`None`: this one): its actions, signed with the device key,
    /// and how a page follows a session there.
    pub(super) fn connections_to(&mut self, machine: Option<&str>) -> (Actions, Follow) {
        // The shell's own, never those of the machine in front (`swap_pages`), which say what
        // they bring is of that machine.
        let updates = link::Updates::from(self.sender.clone()).logging(self.log.clone());
        match (machine, self.key.clone()) {
            (Some(name), Some(key)) => {
                let aim = crate::machines::Aim::default();
                aim.set(Some((name.to_owned(), key)));
                let updates = updates.of(name);
                let connect = aim.connect(self.local.clone());
                let mut actions = Actions::spawn_aimed(aim, self.local.clone(), updates.clone());
                if let Some(sign) = self.sign.clone() {
                    actions.sign_with(sign);
                }
                let follow = Follow {
                    connect,
                    updates,
                    opener: self.follow.opener.clone(),
                    reveal: self.follow.reveal.clone(),
                    ghost: Some(crate::session_link::Ghosted {
                        local: self.local.clone(),
                        machine: name.to_owned(),
                    }),
                    // What its bell link heard there.
                    heard: Some(self.heard_of(name)),
                };
                (actions, follow)
            }
            _ => {
                let follow = Follow {
                    connect: self.local.clone(),
                    updates: updates.clone(),
                    opener: self.follow.opener.clone(),
                    reveal: self.follow.reveal.clone(),
                    ghost: None,
                    heard: Some(self.seen.clone()),
                };
                let mut actions = Actions::spawn(self.local.clone(), updates);
                if let Some(sign) = self.sign.clone() {
                    actions.sign_with(sign);
                }
                (actions, follow)
            }
        }
    }

    /// The session's page drawn in the main area is the one the shell holds: one it does not
    /// would never get its updates nor its answers (#2143). A defect: a debug build stops on it,
    /// a release takes the page back and says it in the log.
    pub(super) fn hold_shown_page(&mut self, cx: &mut Context<Self>) {
        let Some(shown) = self.main.read(cx).session_page().cloned() else {
            return;
        };
        if self.session_page.as_ref() == Some(&shown) {
            return;
        }
        debug_assert!(
            false,
            "a session's page is drawn that the shell does not hold (#2143)"
        );
        self.log.info(format!(
            "a page drawn and not held was taken back: {}",
            shown.read(cx).id()
        ));
        self.session_page = Some(shown);
    }

    /// The page shown and those kept, drawn again: each asks again what it waits for.
    pub(super) fn draw_pages_again(&self, cx: &mut Context<Self>) {
        let pages: Vec<_> = (self.open_pages())
            .chain(self.kept_pages.values())
            .cloned()
            .collect();
        for page in pages {
            page.update(cx, |_, cx| cx.notify());
        }
    }

    /// The pages of `machine`, made the first time it is shown: its own connections, signed
    /// with the device key, its own Settings. Nothing is read before a page asks.
    fn pages_for(
        &mut self,
        machine: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Pages {
        let this = cx.entity().downgrade();
        let (actions, follow) = self.connections_to(machine);
        let (settings, rules) = settings_of(&this, machine, &self.shared, window, cx);
        let asks = crate::commands::ShellOf::on(this.clone(), machine.map(str::to_owned));
        let extensions = cx.new(|_| Registry::new(asks));
        cx.observe_in(&extensions, window, |this, _, window, cx| {
            this.extensions_moved(window, cx)
        })
        .detach();
        Pages {
            actions,
            follow,
            settings,
            rules,
            extensions,
            providers: Providers::default(),
            providers_read: 0,
            forms: HashMap::new(),
            project_settings: None,
            details_of: None,
            read: false,
        }
    }

    /// Puts `pages` in front, and gives back what was.
    fn swap_pages(&mut self, mut pages: Pages) -> Pages {
        std::mem::swap(&mut self.actions, &mut pages.actions);
        std::mem::swap(&mut self.follow, &mut pages.follow);
        std::mem::swap(&mut self.settings, &mut pages.settings);
        std::mem::swap(&mut self.rules, &mut pages.rules);
        std::mem::swap(&mut self.extensions, &mut pages.extensions);
        std::mem::swap(&mut self.providers, &mut pages.providers);
        std::mem::swap(&mut self.providers_read, &mut pages.providers_read);
        std::mem::swap(&mut self.forms, &mut pages.forms);
        std::mem::swap(&mut self.project_settings, &mut pages.project_settings);
        std::mem::swap(&mut self.details_of, &mut pages.details_of);
        std::mem::swap(&mut self.pages_read, &mut pages.read);
        pages
    }

    /// Runs `then` with the pages of `machine` in front, as if they were: what it answered
    /// fills its own Settings, never those of the machine shown. What its pages ask, now or
    /// later, goes to `machine`: each holds its machine ([`crate::commands::ShellOf`]).
    pub(super) fn on_pages(
        &mut self,
        machine: Option<String>,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Context<Self>),
    ) {
        if machine != self.front && !self.sides.contains_key(&machine) {
            return;
        }
        let answering = std::mem::replace(&mut self.answering, machine.clone());
        if machine == self.front {
            then(self, cx);
        } else if let Some(pages) = self.sides.remove(&machine) {
            let front = self.swap_pages(pages);
            let aside = std::mem::replace(&mut self.aside, true);
            then(self, cx);
            self.aside = aside;
            let pages = self.swap_pages(front);
            self.sides.insert(machine, pages);
        }
        self.answering = answering;
    }

    /// The machine of the pages the shell holds now: the one in front, or the one whose answer
    /// they are taking aside ([`Shell::on_pages`]).
    pub(super) fn pages_machine(&self) -> Option<String> {
        match self.aside {
            true => self.answering.clone(),
            false => self.front.clone(),
        }
    }

    /// What was read of `machine` for its projects' pages, by a link of its own made the first
    /// time and kept open: its events keep it current.
    pub(super) fn copy_of(&mut self, machine: &str) {
        if self.copies.contains_key(machine) {
            return;
        }
        let (updates, end) = link::Updates::from(self.sender.clone())
            .of(machine)
            .ending();
        let seen = link::spawn_into(self.follow.connect.clone(), updates);
        self.copies.insert(
            machine.to_owned(),
            Copied {
                seen,
                _end: end,
                read: None,
            },
        );
    }

    /// A read of `machine` for its projects' pages: one of them shown is drawn with it.
    pub(super) fn copied(
        &mut self,
        machine: String,
        read: Snapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut edited = false;
        if let Some(copy) = self.copies.get_mut(&machine) {
            let changes = copy.read.as_ref().map(|read| read.project_changes);
            edited = changes.is_some_and(|changes| changes != read.project_changes);
            copy.read = Some(read);
        }
        // A project's file was edited there: its settings open are read again, as here.
        if edited
            && self.front.as_deref() == Some(machine.as_str())
            && let Some(page) = self.project_settings.clone()
        {
            page.update(cx, |page, cx| page.read_all(cx));
        }
        // Its Projects lists them.
        if let Some(page) = self.settings_on(&Some(machine.clone())) {
            page.update(cx, |_, cx| cx.notify());
        }
        if self.front.as_deref() == Some(machine.as_str()) {
            self.reshow(window, cx);
        } else if self.composed_on(cx).as_deref() == Some(machine.as_str()) {
            self.feed_new_session(cx);
        }
    }

    /// Whether the pages in the shell's fields are those of the page shown.
    pub(super) fn pages_shown(&self) -> bool {
        !self.aside
    }

    /// What the pages read: this machine's, or what was read of the machine in front.
    pub(super) fn pages(&self) -> &Snapshot {
        self.read_of(self.front.as_deref())
    }

    /// What was read of `machine` (`None`: this one) for its projects.
    pub(super) fn read_of(&self, machine: Option<&str>) -> &Snapshot {
        match machine {
            None => &self.snapshot,
            Some(machine) => self
                .copies
                .get(machine)
                .and_then(|copy| copy.read.as_ref())
                .unwrap_or(&self.nothing),
        }
    }

    /// The composer and the form of the project `project` of `machine`, once they were made.
    pub(super) fn forms_on(&self, machine: Option<&str>, project: &str) -> Option<Forms> {
        let forms = match machine == self.pages_machine().as_deref() {
            true => &self.forms,
            false => &self.sides.get(&machine.map(str::to_owned))?.forms,
        };
        forms.get(project).cloned()
    }

    /// The providers of `machine`, as it last listed them.
    pub(super) fn providers_on(&self, machine: Option<&str>) -> &Providers {
        let aside = self.sides.get(&machine.map(str::to_owned));
        aside.map_or(&self.providers, |pages| &pages.providers)
    }

    /// Whether `outcome` is for the form of a workspace the dialog that starts a session is on,
    /// of a machine whose pages are not in front.
    pub(super) fn for_the_dialog(&self, outcome: &Outcome, cx: &gpui_kit::App) -> bool {
        matches!(outcome, Outcome::TicketPreview { .. })
            && self.composed(cx).is_some()
            && self.composed_on(cx) == self.answering
    }

    /// The machine of the page shown said something: it answers.
    pub(super) fn heard(&mut self, cx: &mut Context<Self>) {
        self.heard = true;
        self.silent = None;
        self.main
            .update(cx, |main, cx| main.set_machine_silent(None, cx));
    }

    /// A page of another machine was shown: past the limit the window gives a daemon that does
    /// not answer, with nothing heard of that machine, the page says so; the rest of the window
    /// is untouched.
    fn listen(&mut self, cx: &mut Context<Self>) {
        self.heard = false;
        self.silent = None;
        self.main
            .update(cx, |main, cx| main.set_machine_silent(None, cx));
        let Some(machine) = self.front.clone() else {
            self.heard = true;
            return;
        };
        let limit = link::not_answering();
        self.silent = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(limit).await;
            this.update(cx, |shell, cx| {
                if !shell.heard && shell.front.as_deref() == Some(machine.as_str()) {
                    let said = format!("{machine} does not answer");
                    shell
                        .main
                        .update(cx, |main, cx| main.set_machine_silent(Some(said), cx));
                }
            })
            .ok();
        }));
    }

    /// Applies the updates the link sent since the last call.
    pub fn poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while let Some(Ok(update)) = self.updates.as_mut().map(|u| u.try_recv()) {
            self.apply(update, window, cx);
        }
        // Nothing turns the clock between two polls: what an agent wrote does not wait for a tick.
        for page in self.open_pages().chain(self.kept_pages.values()) {
            page.update(cx, |page, cx| page.take_pieces(cx));
        }
    }

    /// Whether the window holds anything of the pages of `machine` while another is in front:
    /// its pages, a copy of it, the kept page of one of its sessions.
    pub fn holds_pages_of(&self, machine: &str) -> bool {
        self.sides.contains_key(&Some(machine.to_owned()))
            || self.copies.contains_key(machine)
            || self.kept_pages.keys().any(|row| {
                self.snapshot
                    .elsewhere(row)
                    .and_then(|session| session.elsewhere.as_ref())
                    .is_some_and(|there| there.machine == machine)
            })
    }
}
