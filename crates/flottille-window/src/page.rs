//! The main area: the page of what is open, a project's ([`ProjectPage`]) or a session's
//! ([`SessionPage`]). A session a bot launched opens over its bot's page, in a panel at its right:
//! both pages are drawn and live (#2685). So do all the sessions of a bot (#2689), in the same panel.

use crate::a11y::Told as _;
use crate::design::Scale as _;
use crate::state::Status;
use std::cell::Cell;
use std::rc::Rc;

use gpui_design_system::motion::PANEL;
use gpui_design_system::{Afloat, Modal, Type, fade, palette, presence_of, space};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, NavigationDirection, ParentElement, Pixels, Render,
    SharedString, Size, Styled, Task, TestSupportExt as _, WeakEntity, Window, canvas, div, px,
    size,
};

use crate::bots::all_sessions::AllSessions;
use crate::composer::Composer;
use crate::history::Way;
use crate::model::Place;
use crate::no_bot::NoBot;
use crate::progress::ProgressPage;
use crate::project::piece::PiecePanel;
use crate::project::{NewWorkspace, ProjectPage};
use crate::project_settings::ProjectSettingsPage;
use crate::services::ServicesPage;
use crate::session::{Panel, SessionPage};
use crate::settings::SettingsPage;
use crate::settings::frame::Frame;
use crate::shell::{Layout, Shell};

/// What the main area says while Flottille does not answer.
const TITLE: &str = "Flottille is not answering";

#[derive(Clone, Debug, PartialEq)]
pub enum Page {
    Empty,
    Project {
        name: String,
    },
    Session {
        id: String,
        /// The session's own title, which names it on its page beside the header.
        title: String,
        /// What its page header says: its sidebar row's first line (#1661).
        header: String,
        place: Place,
        /// The model the session's row reads.
        status: Entity<Status>,
    },
    /// All the sessions of the bot `bot`, in the panel over its page.
    BotSessions {
        bot: String,
        list: Entity<AllSessions>,
    },
    Settings,
    /// A project's own settings: its forges and tracker.
    ProjectSettings {
        name: String,
    },
    /// The services of the machine.
    Services,
}

pub struct MainArea {
    page: Page,
    layout: Layout,
    shell: WeakEntity<Shell>,
    /// The open project's page.
    project: Option<Entity<ProjectPage>>,
    /// The open session's page, in the panel while a bot's page is under it.
    session: Option<Entity<SessionPage>>,
    /// The page of the bot that launched the open session, or whose sessions are listed, which stays
    /// under its panel.
    under: Option<Entity<SessionPage>>,
    /// What the panel held as it was closed, drawn while it slides away.
    left_panel: Option<AnyView>,
    /// The piece of the project's work in the panel over the project's page.
    piece: Option<Entity<PiecePanel>>,
    panel_gone: Option<Task<()>>,
    /// The panel's own focus: what has it as the panel opens.
    panel_focus: FocusHandle,
    /// The settings page, one for the window's life: it follows the providers while closed too.
    settings: Entity<SettingsPage>,
    /// The page of the settings, while they are one rather than a modal (`settings/frame.rs`).
    settings_frame: Option<Entity<Frame<SettingsPage>>>,
    /// The open project's settings page.
    project_settings: Option<Entity<ProjectSettingsPage>>,
    /// Its frame, while the settings are pages.
    project_frame: Option<Entity<Frame<ProjectSettingsPage>>>,
    /// How wide the main area is, which a frame just made is told.
    width: Pixels,
    /// The services page, one for the window's life.
    services: Entity<ServicesPage>,
    /// Since when Flottille has not answered the window, in ms after the epoch: said in a banner
    /// above the page while it lasts.
    not_answering: Option<u64>,
    /// Whether "Restart Flottille" runs: it cannot be clicked again meanwhile.
    restarting: bool,
    /// Whether a restart was asked since Flottille stopped answering: the banner still says it
    /// runs while it folds away.
    restarted: bool,
    /// Whether Flottille was read once: until then, an empty page says nothing of the projects.
    read: bool,
    /// Whether Flottille can be reached: when it cannot, the page does not wait for it.
    reachable: bool,
    /// A page of another machine waits for that machine's first read: its pane is a skeleton.
    reading: bool,
    /// The machine of the page shown does not answer: the page says so, nothing else does.
    machine_silent: Option<String>,
    /// There is no bot, on any machine, and no project to open: an empty page says so (`no_bot.rs`).
    no_bot: bool,
    /// That page, made each time it comes.
    no_bot_page: Option<Entity<NoBot>>,
    /// Settings or a project's settings, open as a modal over the page, which stays (#1145).
    modal: Option<Page>,
    /// The last modal opened, drawn while it closes.
    last_modal: Option<Page>,
    /// The project's settings of the last modal, drawn while it closes.
    last_project_settings: Option<Entity<ProjectSettingsPage>>,
    /// The modal another one replaced, drawn while it folds out, with its project's settings.
    leaving: Option<(Page, Option<Entity<ProjectSettingsPage>>)>,
    /// The room the page shown has, as it was last laid out.
    sheet: Rc<Cell<Option<Size<Pixels>>>>,
}

