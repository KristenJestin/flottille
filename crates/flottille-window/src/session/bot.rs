//! The page of a session that is a bot's: its head, its rail and its sections, what it is told.

use crate::a11y::Told as _;
use crate::design::{self, Scale as _, radius, step};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui_design_system::color::mix;
use gpui_design_system::motion::{Motion, PANEL};
use gpui_design_system::popover::Toggle;
use gpui_design_system::{
    Badge, Popover, changing, enter, fade, icon, palette, presence, selectable, space, tipped,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, ElementId, Entity, InteractiveElement,
    IntoElement, ParentElement, Pixels, SharedString, Size, Stateful, StatefulInteractiveElement,
    Styled, TestSupportExt as _, WeakEntity, Window, div, px,
};

use super::SessionPage;
use super::column::{Column, WorkPlace};
use super::row::OfBot;
use crate::bots::ALL_PROJECTS;
use crate::coming::ComingDialogs;
use crate::listens::ListenList;
use crate::sentences::say;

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
    /// Where it works; `None` until its machine said it.
    pub works: Option<Works>,
    /// The sessions it launched, which its rail lists.
    pub sessions: Option<Entity<crate::bots::BotSessions>>,
}

/// Where a bot works, as its header says it.
#[derive(Clone, Debug, PartialEq)]
pub enum Works {
    Everywhere,
    In(Vec<WorksIn>),
}

/// A project of a bot's: its name on the bot's machine, its folder when that machine is this one,
/// and its row among the projects.
#[derive(Clone, Debug, PartialEq)]
pub struct WorksIn {
    pub name: String,
    pub folder: Option<String>,
    pub row: String,
}

impl Works {
    pub fn projects(&self) -> &[WorksIn] {
        match self {
            Self::Everywhere => &[],
            Self::In(projects) => projects,
        }
    }

    /// `atlas, garden`; past two, the first and how many more.
    pub fn said(&self) -> SharedString {
        match self {
            Self::Everywhere => ALL_PROJECTS.into(),
            Self::In(projects) => match projects.as_slice() {
                [] => say!("bot_page.where.none").into(),
                [one] => one.name.clone().into(),
                [one, two] => say!("bot_page.where.two", one = one.name, two = two.name).into(),
                [first, more @ ..] => say!(
                    "bot_page.where.more",
                    first = first.name,
                    others = more.len()
                )
                .into(),
            },
        }
    }
}

/// Whether each bot whose page was opened had some work, by its id: a page that opens again stands as
/// it did until its bot's work is read.
#[derive(Default)]
struct HadWork(HashMap<String, bool>);

