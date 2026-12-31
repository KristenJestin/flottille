//! The page of a session that is a bot's: its head, its rail and its sections, what it is told.

use crate::a11y::Told as _;
use crate::design::{self, Scale as _, radius};
use std::rc::Rc;
use std::sync::Arc;

use gpui_design_system::color::mix;
use gpui_design_system::motion::{Motion, PANEL};
use gpui_design_system::{Badge, Icon, enter, fade, icon, palette, selectable, space, tipped};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt as _, Window, div, px,
};

use super::SessionPage;
use super::row::OfBot;
use crate::listens::ListenList;
use crate::shell::Layout;

/// What a bot's page header draws.
#[derive(Clone)]
pub struct BotHead {
    pub bot: crate::model::Bot,
    pub picture: Option<Arc<gpui_kit::Image>>,
    pub menu: Entity<gpui_design_system::Menu>,
    /// Whether a question of the bot's waits for the user: its face asks.
    pub waiting: bool,
    /// What it is doing: its header names its machine while it is off.
    pub status: crate::model::BotStatus,
    /// The machine it runs on, marked after its name, when it is another (#2101).
    pub home: Option<crate::model::Home>,
    /// The sessions it launched, which its rail lists.
    pub sessions: Option<Entity<crate::bots::BotSessions>>,
}

impl SessionPage {
    /// Whether a question of the bot whose page this is waits for the user.
    pub fn set_bot_waiting(&mut self, waiting: bool, cx: &mut Context<Self>) {
        if let Some(head) = &mut self.bot
            && head.waiting != waiting
        {
            head.waiting = waiting;
            cx.notify();
        }
    }

    /// What the bot whose page this is does now, and its ⋯ (built again when the count of its
    /// routines changed).
    pub fn set_bot_status(
        &mut self,
        status: crate::model::BotStatus,
        menu: Entity<gpui_design_system::Menu>,
        cx: &mut Context<Self>,
    ) {
        if let Some(head) = &mut self.bot
            && (head.status != status || head.menu != menu)
        {
            head.status = status;
            head.menu = menu;
            cx.notify();
        }
    }

    /// The machine the bot runs on, as the sidebar marks it now: its header's mark follows.
    pub fn set_bot_home(&mut self, home: Option<crate::model::Home>, cx: &mut Context<Self>) {
        if let Some(head) = &mut self.bot
            && head.home != home
        {
            head.home = home;
            cx.notify();
        }
    }

    /// The bot whose page this is, as its header draws it.
    pub fn set_bot(&mut self, head: Option<BotHead>, cx: &mut Context<Self>) {
        if head.is_some()
            && let Some(link) = &self.link
        {
            link.for_bot();
        }
        // Its sessions' links open on the machine the bot runs on.
        let machine = head.as_ref().and_then(|head| head.bot.machine.clone());
        let bot = head.as_ref().map(|head| head.bot.id.clone());
        self.bot_tasks
            .update(cx, |list, _| list.set_bot(bot, machine.clone()));
        if let Some(head) = &head {
            self.bot_listens
                .update(cx, |list, cx| list.set_bot(&head.bot.name, machine, cx));
            self.coming
                .update(cx, |list, cx| list.set_bot(&head.bot.name, cx));
        }
        // Once, when it becomes a bot's page: its head is set again at each change of its state.
        if let Some(shown) = head.as_ref().map(|head| head.bot.show_work) {
            let first = self.bot.is_none();
            // Its rail is the session's, with its tasks and its agents (#2124).
            if first {
                let (tasks, listens) = (self.bot_tasks.clone(), self.bot_listens.clone());
                self.rail
                    .update(cx, |rail, cx| rail.set_bot(tasks, listens, cx));
            }
            let sessions = head.as_ref().and_then(|head| head.sessions.clone());
            self.rail
                .update(cx, |rail, cx| rail.set_bot_sessions(sessions, cx));
            self.conversation.update(cx, |view, cx| {
                if first {
                    view.model.set_bot();
                    view.work = Motion::settled(if shown { 1.0 } else { 0.0 });
                    // What was drawn before it was a bot's is as high as it is now.
                    view.measure_again(cx);
                    view.offer_work(0, cx);
                } else {
                    view.show_work(shown, cx);
                }
            });
        }
        let at_once = head.is_some();
        // Its page left, nothing says when what it sent is read: its face is its daemon's alone.
        if at_once && self.bot.is_none() {
            cx.on_release(|page, cx| crate::bots::say_listening(&page.opened.id, false, cx))
                .detach();
        }
        self.queued
            .update(cx, |queued, cx| queued.set_at_once(at_once, cx));
        self.bot = head;
        self.give_bot(cx);
        cx.notify();
    }