impl MainArea {
    pub fn new(
        shell: WeakEntity<Shell>,
        settings: Entity<SettingsPage>,
        services: Entity<ServicesPage>,
        settings_frame: Option<Entity<Frame<SettingsPage>>>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            page: Page::Empty,
            layout: Layout::Wide,
            shell,
            project: None,
            session: None,
            under: None,
            left_panel: None,
            piece: None,
            panel_gone: None,
            panel_focus: cx.focus_handle(),
            settings,
            settings_frame,
            project_settings: None,
            project_frame: None,
            width: px(0.),
            services,
            not_answering: None,
            restarting: false,
            restarted: false,
            read: false,
            reachable: true,
            reading: false,
            machine_silent: None,
            no_bot: false,
            no_bot_page: None,
            modal: None,
            last_modal: None,
            last_project_settings: None,
            leaving: None,
            sheet: Rc::default(),
        }
    }

    /// The room of the page changed: what is in it is placed again, and the panel, which the main
    /// area draws itself.
    fn measured(&mut self, cx: &mut Context<Self>) {
        self.lay_out(cx);
        if self.in_panel().is_some() {
            cx.notify();
        }
    }

    /// What is in the panel: the session open over its bot's page, all those of the bot, or a piece of
    /// the work of the project shown.
    fn in_panel(&self) -> Option<AnyView> {
        match &self.page {
            Page::BotSessions { list, .. } => Some(list.clone().into()),
            Page::Session { .. } => {
                let session = self.session.clone().filter(|_| self.under.is_some())?;
                Some(session.into())
            }
            Page::Project { .. } => self.piece.clone().map(Into::into),
            _ => None,
        }
    }

    /// Gives the session's page shown, and the bot's under it, the room each has for itself: they
    /// place their parts by it.
    fn lay_out(&self, cx: &mut Context<Self>) {
        if let (Some(project), Some(sheet)) = (&self.project, self.sheet.get()) {
            let panel = self
                .piece
                .as_ref()
                .map(|piece| (piece, Panel::of(sheet.width)));
            let leaves = panel.map_or(sheet.width, |(_, panel)| panel.leaves(sheet.width));
            project.update(cx, |page, cx| page.set_width(leaves, cx));
            if let Some((piece, panel)) = panel {
                let room = size(panel.width, sheet.height);
                piece.update(cx, |piece, cx| piece.set_room(room, cx));
            }
        }
        let sheet = self.sheet.get();
        // In its panel a session's page is never wide: its rail is its drawer.
        let inside = match self.layout {
            Layout::Wide => Layout::Medium,
            layout => layout,
        };
        let give =
            |page: &Entity<SessionPage>, layout, width: Option<Pixels>, cx: &mut Context<Self>| {
                page.update(cx, |page, cx| {
                    page.set_layout(layout, cx);
                    if let (Some(width), Some(sheet)) = (width, sheet) {
                        page.set_sheet(size(width, sheet.height), cx);
                    }
                });
            };
        let room = sheet.map(|sheet| sheet.width);
        let Some(under) = &self.under else {
            if let Some(session) = &self.session {
                give(session, self.layout, room, cx);
            }
            return;
        };
        let panel = room.map(Panel::of);
        let leaves = panel.zip(room).map(|(panel, room)| panel.leaves(room));
        give(under, self.layout, leaves, cx);
        if let Some(session) = &self.session {
            give(session, inside, panel.map(|panel| panel.width), cx);
        }
    }

    /// The Settings of the machine whose pages are in front: each machine has its own.
    pub fn set_settings(&mut self, settings: Entity<SettingsPage>, cx: &mut Context<Self>) {
        if self.settings != settings {
            if let Some(frame) = &self.settings_frame {
                frame.update(cx, |frame, cx| frame.set_page(settings.clone(), cx));
            }
            let left = std::mem::replace(&mut self.settings, settings);
            left.update(cx, |page, cx| page.leave(cx));
            if self.page != Page::Settings {
                self.settings.update(cx, |page, cx| page.leave(cx));
            }
            cx.notify();
        }
    }

    /// Whether the page shown waits for its machine's first read.
    pub fn set_reading(&mut self, reading: bool, cx: &mut Context<Self>) {
        if self.reading != reading {
            self.reading = reading;
            cx.notify();
        }
    }

    /// What the page shown says of its machine that does not answer, `None` once it does.
    pub fn set_machine_silent(&mut self, said: Option<String>, cx: &mut Context<Self>) {
        if self.machine_silent != said {
            self.machine_silent = said;
            cx.notify();
        }
    }

    /// Whether there is no bot, and no project to open.
    pub fn set_no_bot(&mut self, no_bot: bool, cx: &mut Context<Self>) {
        if self.no_bot != no_bot {
            self.no_bot = no_bot;
            cx.notify();
        }
    }

    /// Whether the page shown says there is no bot.
    pub fn says_no_bot(&self) -> bool {
        self.no_bot
            && self.page == Page::Empty
            && self.modal.is_none()
            && self.read
            && !self.reading
    }

    /// The page that says there is no bot, while it is the one shown.
    pub fn no_bot_page(&self) -> Option<&Entity<NoBot>> {
        self.no_bot_page.as_ref()
    }

    pub fn set_not_answering(&mut self, since: Option<u64>, cx: &mut Context<Self>) {
        if self.not_answering != since {
            if self.not_answering.is_none() {
                self.restarted = false;
            }
            self.not_answering = since;
            cx.notify();
        }
    }

    /// Whether the link reaches Flottille: until it has been read, the page shows a skeleton
    /// while it does, and the "reconnecting" of the top bar speaks for it when it does not.
    pub fn set_reachable(&mut self, reachable: bool, cx: &mut Context<Self>) {
        if self.reachable != reachable {
            self.reachable = reachable;
            cx.notify();
        }
    }

    /// Whether Flottille was read once.
    pub fn read(&self) -> bool {
        self.read
    }

    pub fn restarting(&self) -> bool {
        self.restarting
    }

    pub fn set_restarting(&mut self, restarting: bool, cx: &mut Context<Self>) {
        if self.restarting != restarting {
            self.restarting = restarting;
            self.restarted |= restarting;
            cx.notify();
        }
    }

    /// Flottille was read: it answers, and an empty page now says there is no project.
    pub fn set_read(&mut self, cx: &mut Context<Self>) {
        if !self.read || self.not_answering.is_some() {
            self.read = true;
            self.not_answering = None;
            self.restarting = false;
            cx.notify();
        }
    }

    /// The Progress page of the project page's Progress tab, while that tab is the one shown.
    pub fn progress_page(&self, cx: &gpui_kit::App) -> Option<Entity<ProgressPage>> {
        self.project.as_ref()?.read(cx).progress().cloned()
    }

    /// The services page, when it is the one shown.
    pub fn services_page(&self) -> Option<&Entity<ServicesPage>> {
        (self.page == Page::Services).then_some(&self.services)
    }

    /// Settings, while they are shown.
    pub fn settings_page(&self) -> Option<&Entity<SettingsPage>> {
        (*self.page() == Page::Settings).then_some(&self.settings)
    }

    /// The page of the settings, while they are one.
    pub fn settings_frame(&self) -> Option<&Entity<Frame<SettingsPage>>> {
        self.settings_frame.as_ref()
    }

    /// The page of the open project's settings, while they are one.
    pub fn project_frame(&self) -> Option<&Entity<Frame<ProjectSettingsPage>>> {
        self.project_frame.as_ref()
    }

    /// The frame of the settings of the project shown from now on, before they are.
    pub fn set_project_frame(
        &mut self,
        frame: Option<Entity<Frame<ProjectSettingsPage>>>,
        cx: &mut Context<Self>,
    ) {
        if let Some(frame) = &frame {
            let width = self.width;
            frame.update(cx, |frame, cx| frame.set_width(width, cx));
        }
        self.project_frame = frame;
    }

    /// Whether `page` is a modal over the page, which stays as it is: the settings, a machine's or a
    /// project's, while they are no page of their own.
    fn is_modal(&self, page: &Page) -> bool {
        matches!(page, Page::Settings | Page::ProjectSettings { .. })
            && self.settings_frame.is_none()
    }

    /// What is shown: the modal open, else the page.
    pub fn page(&self) -> &Page {
        self.modal.as_ref().unwrap_or(&self.page)
    }

    /// The page under the modal, or the page shown when none is open.
    pub fn page_behind(&self) -> &Page {
        &self.page
    }

    /// Closes the modal open: the page behind it is where it was.
    pub fn close_modal(&mut self, cx: &mut Context<Self>) {
        if self.modal.take().is_some() {
            self.project_settings = None;
            cx.set_global(crate::machines::UnderModal(false));
            cx.notify();
        }
    }

    /// The project's settings page, when it is the one shown.
    pub fn project_settings_page(&self) -> Option<&Entity<ProjectSettingsPage>> {
        self.project_settings.as_ref()
    }

    pub fn project_page(&self) -> Option<&Entity<ProjectPage>> {
        self.project.as_ref()
    }

    pub fn session_page(&self) -> Option<&Entity<SessionPage>> {
        self.session.as_ref()
    }

    /// The page of the bot under the session shown, while that one is in the panel.
    pub fn under_page(&self) -> Option<&Entity<SessionPage>> {
        self.under.as_ref()
    }

    pub(crate) fn panel_focus(&self) -> &FocusHandle {
        &self.panel_focus
    }

    /// The piece of the project's work in the panel.
    pub fn piece(&self) -> Option<&Entity<PiecePanel>> {
        self.piece.as_ref()
    }

    /// Shows `piece` in the panel over the project's page, or the page alone: what was there slides
    /// away.
    pub(crate) fn set_piece(&mut self, piece: Option<Entity<PiecePanel>>, cx: &mut Context<Self>) {
        if self.piece == piece {
            return;
        }
        let was = std::mem::replace(&mut self.piece, piece);
        if self.piece.is_none() {
            self.left_panel = was.map(Into::into);
            self.let_panel_go(cx);
        }
        self.lay_out(cx);
        cx.notify();
    }

    /// The panel closed: its page is drawn while it slides away, then let go.
    fn let_panel_go(&mut self, cx: &mut Context<Self>) {
        self.panel_gone = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PANEL * 2).await;
            this.update(cx, |this, cx| {
                this.left_panel = None;
                cx.notify();
            })
            .ok();
        }));
    }

    /// Shows `page`; a project's page gets that project's new workspace form, a
    /// session's page and a project's settings page are the ones given, and so is the bot's page
    /// the session's opens over, `under`.
    pub fn show(
        &mut self,
        page: Page,
        forms: Option<(Entity<Composer>, Entity<NewWorkspace>)>,
        session: Option<Entity<SessionPage>>,
        under: Option<Entity<SessionPage>>,
        project_settings: Option<Entity<ProjectSettingsPage>>,
        cx: &mut Context<Self>,
    ) {
        crate::timings::opened(
            match &page {
                Page::Session { .. } => "session",
                Page::Settings | Page::ProjectSettings { .. } => "settings",
                _ => "page",
            },
            cx,
        );
        self.project_settings = match &page {
            Page::ProjectSettings { .. } => project_settings,
            _ => None,
        };
        if !matches!(page, Page::ProjectSettings { .. }) {
            self.forget_project_settings_once_folded(cx);
        }
        if let Some(settings) = &self.project_settings {
            let narrow = self.layout == Layout::Narrow;
            settings.update(cx, |page, cx| page.set_narrow(narrow, cx));
        }
        if self.is_modal(&page) {
            // Another kind of modal replaces the one open: that one folds out as it closes. A
            // project's settings in place of another's are the same modal, its content swapped.
            if let Some(open) = &self.modal
                && std::mem::discriminant(open) != std::mem::discriminant(&page)
            {
                self.leaving = Some((open.clone(), self.last_project_settings.clone()));
            } else if self.leaving.as_ref().is_some_and(|(leaving, _)| {
                std::mem::discriminant(leaving) == std::mem::discriminant(&page)
            }) {
                // The same modal again: never drawn twice, open and closing (one view, one
                // motion of its id).
                self.leaving = None;
            }
            if self.project_settings.is_some() {
                self.last_project_settings = self.project_settings.clone();
            }
            self.modal = Some(page.clone());
            self.last_modal = Some(page);
            cx.set_global(crate::machines::UnderModal(true));
            cx.notify();
            return;
        }
        self.modal = None;
        cx.set_global(crate::machines::UnderModal(false));
        let was_project = self.project.clone();
        // Another project's page is a new one: its content enters, the old one is gone.
        self.project = match (&page, forms) {
            (Page::Project { name }, Some((_, new_workspace))) => {
                // The page is of its forms' machine: another's project of the same name is
                // another page (#1271).
                let shell = new_workspace.read(cx).shell().clone();
                match self.project.take() {
                    Some(open)
                        if open.read(cx).name() == name
                            && open.read(cx).machine() == shell.machine() =>
                    {
                        Some(open)
                    }
                    _ => {
                        let name = name.clone();
                        let narrow = self.layout == Layout::Narrow;
                        Some(cx.new(|cx| {
                            let mut page = ProjectPage::new(shell, name, new_workspace, cx);
                            page.set_narrow(narrow, cx);
                            page
                        }))
                    }
                }
            }
            _ => None,
        };
        // A piece is its page's: another page has none of it.
        if self.project != was_project {
            self.piece = None;
        }
        let (session, under) = match &page {
            Page::Session { .. } | Page::BotSessions { .. } => (session, under),
            _ => (None, None),
        };
        let was = self.in_panel();
        self.session = session;
        let was_under = std::mem::replace(&mut self.under, under);
        // The bot's page is shown alone again: the panel leaves it.
        let closed = self.under.is_none() && was_under.is_some() && was_under == self.session;
        self.left_panel = was.filter(|_| closed);
        if closed {
            self.let_panel_go(cx);
        }
        if let Some(session) = self.session.clone() {
            let over = self
                .under
                .as_ref()
                .and_then(|under| under.read(cx).bot_name())
                .map(|name| SharedString::from(name.to_owned()));
            session.update(cx, |page, cx| {
                if over.is_some() {
                    page.arrive(cx);
                }
                page.set_over(over, cx);
            });
        }
        self.lay_out(cx);
        self.page = page;
        cx.notify();
    }

    /// How wide the main area is, which says how many columns the settings have.
    pub fn set_width(&mut self, width: gpui_kit::Pixels, cx: &mut Context<Self>) {
        self.width = width;
        if let Some(frame) = &self.settings_frame {
            frame.update(cx, |frame, cx| frame.set_width(width, cx));
        }
        if let Some(frame) = &self.project_frame {
            frame.update(cx, |frame, cx| frame.set_width(width, cx));
        }
    }

    pub fn set_layout(&mut self, layout: Layout, cx: &mut Context<Self>) {
        if self.layout != layout {
            self.layout = layout;
            if let Some(page) = &self.project {
                page.update(cx, |page, cx| page.set_narrow(layout == Layout::Narrow, cx));
            }
            self.lay_out(cx);
            self.settings
                .update(cx, |page, cx| page.set_narrow(layout == Layout::Narrow, cx));
            self.services
                .update(cx, |page, cx| page.set_narrow(layout == Layout::Narrow, cx));
            if let Some(page) = &self.project_settings {
                page.update(cx, |page, cx| page.set_narrow(layout == Layout::Narrow, cx));
            }
            cx.notify();
        }
    }
}

