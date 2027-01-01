//! The settings and what the window reads for them: the providers, the texts, the notices of a
//! judge or a compaction with no model.

use crate::a11y::Told as _;
use crate::design::Scale as _;

use gpui_design_system::{Button, Card, enter, palette, presence, space};
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, TestSupportExt as _, WeakEntity, Window, div, px,
};

use super::{Selection, Shell};
use crate::actions::Command;
use crate::extensions::connections::ConnectionsSection;
use crate::machines_page::MachinesSection;
use crate::modals::Modals;
use crate::notification_settings::NotificationSettings;
use crate::project::PageTab;
use crate::providers::Providers;
use crate::rules::RulesEditor;
use crate::session::SessionPage;
use crate::settings::{Reveal, SettingsPage};
use crate::vault::VaultSection;
use crate::workspaces_folder::WorkspacesFolder;

/// What every machine's Settings shares: this machine's own sections and the window's dialogs.
pub(super) struct Shared {
    pub(super) modals: Entity<Modals>,
    pub(super) machines: Entity<MachinesSection>,
    pub(super) version: Entity<crate::version::VersionSection>,
}

/// A machine's Settings, and its rules' editor: its sections hold what that machine said, and
/// never what another one did (#1271). Their dialogs open through the window's host.
pub(super) fn settings_of(
    this: &WeakEntity<Shell>,
    machine: Option<&str>,
    shared: &Shared,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> (Entity<SettingsPage>, Entity<RulesEditor>) {
    let modals = &shared.modals;
    // Every section and dialog of these Settings asks their machine, whichever is in front when
    // it does (a dialog left open, a toast's action, a timer).
    let asks = crate::commands::ShellOf::on(this.clone(), machine.map(str::to_owned));
    let rules = cx.new(|_| RulesEditor::new(asks.clone(), None));
    let about = cx.new(|_| crate::about::AboutEditor::new(asks.clone(), modals.clone()));
    let bot_rules = cx.new(|_| RulesEditor::bots(asks.clone()));
    let starts = cx.new(|_| crate::bots::NewBotStarts::new(asks.clone()));
    let judge_guidance = cx.new(|_| RulesEditor::judge(asks.clone()));
    let compaction_guidance = cx.new(|_| RulesEditor::compaction(asks.clone()));
    let workspaces =
        cx.new(|_| WorkspacesFolder::new(asks.clone(), None).with_dialog(modals.clone()));
    let notifications = cx.new(|_| NotificationSettings::new(asks.clone(), None));
    let travelled =
        cx.new(|_| crate::travelled_folder::TravelledFolder::new(asks.clone(), modals.clone()));
    let services = cx.new(|cx| crate::services::ServicesPage::new(asks.clone(), window, cx));
    let vault = cx.new(|_| VaultSection::new(asks.clone(), modals.clone()));
    let sign_in = cx.new(|_| crate::sign_in::SignInSection::new(asks.clone(), modals.clone()));
    let accounts = cx.new(|_| crate::accounts::AccountsSection::new(asks.clone(), modals.clone()));
    let hidden = cx.new(|_| crate::hidden::Hidden::new(asks.clone()));
    let connections =
        cx.new(|_| ConnectionsSection::new(asks.clone(), vault.clone(), modals.clone()));
    let filing = cx.new(|cx| crate::findings::Filing::new(asks.clone(), window, cx));
    let check = cx.new(|_| crate::check::CheckSection::new(asks.clone()));
    let usage = cx.new(|_| crate::usage::UsageSection::new(asks.clone()));
    let memory = cx.new(|_| crate::memory::MemorySettings::new(asks.clone(), modals.clone()));
    let all_settings = cx.new(|_| crate::all_settings::AllSettings::new(asks.clone()));
    let title_rule = cx.new(|_| {
        crate::conventions::Convention::new(
            asks.clone(),
            String::new(),
            crate::conventions::Kind::GlobalTitleRule,
        )
    });
    let settings = cx.new(|cx| {
        // Its blocks' marks and the sections of All machines follow what it read.
        cx.observe(&all_settings, |_, _, cx| cx.notify()).detach();
        // A provider's row draws its sign-in from the section: it follows the section's list.
        cx.observe(&sign_in, |_, _, cx| cx.notify()).detach();
        SettingsPage::new(
            asks.clone(),
            rules.clone(),
            about.clone(),
            bot_rules,
            starts,
            judge_guidance.clone(),
            compaction_guidance.clone(),
            workspaces.clone(),
            notifications,
            travelled.clone(),
            services,
            vault.clone(),
            connections.clone(),
            shared.machines.clone(),
            shared.version.clone(),
            sign_in.clone(),
            accounts.clone(),
            hidden,
            filing,
            check,
            usage,
            memory.clone(),
            all_settings,
            title_rule.clone(),
        )
        .of_machine(machine.map(str::to_owned))
    });
    modals.update(cx, |modals, cx| {
        modals.add(
            crate::about::MODAL,
            &about,
            crate::about::AboutEditor::dialog,
            crate::about::AboutEditor::is_open,
            crate::about::AboutEditor::focus_handle,
            cx,
        );
        modals.add(
            crate::conventions::GLOBAL_TITLE_RULE_MODAL,
            &title_rule,
            crate::conventions::Convention::dialog,
            crate::conventions::Convention::is_open,
            crate::conventions::Convention::focus_handle,
            cx,
        );
        modals.add(
            crate::travelled_folder::MODAL,
            &travelled,
            crate::travelled_folder::TravelledFolder::dialog,
            crate::travelled_folder::TravelledFolder::is_open,
            crate::travelled_folder::TravelledFolder::focus_handle,
            cx,
        );
        modals.add(
            crate::workspaces_folder::MODAL,
            &workspaces,
            WorkspacesFolder::dialog,
            WorkspacesFolder::is_open,
            WorkspacesFolder::focus_handle,
            cx,
        );
        modals.add(
            crate::vault::MODAL,
            &vault,
            VaultSection::dialog,
            VaultSection::is_open,
            VaultSection::focus_handle,
            cx,
        );
        modals.add(
            crate::sign_in::MODAL,
            &sign_in,
            crate::sign_in::SignInSection::dialog,
            crate::sign_in::SignInSection::is_open,
            crate::sign_in::SignInSection::focus_handle,
            cx,
        );
        modals.add(
            crate::accounts::MODAL,
            &accounts,
            crate::accounts::AccountsSection::dialog,
            crate::accounts::AccountsSection::is_open,
            crate::accounts::AccountsSection::focus_handle,
            cx,
        );
        modals.add(
            crate::vault::SHARE_MODAL,
            &vault,
            VaultSection::share_dialog,
            VaultSection::is_sharing,
            |_, _| None,
            cx,
        );
        modals.add(
            crate::extensions::connections::FORM_MODAL,
            &connections,
            ConnectionsSection::form_dialog,
            ConnectionsSection::form_is_open,
            ConnectionsSection::form_focus,
            cx,
        );
        modals.add(
            crate::extensions::connections::REVIEW_MODAL,
            &connections,
            ConnectionsSection::review_dialog,
            ConnectionsSection::review_is_open,
            |_, _| None,
            cx,
        );
        modals.add(
            crate::extensions::connections::SHARE_MODAL,
            &connections,
            ConnectionsSection::share_dialog,
            ConnectionsSection::is_sharing,
            |_, _| None,
            cx,
        );
        modals.add(
            crate::memory::settings::KEEP_MODAL,
            &memory,
            crate::memory::MemorySettings::keep_dialog,
            crate::memory::MemorySettings::keep_is_open,
            crate::memory::MemorySettings::keep_focus,
            cx,
        );
        modals.add(
            crate::memory::settings::GIVEN_MODAL,
            &memory,
            crate::memory::MemorySettings::given_dialog,
            crate::memory::MemorySettings::given_is_open,
            crate::memory::MemorySettings::given_focus,
            cx,
        );
        modals.add(
            crate::memory::settings::TYPE_MODAL,
            &memory,
            crate::memory::MemorySettings::type_dialog,
            crate::memory::MemorySettings::type_is_open,
            crate::memory::MemorySettings::type_focus,
            cx,
        );
    });
    (settings, rules)
}

/// What a row's dot says: `New since you looked: opened a pull request`.
pub(super) fn unread_words(said: &str) -> String {
    let mut letters = said.chars();
    let first = letters.next().into_iter().flat_map(char::to_lowercase);
    format!(
        "New since you looked: {}{}",
        first.collect::<String>(),
        letters.as_str()
    )
}

impl Shell {
    /// Opens Settings on the tab of that section of [`crate::settings::SECTIONS`].
    pub fn open_settings_tab(&mut self, tab: usize, window: &mut Window, cx: &mut Context<Self>) {
        let there = self.selected == Some(Selection::Settings);
        self.open(Selection::Settings, window, cx);
        let subject = match crate::settings::SECTIONS.get(tab) {
            Some(("agents", _)) => "programs",
            Some(("features", _)) => "connections",
            Some((key, _)) => *key,
            None => "",
        };
        self.lead_to_setting((subject, ""), there, window, cx);
        self.settings.update(cx, |page, cx| page.choose(tab, cx));
    }

    /// The providers as the daemon lists them, to the settings page and to every composer; an
    /// answer to a read asked before the last one applied is older than it, and dropped.
    pub(super) fn set_providers(
        &mut self,
        read: u64,
        providers: Providers,
        cx: &mut Context<Self>,
    ) {
        if read < self.providers_read {
            return;
        }
        self.providers_read = read;
        self.settings
            .update(cx, |page, cx| page.set_providers(&providers, cx));
        // A provider ready since may be the compactor Flottille picks: the daemon says it.
        self.actions.send(Command::CompactionRead);
        let chosen = providers.judge.is_some();
        let open = providers.environments_open;
        for reply in self.replies.values() {
            let mode = reply.read(cx).mode.clone();
            mode.update(cx, |mode, cx| {
                mode.set_judge_chosen(chosen, cx);
                mode.set_environments_open(open, cx);
            });
        }
        // The session pages of the machine they were read from only: another machine's session
        // offers what its own machine does (#1784).
        let machine = self.pages_machine();
        let pages: Vec<Entity<SessionPage>> = self
            .open_pages()
            .chain(self.kept_pages.values())
            .filter(|page| page.read(cx).machine() == machine.as_deref())
            .cloned()
            .collect();
        for page in pages {
            page.update(cx, |page, cx| page.set_providers(&providers, cx));
        }
        // The notice of a judge Flottille picked comes and goes with them.
        let notice = self.judge_notice();
        self.providers = providers;
        self.feed_project_settings(cx);
        for name in self.forms.keys() {
            self.feed_composer(machine.as_deref(), name, cx);
        }
        if self.judge_notice() != notice {
            cx.notify();
        }
    }

    /// Whether the providers of the pages in front were never listed: not read yet, or the read
    /// was refused (their machine was off, say), so that a page of theirs reads them again.
    pub(super) fn providers_unread(&self) -> bool {
        !self.providers.known || self.providers.error.is_some()
    }

    /// The providers as the daemon last listed them.
    pub fn providers(&self) -> &Providers {
        &self.providers
    }

    /// How many times the open page's details were asked for: the tests count them.
    pub fn details_asked(&self) -> usize {
        self.details_asked
    }

    /// Asks the daemon for what the settings page edits.
    pub(super) fn read_settings(&mut self) {
        self.actions.send(Command::RulesRead { project: None });
        self.actions.send(Command::AboutRead);
        self.actions.send(Command::AllSettingsRead);
        self.actions.send(Command::JudgeRead);
        self.actions.send(Command::CompactionRead);
        self.actions.send(Command::DeveloperRead);
        self.actions.send(Command::FindingsRead);
        self.actions.send(Command::FindingsIssuesRead);
        self.actions.send(Command::ToolResultsRead);
        self.actions.send(Command::SessionsRead);
        self.actions
            .send(Command::WorkspacesFolderRead { project: None });
        self.actions.send(Command::NotificationSettingsRead);
        self.actions.send(Command::TravelledFolderRead);
        self.actions.send(Command::Vault);
        self.actions.send(Command::FeatureKeys);
        self.actions.send(Command::SignIns);
        // Hidden here, by this window or by `flottille project hide` or `bot hide` since it opened.
        self.perform_here(Command::HiddenRead {
            serial: self.hidden_serial,
        });
        self.ask_appearance(None);
    }

    /// Reads again what the window shows of the daemon's settings, once the link listens to the
    /// events: a page opened later reads for itself.
    pub(super) fn read_texts(&mut self, cx: &mut Context<Self>) {
        self.actions.send(Command::TimingsFollow);
        if self.selected == Some(Selection::Settings) {
            self.read_settings();
        } else {
            self.ask_appearance(None);
            // Whether anything may ring now, on any page: a toast waits while nothing may.
            self.actions.send(Command::NotificationSettingsRead);
            // What the upgrade moved out of the vault is said once, on any page.
            self.actions.send(Command::FeatureKeys);
        }
        if let Some(name) = self
            .project_settings
            .as_ref()
            .map(|page| page.read(cx).name().to_owned())
        {
            self.actions.send(Command::RulesRead {
                project: Some(name.clone()),
            });
            self.actions.send(Command::WorkspacesFolderRead {
                project: Some(name),
            });
        }
    }

    /// The sentence of the notice that says which Auto judge Flottille picked, while the user
    /// has not seen it.
    pub fn judge_notice(&self) -> Option<String> {
        if self.judge_noticed || !self.providers.judge_picked {
            return None;
        }
        let (name, model) = self.providers.judge.as_ref()?;
        let title = self
            .providers
            .get(name)
            .map_or(name.as_str(), |p| p.title.as_str());
        // A model that is not known is left out: the provider chooses it.
        let model = self
            .providers
            .model_said(name, model.as_deref())
            .map_or_else(String::new, |model| format!(" {model}"));
        Some(format!(
            "Flottille chose {title}{model} as your Auto judge: {title} is installed and signed \
             in here. In Auto, it decides the calls the rules do not know, on your quota. Change \
             it, or choose no judge, in Settings."
        ))
    }

    /// The sentence of the notice that says which compactor Flottille picked, while the user has
    /// not seen it. One notice at a time: the judge's first.
    pub fn compaction_notice(&self) -> Option<String> {
        if self.compaction_noticed || !self.compaction_picked || self.judge_notice().is_some() {
            return None;
        }
        let (name, model) = self.compactor_shown.as_ref()?;
        let title = self
            .providers
            .get(name)
            .map_or(name.as_str(), |p| p.title.as_str());
        let model = self
            .providers
            .model_said(name, model.as_deref())
            .map_or_else(String::new, |model| format!(" {model}"));
        Some(format!(
            "Flottille chose {title}{model} as your compaction model: when an agent's context fills up, it \
             summarises the conversation and the agent goes on from the summary, on your quota. \
             Change it, or choose none, in Settings."
        ))
    }

    /// The notice of the compactor was seen: it goes, and the daemon is told.
    pub fn dismiss_compaction_notice(&mut self, cx: &mut Context<Self>) {
        if !self.compaction_noticed {
            self.compaction_noticed = true;
            self.actions.send(Command::CompactionNoticed);
            cx.notify();
        }
    }

    /// The notice was seen: it goes, and the daemon is told, so that it never comes back.
    pub fn dismiss_judge_notice(&mut self, cx: &mut Context<Self>) {
        if !self.judge_noticed {
            self.judge_noticed = true;
            self.actions.send(Command::JudgeNoticed);
            cx.notify();
        }
    }

    /// A notice of what Flottille chose for the user, bottom right: the Auto judge (`judge`), or
    /// the compactor. Its keys start with `judge-notice` or `compaction-notice`.
    /// `present` false, it folds away and fades out with its last text.
    pub(super) fn notice_card(
        &self,
        judge: bool,
        present: bool,
        text: String,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let key = if judge {
            "judge-notice"
        } else {
            "compaction-notice"
        };
        let part = |part: &str| SharedString::from(format!("{key}{part}"));
        let p = palette(cx);
        let buttons = div()
            .flex()
            .items_center()
            .gap(space::SM)
            .child(div().flex_1())
            .child(
                Button::secondary(part("-dismiss"), "Dismiss").on_click(cx.listener(
                    move |this, _, _, cx| match judge {
                        true => this.dismiss_judge_notice(cx),
                        false => this.dismiss_compaction_notice(cx),
                    },
                )),
            )
            .child(
                Button::primary(part("-open"), "Open Settings").on_click(cx.listener(
                    move |this, _, window, cx| match judge {
                        true => {
                            this.dismiss_judge_notice(cx);
                            this.open_settings_at(Reveal::Judge, window, cx);
                        }
                        false => {
                            this.dismiss_compaction_notice(cx);
                            this.open_settings_at(Reveal::Compaction, window, cx);
                        }
                    },
                )),
            );
        let body = div()
            .px(space::LG)
            .py(space::MD)
            .flex()
            .flex_col()
            .gap(space::MD)
            .child(
                div()
                    .id(part("-text"))
                    .reads(SharedString::from(text.clone()))
                    .text_detail()
                    .text_color(p.mute)
                    .child(SharedString::from(text))
                    .test_support(),
            )
            .child(buttons);
        let card = div()
            .id(SharedString::from(key))
            .child(enter(
                part("-enter"),
                0,
                Card::new()
                    .title(if judge {
                        "Auto judge chosen"
                    } else {
                        "Compaction model chosen"
                    })
                    .child(body),
            ))
            .test_support();
        div()
            .absolute()
            .bottom(px(16.))
            .right(px(16.))
            .w(px(380.))
            .child(presence(part("-presence"), present, card))
    }

    /// Opens a project's settings at a repository's row or at its tasks, from its page.
    pub fn open_project_settings_at(
        &mut self,
        project: &str,
        at: crate::project_settings::Reveal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open(Selection::ProjectSettings(project.to_owned()), window, cx);
        match self.settings_of_project(project, cx) {
            Some(page) => {
                if let Some(frame) = self.main.read(cx).project_frame().cloned() {
                    let (subject, place) = at.place();
                    frame.update(cx, |frame, cx| frame.lead_to(subject, place, window, cx));
                    self.note_subject(cx);
                }
                page.update(cx, |page, cx| page.reveal(at, cx))
            }
            // The page is made once the project is read: it opens there then.
            None => self.reveal_asked = Some((project.to_owned(), at)),
        }
    }

    /// The Settings of `machine` (`None`: this one), in front or aside: none of a machine the
    /// window holds no pages of.
    pub(super) fn settings_on(&self, machine: &Option<String>) -> Option<Entity<SettingsPage>> {
        match *machine == self.pages_machine() {
            true => Some(self.settings.clone()),
            false => self.sides.get(machine).map(|pages| pages.settings.clone()),
        }
    }

    /// Opens Settings at a section: its tab is the one chosen.
    pub fn open_settings_at(
        &mut self,
        at: crate::settings::Reveal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let there = self.selected == Some(Selection::Settings);
        self.open(Selection::Settings, window, cx);
        self.lead_to_setting(at.place(), there, window, cx);
        self.settings.update(cx, |page, cx| page.reveal(at, cx));
    }

    /// Leads to a setting on the page of the settings, while they are one: its line lights. Opened
    /// by the link (`there` false), the page is one place of the history, not two.
    fn lead_to_setting(
        &mut self,
        (subject, place): (&'static str, &'static str),
        there: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(frame) = self.main.read(cx).settings_frame().cloned() else {
            return;
        };
        frame.update(cx, |frame, cx| frame.lead_to(subject, place, window, cx));
        if !there {
            self.note_subject(cx);
        }
    }

    /// Opens the providers in the Settings of `machine` (`None`: this one), in front or not.
    pub(crate) fn open_providers(
        &mut self,
        machine: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = crate::settings::Reveal::Providers;
        if machine == self.machine_shown() {
            return self.open_settings_at(at, window, cx);
        }
        self.open(Selection::Settings, window, cx);
        self.choose_machine(machine.clone(), window, cx);
        self.lead_to_setting(at.place(), false, window, cx);
        if let Some(page) = self.settings_on(&machine) {
            page.update(cx, |page, cx| page.reveal(at, cx));
        }
    }

    /// The tab of the open project's page was chosen by the user: Progress and Routines are
    /// places of the history, and the Progress page gets the sessions and workspaces of its
    /// project.
    pub fn tab_chosen(&mut self, project: &str, tab: PageTab, cx: &mut Context<Self>) {
        self.history.show_tab(
            project,
            matches!(
                tab,
                PageTab::Progress | PageTab::Routines | PageTab::Memory | PageTab::Done
            )
            .then_some(tab),
        );
        self.feed_progress(cx);
        // The piece open is over the page of the work.
        if tab != PageTab::Work {
            self.main.update(cx, |main, cx| main.set_piece(None, cx));
            self.asker = None;
        }
    }

    /// The Progress page open gets its project's sessions and workspaces as last read.
    pub(super) fn feed_progress(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.main.read(cx).progress_page(cx) else {
            return;
        };
        let project = page.read(cx).project().to_owned();
        let sessions = crate::progress::sessions_of(self.pages(), &project);
        let workspaces = crate::progress::workspaces_of(self.pages(), &project);
        page.update(cx, |page, cx| page.set_sessions(sessions, workspaces, cx));
    }
}