    /// The bot whose page it is, as a row of its conversation draws it.
    pub(super) fn of_bot(&self) -> Option<Rc<OfBot>> {
        self.bot.as_ref().map(|head| {
            Rc::new(OfBot {
                id: self.id().to_owned(),
                name: head.bot.name.clone(),
                machine: head.bot.machine.clone(),
                show_work: head.bot.show_work,
                shell: self.shell.clone(),
            })
        })
    }

    /// Tells the rows of the conversation the bot whose page it is, as it is now.
    fn give_bot(&self, cx: &mut Context<Self>) {
        let bot = self.of_bot();
        self.conversation
            .update(cx, |view, cx| view.bot_changed(bot, cx));
    }

    /// A message the user sent the bot that it has not read yet: its face listens meanwhile, from
    /// the moment the message is sent (#2118).
    pub(super) fn bot_listening(&self, cx: &App) -> bool {
        self.reply
            .read(cx)
            .pending()
            .iter()
            .any(|p| p.refused.is_none())
            || !self.queued.read(cx).messages().is_empty()
            || self.queued.read(cx).holds_any()
    }

    /// Shows the bot's work or folds it away, at once, before the daemon keeps the choice.
    pub fn show_bot_work(&mut self, shown: bool, cx: &mut Context<Self>) {
        if let Some(head) = &mut self.bot {
            head.bot.show_work = shown;
        }
        self.conversation
            .update(cx, |view, cx| view.show_work(shown, cx));
        self.give_bot(cx);
    }

    /// The bot's task `id` as its page last read it.
    pub fn bot_task(&self, id: u64, cx: &App) -> Option<crate::bot_tasks::Task> {
        self.bot_tasks.read(cx).tasks().find(id).cloned()
    }

    /// What is coming for the page's agent.
    pub fn coming(&self) -> &Entity<crate::coming::ComingList> {
        &self.coming
    }

    /// What the bot listens to, the last section of its rail.
    pub fn bot_listen_list(&self) -> &Entity<ListenList> {
        &self.bot_listens
    }

    /// The bot's open tasks, the Tasks section of its rail.
    pub fn bot_task_list(&self) -> &Entity<crate::bot_tasks::TaskList> {
        &self.bot_tasks
    }

    pub fn is_bot(&self) -> bool {
        self.bot.is_some()
    }

    /// The name of the bot whose page this is.
    pub fn bot_name(&self) -> Option<&str> {
        self.bot.as_ref().map(|head| head.bot.name.as_str())
    }

    /// What the header of a bot's page says it does; `None` on a session's page.
    pub fn bot_status(&self) -> Option<&crate::model::BotStatus> {
        self.bot.as_ref().map(|head| &head.status)
    }
}

impl SessionPage {
    /// Whether the bot's rail is open, as the user left it for the bot (a session's is); `None`
    /// until the window read what the daemon keeps.
    pub(super) fn bot_rail_open(&self, cx: &App) -> Option<bool> {
        match (&self.bot, self.shell.upgrade()) {
            (Some(head), Some(shell)) => shell.read(cx).bot_rail_open(&head.bot.id),
            _ => Some(true),
        }
    }