impl Render for MainArea {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        // Another machine that is off is said as such, greyed: no restart of this one is offered.
        let holding = crate::machines::held(cx);
        let not_answering = self
            .not_answering
            .filter(|_| !holding.as_ref().is_some_and(|holding| holding.offline));
        let waiting = (!self.read || self.reading)
            && self.reachable
            && not_answering.is_none()
            && self.machine_silent.is_none();
        let _frame = crate::timings::frame("main", cx);
        if !waiting {
            crate::timings::shown_once_drawn("page", window, cx);
        }
        // What a local service says slides in over the settings, which keep their scroll.
        let said = self.settings.read(cx).services().read(cx);
        let said = said.said_drawer().clone();
        let (main, sheet) = (cx.entity().downgrade(), self.sheet.clone());
        let measure = canvas(
            move |bounds, _, cx| {
                if sheet.replace(Some(bounds.size)) != Some(bounds.size) {
                    let main = main.clone();
                    cx.defer(move |cx| {
                        main.update(cx, |main, cx| main.measured(cx)).ok();
                    });
                }
            },
            |_, _, _, _| {},
        );
        match self.says_no_bot() {
            true => {
                let shell = self.shell.clone();
                self.no_bot_page
                    .get_or_insert_with(|| cx.new(|cx| NoBot::new(shell, window, cx)));
            }
            false => self.no_bot_page = None,
        }
        // Asked on each frame, whatever the page: a panel that opens slides in from a closed one.
        let open = self.in_panel().is_some();
        let panel_shown = fade("session-panel-open", open, PANEL, window, cx);
        let sessions = matches!(self.page, Page::Session { .. } | Page::BotSessions { .. })
            .then(|| self.session_layer(panel_shown, cx));
        let project =
            matches!(self.page, Page::Project { .. }).then(|| self.project_layer(panel_shown, cx));
        let veil = crate::loading::veil(waiting, &p, window, cx);
        let root = div()
            .id("main")
            .size_full()
            .min_w_0()
            .relative()
            .bg(p.bg)
            .ui_text()
            .text_color(p.text);
        let page = div()
            .flex_1()
            .min_h_0()
            .relative()
            .child(measure.absolute().size_full());
        let page = match &self.page {
            // Nothing read yet of the page's machine: what there is is not known (#1579).
            Page::Empty if !self.read || self.reading => page,
            // Under a modal opened before any page, nothing is said of the projects: the modal is
            // what was asked.
            Page::Empty if self.modal.is_some() => page,
            Page::Empty if self.no_bot => page.children(self.no_bot_page.clone()),
            Page::Empty => page.child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(p.faint)
                    .flex_col()
                    .gap(space::MD)
                    .child("No project yet.")
                    .child({
                        let shell = self.shell.clone();
                        gpui_design_system::Button::primary("add-first-project", "Add a project")
                            .leading(gpui_design_system::Icon::Plus)
                            .on_click(move |_, window, cx| {
                                shell
                                    .update(cx, |shell, cx| shell.add_project(window, cx))
                                    .ok();
                            })
                    }),
            ),
            Page::Project { .. } => page.children(project),
            Page::Session { .. } | Page::BotSessions { .. } => page.children(sessions),
            // None while they are a modal, never the page under it.
            Page::ProjectSettings { .. } => page.children(self.project_frame.clone()),
            Page::Settings => page.children(self.settings_frame.clone()).child(said),
            Page::Services => page.child(self.services.clone()),
        };
        let page = page.children(veil);
        let modal = self.modal_layer(window, cx);
        // A project's settings' own dialogs, after their modal: over it, under the host's.
        let dialogs = match (&self.last_project_settings, &self.project_settings) {
            (Some(settings), _)
                if matches!(self.last_modal, Some(Page::ProjectSettings { .. })) =>
            {
                ProjectSettingsPage::dialogs(settings, window, cx)
            }
            (None, Some(settings)) => ProjectSettingsPage::dialogs(settings, window, cx),
            _ => Vec::new(),
        };
        root.flex()
            .flex_col()
            .child(self.not_answering_banner(not_answering, cx))
            .child(held_line(holding.map(|holding| holding.line), cx))
            .child(silent_line(self.machine_silent.clone(), cx))
            .child(page)
            .children(modal)
            .children(dialogs)
    }
}