impl gpui_kit::Global for HadWork {}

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
        let bot = head
            .as_ref()
            .map(|head| (head.bot.id.clone(), head.bot.name.clone()));
        self.bot_tasks
            .update(cx, |list, _| list.set_bot(bot, machine.clone()));
        if let Some(head) = &head {
            self.bot_listens.update(cx, |list, cx| {
                list.set_bot(&head.bot.name, machine.clone(), cx)
            });
            self.coming
                .update(cx, |list, cx| list.set_bot(&head.bot.name, machine, cx));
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
            self.make_bubbles(cx);
            let (page, list) = (cx.entity().downgrade(), self.coming.clone());
            self.coming_dialogs = Some(cx.new(|cx| ComingDialogs::new(page, list, cx)));
            cx.on_release(|page, cx| crate::bots::say_listening(&page.opened.id, false, cx))
                .detach();
        }
        self.queued
            .update(cx, |queued, cx| queued.set_at_once(at_once, cx));
        self.bot = head;
        self.give_bot(cx);
        self.place_talk(cx);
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

    /// The dialogs of what is coming for the bot whose page this is.
    pub fn coming_dialogs(&self) -> Option<&Entity<ComingDialogs>> {
        self.coming_dialogs.as_ref()
    }

    /// Shows all that is coming for the bot, the date `key` open when one is named: a bubble its work
    /// is in gives way.
    pub fn open_coming(&mut self, key: Option<String>, _: &mut Window, cx: &mut Context<Self>) {
        self.bubble_wanted.set(Some(false));
        if let Some(dialogs) = &self.coming_dialogs {
            dialogs.update(cx, |dialogs, cx| dialogs.show(key, cx));
        }
        cx.notify();
    }

    /// Change on the card of a date the bot set.
    pub fn change_date(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialogs) = &self.coming_dialogs {
            dialogs.update(cx, |dialogs, cx| dialogs.change(key, window, cx));
        }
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
    /// Whether the bot's rail is open: as the user left it for the bot (a session's is), else while
    /// it has something to show. `None` until the window read what the daemon keeps, or whether the
    /// bot has work.
    pub(super) fn bot_rail_open(&self, cx: &App) -> Option<bool> {
        let (Some(head), Some(shell)) = (&self.bot, self.shell.upgrade()) else {
            return Some(true);
        };
        match shell.read(cx).bot_rail_kept(&head.bot.id)? {
            Some(kept) => Some(kept),
            None if self.bot_tasks.read(cx).is_read() => Some(!self.rail.read(cx).is_idle(cx)),
            // As it was the last time its page was open, so that nothing moves as it opens again.
            None => cx.try_global::<HadWork>()?.0.get(&head.bot.id).copied(),
        }
    }

    /// Its work was read again: whether it has some is kept for the next time its page opens.
    pub(super) fn note_work(&self, cx: &mut Context<Self>) {
        let read = self.bot_tasks.read(cx).is_read();
        let Some(bot) = self.bot_id().filter(|_| read).map(str::to_owned) else {
            return;
        };
        let has = !self.rail.read(cx).is_idle(cx);
        let kept = cx.try_global::<HadWork>().and_then(|had| had.0.get(&bot));
        if kept != Some(&has) {
            cx.default_global::<HadWork>().0.insert(bot, has);
            cx.notify();
        }
    }

    /// The two bubbles of its header: where it works, and its work when the page has room for it
    /// nowhere else.
    fn make_bubbles(&mut self, cx: &mut Context<Self>) {
        let page = cx.entity();
        let weak = page.downgrade();
        self.bot_works = Some(cx.new(|cx| crate::bots::works(weak.clone(), cx)));
        let (tasks, rail) = (self.bot_tasks.clone(), self.rail.clone());
        self.bot_work = Some(cx.new(|cx| {
            // Its button says what they hold.
            cx.observe(&page, |_, _, cx| cx.notify()).detach();
            cx.observe(&tasks, |_, _, cx| cx.notify()).detach();
            cx.observe(&rail, |_, _, cx| cx.notify()).detach();
            let shown = weak.clone();
            Popover::new(
                "bot-work",
                move |open, toggle, window, cx| work_button(&shown, open, toggle, window, cx),
                move |_, cx| {
                    let page = weak.upgrade();
                    let rail = page
                        .filter(|page| page.read(cx).work_place() == Some(WorkPlace::Bubble))
                        .map(|page| page.read(cx).rail.clone());
                    div().w(design::WORK).children(rail).into_any_element()
                },
                cx,
            )
            .label(say!("bot_page.work"))
        }));
    }

    /// Where the bot works, once it is known.
    pub fn works(&self) -> Option<&Works> {
        self.bot.as_ref()?.works.as_ref()
    }

    /// Where the bot's work stands on its page; `None` until the page was laid out.
    pub(super) fn work_place(&self) -> Option<WorkPlace> {
        self.sheet.map(WorkPlace::of)
    }

    /// The column of its talk.
    pub(super) fn column(&self) -> Column {
        match (&self.bot, self.sheet) {
            (None, _) if self.over.is_some() => Column::Panel,
            (None, _) => Column::Session,
            (Some(_), sheet) => {
                Column::of_bot(sheet.map_or(design::WORK_BESIDE, |sheet| sheet.width))
            }
        }
    }

    /// The room the page has, which the window's own size does not say: where its talk and the
    /// bot's work stand follows it.
    pub(crate) fn set_sheet(&mut self, sheet: Size<Pixels>, cx: &mut Context<Self>) {
        if self.sheet == Some(sheet) {
            return;
        }
        self.sheet = Some(sheet);
        if self.bot.is_some() {
            // There is room for the work on the page: it leaves its bubble.
            if WorkPlace::of(sheet) != WorkPlace::Bubble {
                self.bubble_wanted.set(Some(false));
            }
            self.place_talk(cx);
            cx.notify();
        } else if self.change_open {
            self.sync_change(cx);
            self.place_change(cx);
            cx.notify();
        }
    }

    /// The conversation shown stands in the page's column, and the bot's work where the page has
    /// room for it.
    pub(super) fn place_talk(&mut self, cx: &mut Context<Self>) {
        let column = self.column();
        self.conversation
            .update(cx, |view, cx| view.set_column(column, cx));
        if let Some(sheet) = self.sheet.filter(|_| self.bot.is_some()) {
            self.rail
                .update(cx, |rail, cx| rail.stand(WorkPlace::of(sheet), sheet, cx));
        }
    }

    /// The bubble of its work opens at the next frame.
    pub(super) fn open_bubble(&self, cx: &mut Context<Self>) {
        crate::timings::opened("panel", cx);
        self.bubble_wanted.set(Some(true));
        cx.notify();
    }

    /// Opens what holds the details of the session over its page, where the page has no room for
    /// them: a bot's work in its bubble, a session's rail in its drawer.
    pub fn show_details(&self, cx: &mut Context<Self>) {
        match self.bot.is_some() {
            true => self.open_bubble(cx),
            false => self.drawer.update(cx, |drawer, cx| drawer.open(cx)),
        }
    }

    /// Another conversation is shown: what stood over the page leaves it.
    pub(super) fn leave_panels(&mut self, cx: &mut Context<Self>) {
        self.show_change(false, cx);
        self.drawer.update(cx, |drawer, cx| drawer.close(cx));
        self.bubble_wanted.set(Some(false));
    }

    /// Opens or closes the bubble of its work as it was asked to.
    pub(super) fn sync_bubble(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(place), Some(work)) = (self.work_place(), self.bot_work.clone()) else {
            return;
        };
        if let Some(open) = self.bubble_wanted.take() {
            let open = open && place == WorkPlace::Bubble;
            cx.defer_in(window, move |_, window, cx| {
                work.update(cx, |work, cx| match open {
                    true => work.open(window, cx),
                    false => work.close(window, cx),
                });
            });
        }
    }

    /// `talk` with the bot's work at its right or over it: its room eases to nothing as it closes,
    /// what it holds fading out at its own size, and back as it opens. `work` is where it stands
    /// and whether it is open, once both are known.
    pub(super) fn with_work(
        &self,
        talk: impl IntoElement,
        work: Option<(WorkPlace, bool)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let card = |d: Stateful<Div>| d.rounded(radius::CARD).bg(design::work(&p));
        let page = div().size_full().flex();
        match work {
            None | Some((WorkPlace::Bubble, _)) => page.child(talk),
            Some((WorkPlace::Beside, open)) => {
                let shown = fade("bot-rail-open", open, PANEL, window, cx);
                let after = space::LG;
                page.child(talk).child(
                    div()
                        .id("session-rail")
                        .flex_none()
                        .w((design::WORK + after) * shown)
                        .h_full()
                        .overflow_hidden()
                        // Closed, it is not drawn: nothing of it asks for a frame.
                        .when(shown > 0., |d| {
                            d.child(
                                div()
                                    .w(design::WORK + after)
                                    .h_full()
                                    .pr(after)
                                    .pb(after)
                                    .opacity(shown)
                                    .child(
                                        card(div().id("bot-work-card"))
                                            .size_full()
                                            .overflow_hidden()
                                            .child(self.rail.clone()),
                                    ),
                            )
                        })
                        .test_support(),
                )
            }
            Some((WorkPlace::Over, open)) => page
                .flex_col()
                .child(
                    div().w_full().flex_none().child(presence(
                        "bot-work-over",
                        open,
                        div().px(space::LG).pb(step::SNUG).child(
                            card(div().id("session-rail"))
                                .w_full()
                                .child(self.rail.clone())
                                .test_support(),
                        ),
                    )),
                )
                .child(div().flex_1().min_h_0().w_full().flex().child(talk)),
        }
        .into_any_element()
    }

    /// Whether the bot's work is in sight where it stands beside the talk or over it.
    fn work_shown(&self, cx: &App) -> bool {
        self.work_place() != Some(WorkPlace::Bubble) && self.bot_rail_open(cx).unwrap_or(false)
    }

    /// A task's card was clicked: the bot's work opens (on its page, or in its bubble) and its
    /// Tasks unfold, both by the shell, which keeps them for the bot, and the task
    /// unfolds and rings there.
    pub fn reveal_task(&mut self, task: u64, cx: &mut Context<Self>) {
        if self.bot.is_none() {
            return;
        }
        // On its page it is opened by the shell, which keeps it for the bot; its bubble opens here.
        if self.work_place() == Some(WorkPlace::Bubble) {
            self.open_bubble(cx);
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

    /// The bot whose page this is, when its work stands on the page, not in a bubble.
    pub fn rail_column_of_bot(&self) -> Option<&str> {
        self.bot_id()
            .filter(|_| self.work_place() != Some(WorkPlace::Bubble))
    }

    /// The bot's work toggled from its header, where it stands on the page: it closes or opens,
    /// kept for the bot.
    fn toggle_rail(&mut self, cx: &mut Context<Self>) {
        let open = !self.bot_rail_open(cx).unwrap_or(false);
        if let (Some(bot), Some(shell)) = (self.bot_id(), self.shell.upgrade()) {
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

/// The button of a bot's work: how many tasks and agents it has, filled while the work is in
/// sight; a click opens or closes it, on the page or in its bubble.
fn work_button(
    page: &WeakEntity<SessionPage>,
    bubble_open: bool,
    toggle: Toggle,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Some(shown) = page.upgrade() else {
        return div().into_any_element();
    };
    let p = palette(cx);
    let shown = shown.read(cx);
    let bubble = shown.work_place() == Some(WorkPlace::Bubble);
    let open = bubble_open || shown.work_shown(cx);
    let waits = shown.rail_waits && !open;
    let counts = SharedString::from(flottille_protocol::words::rail_counts(
        shown.bot_tasks.read(cx).tasks().open.len(),
        shown.rail.read(cx).bot_agents(cx).len(),
    ));
    // While it is closed, the mark of a session's button says that something waits in it.
    let waits = fade("bot-rail-waits", waits, PANEL, window, cx);
    let page = page.clone();
    let focus = toggle.focus().clone();
    let button = div()
        .id(crate::bots::rail_toggle_id())
        .track_focus(&focus)
        .flex()
        .flex_none()
        .items_center()
        .gap(space::SM)
        .h(design::BUTTON)
        .px(step::SNUG)
        .rounded(radius::CONTROL)
        .cursor_pointer()
        .aria_label(say!("bot_page.work"))
        .aria_expanded(open)
        .child(
            div()
                .relative()
                .flex_none()
                .child(icon(crate::glyphs::WORK).size(px(18.)).text_color(p.mute))
                // Where the kit's icon button has its badge, from its icon.
                .when(waits > 0., |d| {
                    d.child(
                        div()
                            .id(crate::bots::rail_toggle_waiting_id())
                            .absolute()
                            .top(px(-5.5))
                            .right(px(-6.5))
                            .opacity(waits)
                            .reads(say!("bot_page.waits"))
                            .child(Badge::alert())
                            .test_support(),
                    )
                }),
        )
        .child(
            div()
                .id(crate::bots::rail_toggle_counts_id())
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_interface()
                .reads(counts.clone())
                .child(changing("bot-rail-toggle-said", counts, |said| {
                    div().child(said).into_any_element()
                }))
                .test_support(),
        )
        .presses(move |_, window, cx| match bubble {
            true => toggle.call(window, cx),
            false => {
                page.update(cx, |page, cx| page.toggle_rail(cx)).ok();
            }
        });
    let button = selectable(button, open, move |d, hover, chosen| {
        d.bg(mix(p.hover.opacity(hover), p.card2, chosen))
            .text_color(mix(mix(p.mute, p.text, hover), p.text, chosen))
    });
    // Its tooltip says what it is, as the kit's icon buttons' do.
    let button = div().id("bot-rail-toggle-tip").flex_none().child(button);
    match bubble_open {
        true => button.into_any_element(),
        false => tipped(button, say!("bot_page.work"), 32., window, cx).into_any_element(),
    }
}