    /// The toggle of a bot's rail in its header: it closes and opens the column, or opens the
    /// drawer of a narrower window; while the column is closed, what it holds is said beside it.
    pub(super) fn rail_toggle(
        &self,
        bot: &str,
        open: bool,
        shown: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let wide = self.layout == Layout::Wide;
        // A drawer opens over the page: its toggle only opens it.
        let open = open && wide;
        let tip = if open {
            "Hide the rail"
        } else {
            "Show the rail"
        };
        let (page, id) = (cx.entity().downgrade(), bot.to_owned());
        let counts = SharedString::from(flottille_protocol::words::rail_counts(
            self.bot_tasks.read(cx).tasks().open.len(),
            self.rail.read(cx).bot_agents(cx).len(),
        ));
        // The counts unfold sideways and fade in, inside the toggle, as the column closes; in a
        // narrower window, while its drawer is closed. A click on them opens the rail.
        let drawer_open = self.drawer.read(cx).is_open();
        let closed = match wide {
            true => 1. - shown,
            false => fade("bot-rail-drawer-closed", !drawer_open, PANEL, window, cx),
        };
        // While it is closed, the mark of a session's button says that something waits in it.
        let waits = closed * fade("bot-rail-waits", self.rail_waits, PANEL, window, cx);
        // The prototype's toggle: filled while the rail is open, its counts inside it.
        let toggle = div()
            .id(crate::bots::rail_toggle_id())
            .flex()
            .flex_none()
            .items_center()
            .h(design::BUTTON)
            .px(space::SM)
            .rounded(radius::CONTROL)
            .cursor_pointer()
            .aria_label(tip)
            .aria_expanded(open)
            .child(
                div()
                    .relative()
                    .flex_none()
                    .child(icon(Icon::PanelRight).size(px(15.)).text_color(p.mute))
                    // Where the kit's icon button has its badge, from its icon.
                    .when(waits > 0., |d| {
                        d.child(
                            div()
                                .id(crate::bots::rail_toggle_waiting_id())
                                .absolute()
                                .top(px(-5.5))
                                .right(px(-6.5))
                                .opacity(waits)
                                .reads("Waiting for you")
                                .child(Badge::alert())
                                .test_support(),
                        )
                    }),
            )
            .child(
                div()
                    .id(crate::bots::rail_toggle_counts_id())
                    .max_w(px(180. * closed))
                    .ml(space::SM * closed)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .opacity(closed)
                    .mono_code()
                    .reads(counts.clone())
                    .child(counts)
                    .test_support(),
            )
            .presses(move |_, _, cx| {
                page.update(cx, |page, cx| page.toggle_rail(&id, cx)).ok();
            });
        let toggle = selectable(toggle, open, move |d, hover, chosen| {
            d.bg(mix(p.hover.opacity(hover), p.sel, chosen))
                .text_color(mix(mix(p.mute, p.text, hover), p.text, chosen))
        });
        // Its tooltip says what a click does, as the kit's icon buttons' do.
        tipped(
            div().id("bot-rail-toggle-tip").flex_none().child(toggle),
            tip,
            28.,
            window,
            cx,
        )
        .into_any_element()
    }

    /// A task's card was clicked: the rail opens (the column, or the drawer of a narrower
    /// window) and its Tasks unfold, both by the shell, which keeps them for the bot, and the task
    /// unfolds and rings there.
    pub fn reveal_task(&mut self, task: u64, cx: &mut Context<Self>) {
        if self.bot.is_none() {
            return;
        }
        // The column is opened by the shell, which keeps it for the bot; a narrower window's
        // drawer opens here.
        if self.layout != Layout::Wide {
            self.drawer.update(cx, |drawer, cx| drawer.open(cx));
        }
        self.bot_tasks
            .update(cx, |tasks, cx| tasks.reveal(task, cx));
        cx.notify();
    }

    /// The bot whose page this is.
    pub fn bot_id(&self) -> Option<&str> {
        self.bot.as_ref().map(|head| head.bot.id.as_str())
    }

    /// Whether the section `section` of the bot's rail is unfolded, as the user left it for the
    /// bot; `None` until the window read what the daemon keeps.
    pub(super) fn bot_section_open(&self, section: &str, cx: &App) -> Option<bool> {
        match (self.bot_id(), self.shell.upgrade()) {
            (Some(bot), Some(shell)) => shell.read(cx).bot_section_open(bot, section),
            _ => Some(true),
        }
    }

    /// The heading of the section `section` of the bot's rail was clicked: kept for the bot.
    pub(super) fn set_bot_section(&self, section: &str, open: bool, cx: &mut App) {
        if let (Some(bot), Some(shell)) = (self.bot_id(), self.shell.upgrade()) {
            shell.update(cx, |shell, cx| {
                shell.set_bot_section(bot, section, open, cx)
            });
        }
    }

    /// The bot whose page this is, when its rail is a column (a wide window), not a drawer.
    pub fn rail_column_of_bot(&self) -> Option<&str> {
        (self.layout == Layout::Wide)
            .then_some(())
            .and(self.bot.as_ref())
            .map(|head| head.bot.id.as_str())
    }

    /// The bot's rail toggled from its header: the column closes or opens, kept for the bot; a
    /// narrower window's drawer opens.
    fn toggle_rail(&mut self, bot: &str, cx: &mut Context<Self>) {
        if self.layout != Layout::Wide {
            crate::timings::opened("panel", cx);
            self.drawer.update(cx, |drawer, cx| drawer.open(cx));
            return;
        }
        let open = !self.bot_rail_open(cx).unwrap_or(true);
        if let Some(shell) = self.shell.upgrade() {
            shell.update(cx, |shell, cx| shell.set_bot_rail(bot, open, cx));
        }
        cx.notify();
    }

    /// The section `index` of the page: it enters, after those before it, once the page arrived
    /// by a switch to its machine (the conversation's rows enter as their own).
    pub(super) fn section(&self, index: usize, section: impl IntoElement) -> AnyElement {
        match self.arrived {
            true => enter(
                ElementId::Name(format!("session-section-{}-{index}", self.key).into()),
                index,
                section,
            )
            .into_any_element(),
            false => section.into_any_element(),
        }
    }
}