impl MainArea {
    /// The session shown; or the page of a bot with a session it launched, or all of them, in the
    /// panel.
    fn session_layer(&self, shown: f32, cx: &mut Context<Self>) -> AnyElement {
        let page = self.under.as_ref().or(self.session.as_ref());
        let page = page.map(|page| page.clone().into());
        self.layer(("session-under", "session-panel"), page, shown, cx)
    }

    /// The project's page, with the piece of its work open in the same panel over it.
    fn project_layer(&self, shown: f32, cx: &mut Context<Self>) -> AnyElement {
        let page = self.project.as_ref().map(|page| page.clone().into());
        self.layer(("piece-under", "piece-panel"), page, shown, cx)
    }

    /// `page` under the panel, which slides in from the right, and away: beside the page, whose room
    /// eases, or over it (`session/column.rs`).
    fn layer(
        &self,
        (under_id, panel_id): (&'static str, &'static str),
        page: Option<AnyView>,
        shown: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let panel = self.in_panel();
        let open = panel.is_some();
        let panel = panel.or_else(|| self.left_panel.clone());
        // The page under is drawn in the one place, the panel there or not: what its elements keep
        // between frames stays theirs.
        let layer = |page: Option<AnyView>, width: Option<Pixels>| {
            let under = div().id(under_id).h_full().children(page);
            div().size_full().relative().child(match width {
                Some(width) => under.w(width).test_support(),
                None => under.w_full().test_support(),
            })
        };
        let panel = panel.filter(|_| open || shown > 0.);
        let (Some(panel), Some(sheet)) = (panel, self.sheet.get()) else {
            return layer(page, None).into_any_element();
        };
        let place = Panel::of(sheet.width);
        let taken = match place.beside {
            true => place.width * shown,
            false => px(0.),
        };
        let turned = self.shell.clone();
        let goes = |way: Way| {
            let shell = self.shell.clone();
            move |_: &MouseDownEvent, window: &mut Window, cx: &mut App| {
                cx.stop_propagation();
                shell.update(cx, |shell, cx| shell.go(way, window, cx)).ok();
            }
        };
        layer(page, Some(sheet.width - taken))
            .child(
                div()
                    .id(panel_id)
                    .track_focus(&self.panel_focus)
                    // Nothing under it is pointed at, the window's root neither: what the root does of a
                    // press or of the wheel is done here.
                    .occlude()
                    .on_scroll(move |_, window, cx| {
                        turned
                            .update(cx, |shell, cx| shell.wheel_turned(window, cx))
                            .ok();
                    })
                    .on_mouse_down(
                        MouseButton::Navigate(NavigationDirection::Back),
                        goes(Way::Back),
                    )
                    .on_mouse_down(
                        MouseButton::Navigate(NavigationDirection::Forward),
                        goes(Way::Forward),
                    )
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right_0()
                    .w(place.width * shown)
                    .bg(p.card)
                    .when(!place.beside, |d| {
                        d.shadow(crate::design::shadow(Afloat::Detail, &p))
                    })
                    // What it holds keeps its width: it comes from the right, whole.
                    .child(
                        div().size_full().overflow_hidden().child(
                            div()
                                .w(place.width)
                                .h_full()
                                .border_l_1()
                                .border_color(p.line)
                                .child(panel),
                        ),
                    )
                    .test_support(),
            )
            .into_any_element()
    }

    /// A project's settings left are kept while their modal folds out, then let go: what they
    /// hold goes with them, a dialog left open in them too, which would otherwise hold this
    /// machine's update back for ever (`dialogs`), never drawn again.
    fn forget_project_settings_once_folded(&mut self, cx: &mut Context<Self>) {
        if self.last_project_settings.is_none() {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(gpui_design_system::motion::PANEL * 2)
                .await;
            this.update(cx, |this, cx| {
                if matches!(this.modal, Some(Page::ProjectSettings { .. })) {
                    return;
                }
                this.last_project_settings = None;
                if matches!(this.last_modal, Some(Page::ProjectSettings { .. })) {
                    this.last_modal = None;
                }
                match &mut this.leaving {
                    Some((Page::ProjectSettings { .. }, _)) => this.leaving = None,
                    Some((_, settings)) => *settings = None,
                    None => {}
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Settings or a project's settings as the kit's modal over the page: it opens and closes
    /// with the kit's motion (the scrim fades, the dialog fades and rises), and Escape, its close
    /// button and a click outside close it. The dialogs of its edits are the window's host's,
    /// drawn after it: they stack over it, and Escape closes the top one first.
    fn modal_layer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<Modal> {
        // A modal another one replaced folds out under it with the kit's motion (#1145).
        let shown_kind = self.last_modal.as_ref().map(std::mem::discriminant);
        let leaving = self
            .leaving
            .clone()
            .filter(|(page, _)| Some(std::mem::discriminant(page)) != shown_kind)
            .and_then(|(page, settings)| self.draw_modal(page, settings, false, window, cx));
        let open = self.modal.is_some();
        let shown = self.last_modal.clone().and_then(|page| {
            let settings = self.last_project_settings.clone();
            self.draw_modal(page, settings, open, window, cx)
        });
        leaving.into_iter().chain(shown).collect()
    }

    /// The modal of `page`, Settings or the project's settings `settings`, open or closing.
    fn draw_modal(
        &mut self,
        page: Page,
        settings: Option<Entity<ProjectSettingsPage>>,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Modal> {
        let viewport = window.viewport_size();
        // As wide as its content's column, the modal's own padding around it (#1689). In a narrow
        // window it takes what the kit leaves it (the window less 48), less its padding and
        // its 1 px line on either side: wider, it would overflow its own edge.
        let width = (viewport.width - px(48. + crate::design::DIALOG_AROUND))
            .min(space::COLUMN)
            .max(px(240.));
        let height = (viewport.height - px(200.)).max(px(240.));
        let shell = self.shell.clone();
        // Deferred: Escape reaches it from the window's root, inside the shell's own update. A
        // modal leaving closes nothing more.
        let close = move |window: &mut Window, cx: &mut gpui_kit::App| {
            if !open {
                return;
            }
            let shell = shell.clone();
            window.defer(cx, move |window, cx| {
                shell
                    .update(cx, |shell, cx| shell.close_modal(window, cx))
                    .ok();
            });
        };
        let body = |id: &'static str, view: gpui_kit::AnyView| {
            div()
                .id(id)
                .w(width)
                .h(height)
                .flex()
                .flex_col()
                .child(view)
        };
        match page {
            Page::ProjectSettings { name } => {
                let page = settings?;
                let (path, actions) = ProjectSettingsPage::modal_header(&page, window, cx);
                let modal = Modal::new("project-settings-dialog", name)
                    .fitting()
                    .open(open)
                    .on_close(close)
                    .under_title(Some(path));
                Some(
                    actions
                        .into_iter()
                        .fold(modal, |modal, action| modal.action(action))
                        .child(body("project-settings-modal-body", page.into())),
                )
            }
            _ => {
                let chooser = SettingsPage::machine_chooser(&self.settings, window, cx);
                let modal = Modal::new("settings-dialog", "Settings")
                    .fitting()
                    .open(open)
                    .on_close(close);
                let modal = match chooser {
                    Some(chooser) => modal.action(chooser),
                    None => modal,
                };
                Some(modal.child(body("settings-modal-body", self.settings.clone().into())))
            }
        }
    }
}

impl MainArea {
    /// The banner above the page while Flottille does not answer: it unfolds and fades in, and
    /// folds away and fades out, with its last words, once it answers again.
    fn not_answering_banner(
        &self,
        not_answering: Option<u64>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = palette(cx);
        let said = not_answering.map(|since| {
            format!(
                "It has not answered since {}. Restarting it cuts the turns under way.",
                crate::session::clock(since)
            )
            .into()
        });
        // Folding away, it says what it said when Flottille answered again, and is no longer
        // clicked.
        let leaving = not_answering.is_none();
        let restarting = self.restarting || leaving && self.restarted;
        let disabled = self.restarting || leaving;
        let shell = self.shell.clone();
        presence_of("not-answering", said, move |said| {
            div()
                .id("not-answering-banner")
                .flex()
                .items_center()
                .gap(space::MD)
                .px(space::LG)
                .py(space::MD)
                .bg(p.wait_bg)
                .border_b_1()
                .border_color(p.wait_line)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .id("not-answering-title")
                                .reads(TITLE)
                                .text_color(p.text)
                                .child(TITLE)
                                .test_support(),
                        )
                        .child(
                            div()
                                .id("not-answering-since")
                                .reads(said.clone())
                                .text_color(p.mute)
                                .child(said)
                                .test_support(),
                        ),
                )
                .child(
                    gpui_design_system::Button::primary("restart-flottille", "Restart Flottille")
                        .label(if restarting {
                            "Restarting…"
                        } else {
                            "Restart Flottille"
                        })
                        .disabled(disabled)
                        .on_click(move |_, _, cx| {
                            shell.update(cx, |shell, cx| shell.restart(cx)).ok();
                        }),
                )
                .test_support()
                .into_any_element()
        })
    }
}

/// The line above a page of another machine that does not answer: it unfolds and fades in, and
/// folds away with its words once that machine is heard, or another page is shown.
fn silent_line(line: Option<String>, cx: &mut Context<MainArea>) -> impl IntoElement {
    let p = palette(cx);
    presence_of(
        "machine-not-answering-block",
        line.map(SharedString::from),
        move |line| {
            div()
                .id("machine-not-answering")
                .reads(line.clone())
                .px(space::LG)
                .py(space::SM)
                .bg(p.wait_bg)
                .border_b_1()
                .border_color(p.wait_line)
                .text_detail()
                .text_color(p.text)
                .child(line)
                .test_support()
                .into_any_element()
        },
    )
}

/// The line above a page of the machine in front while it takes no change
/// ([`crate::machines::Held`]): it unfolds and fades in, and folds away with its words.
fn held_line(line: Option<String>, cx: &mut Context<MainArea>) -> impl IntoElement {
    let p = palette(cx);
    presence_of(
        "page-held-block",
        line.map(SharedString::from),
        move |line| {
            div()
                .id("page-held")
                .reads(line.clone())
                .px(space::LG)
                .py(space::SM)
                .bg(p.wait_bg)
                .border_b_1()
                .border_color(p.wait_line)
                .text_detail()
                .text_color(p.text)
                .child(line)
                .test_support()
                .into_any_element()
        },
    )
}
