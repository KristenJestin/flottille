//! The "Bots" section of the list at the left: its heading, a machine's heading, a row per bot.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_design_system::motion::PANEL;
use gpui_design_system::{
    Button, Icon, Item, Listing, Menu, TreeRow, changing, fade, palette, presence, space,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, Styled, TestSupportExt as _, WeakEntity, Window, div, px,
};

use super::avatar::{avatar, face, row_face_id, same_pictures, status_mark};
use super::{
    ALL_HIDDEN, NEW_BOT, NO_BOT_YET, ROW_AVATAR, all_hidden_id, bot_machine_mark_id,
    bot_row_avatar_id, bot_row_id, bot_row_line_id, bots_heading_id, bots_machine_id, new_bot_id,
    no_bot_id, section_id,
};
use crate::a11y::Told as _;
use crate::design::Scale as _;
use crate::face::FaceSize;
use crate::model::{Bot, BotLook, BotStatus, Launched};
use crate::shell::Shell;
use crate::state::StateIcon;

/// What the unread dot of a bot's row means.
pub(super) const UNREAD: &str = "Something new";

/// What the Bots section shows of a bot beside its look: its status, how many sessions it
/// launched are open, the icon of its state, its menu.
#[derive(Clone)]
pub struct Shown {
    pub status: BotStatus,
    pub launched: Launched,
    /// It waits alone for its usage limit to be over: until when, in its row's words.
    pub waits: Option<String>,
    /// A message it told waits to be seen: an unread notification of its conversation.
    pub unread: bool,
    pub icon: Entity<StateIcon>,
    pub menu: Entity<Menu>,
}

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        self.status == other.status
            && self.launched == other.launched
            && self.waits == other.waits
            && self.unread == other.unread
            && self.icon == other.icon
            && self.menu == other.menu
    }
}

/// The Bots section, above the projects: its heading is the Projects heading, with a "+" for New
/// bot; it does not fold.
pub struct BotsSection {
    shell: WeakEntity<Shell>,
    bots: Vec<Bot>,
    list: Listing<Entry>,
    selected: Option<String>,
    pictures: HashMap<String, Arc<gpui_kit::Image>>,
    /// How many requests of each bot wait for the user (its questions, its held requests), as the
    /// bells say them.
    questions: HashMap<String, usize>,
    /// Each bot's status, its sessions, its state's icon and its menu.
    shown: HashMap<String, Shown>,
    /// The bots were read once: until then, an empty list says nothing.
    read: bool,
    /// The bots this machine hides, by their ids (#2101): their rows fold away.
    hidden: Vec<String>,
    /// The machines, this one first, as the sidebar marks them: a bot of another machine says its
    /// own on its row.
    homes: Vec<crate::model::Home>,
    /// The projects are shown by machine: the bots are grouped as they are, each machine's under
    /// its heading.
    grouped: bool,
    /// How many times it was rendered: a scenario counts what its faces cost.
    renders: usize,
}

impl BotsSection {
    pub fn new(shell: WeakEntity<Shell>) -> Self {
        Self {
            shell,
            bots: Vec::new(),
            list: Listing::default(),
            selected: None,
            pictures: HashMap::new(),
            questions: HashMap::new(),
            shown: HashMap::new(),
            read: false,
            hidden: Vec::new(),
            homes: Vec::new(),
            grouped: false,
            renders: 0,
        }
    }

    pub fn bots(&self) -> &[Bot] {
        &self.bots
    }

    /// The picture the row of the bot `id` draws.
    pub fn picture(&self, id: &str) -> Option<&Arc<gpui_kit::Image>> {
        self.pictures.get(id)
    }

    /// The bot whose row is chosen.
    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    /// How many times the section was rendered.
    pub fn renders(&self) -> usize {
        self.renders
    }

    pub fn set(
        &mut self,
        bots: Vec<Bot>,
        selected: Option<String>,
        pictures: HashMap<String, Arc<gpui_kit::Image>>,
        cx: &mut Context<Self>,
    ) {
        if !self.read
            || self.bots != bots
            || self.selected != selected
            || !same_pictures(&self.pictures, &pictures)
        {
            self.read = true;
            self.bots = bots;
            self.selected = selected;
            self.pictures = pictures;
            cx.notify();
        }
    }

    /// What this machine hides, the machines and whether the bots are grouped by machine.
    pub fn set_view(
        &mut self,
        hidden: Vec<String>,
        homes: Vec<crate::model::Home>,
        grouped: bool,
        cx: &mut Context<Self>,
    ) {
        if self.hidden != hidden || self.homes != homes || self.grouped != grouped {
            self.hidden = hidden;
            self.homes = homes;
            self.grouped = grouped;
            cx.notify();
        }
    }

    /// The machine `bot` runs on, as the sidebar marks it; `None` for this machine's own.
    pub fn home_of(&self, bot: &Bot) -> Option<crate::model::Home> {
        home_of(&self.homes, bot)
    }

    /// Whether the bot `id` has its row: this machine does not hide it, or something of it waits for
    /// the user, which nothing else would say.
    fn shows(&self, id: &str) -> bool {
        let needs_you = |shown: &Shown| matches!(shown.status, crate::model::BotStatus::NeedsYou);
        !self.hidden.iter().any(|hidden| hidden == id) || self.shown.get(id).is_some_and(needs_you)
    }

    /// The rows in their order: the bots this machine shows, each machine's under its heading
    /// while they are grouped by machine (this one first, as the projects' sections are).
    fn entries(&self) -> Vec<(String, Entry)> {
        let shown: Vec<&Bot> = self.bots.iter().filter(|bot| self.shows(&bot.id)).collect();
        let row = |bot: &Bot| (bot.id.clone(), Entry::Bot(Box::new(bot.clone())));
        if !self.grouped {
            return shown.into_iter().map(row).collect();
        }
        let mut machines: Vec<crate::model::Home> = Vec::new();
        for bot in &shown {
            let home = home_of(&self.homes, bot)
                .or_else(|| self.homes.iter().find(|home| home.here).cloned());
            if let Some(home) = home
                && !machines.iter().any(|known| known.machine == home.machine)
            {
                machines.push(home);
            }
        }
        let at = |home: &crate::model::Home| {
            self.homes
                .iter()
                .position(|known| known.machine == home.machine)
                .unwrap_or(usize::MAX)
        };
        machines.sort_by_key(at);
        let mut entries = Vec::new();
        for home in machines {
            entries.push((
                format!("machine:{}", home.machine),
                Entry::Machine(home.clone()),
            ));
            entries.extend(
                shown
                    .iter()
                    .filter(|bot| match &bot.machine {
                        Some(machine) => *machine == home.machine,
                        None => home.here,
                    })
                    .map(|bot| row(bot)),
            );
        }
        entries
    }

    /// The bot whose page is open.
    pub fn set_selected(&mut self, selected: Option<String>, cx: &mut Context<Self>) {
        if self.selected != selected {
            self.selected = selected;
            cx.notify();
        }
    }

    /// Each bot's status, its sessions, its state's icon and its menu.
    pub fn set_shown(&mut self, shown: HashMap<String, Shown>, cx: &mut Context<Self>) {
        if self.shown != shown {
            self.shown = shown;
            cx.notify();
        }
    }

    /// How many requests of the bot `id` wait for the user.
    pub fn waiting(&self, id: &str) -> usize {
        self.questions.get(id).copied().unwrap_or(0)
    }

    /// The bots a request of which waits for the user.
    pub fn all_waiting(&self) -> HashSet<String> {
        self.questions
            .iter()
            .filter(|(_, waiting)| **waiting > 0)
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// How many requests of each bot wait for the user.
    pub fn set_questions(&mut self, questions: HashMap<String, usize>, cx: &mut Context<Self>) {
        if self.questions != questions {
            self.questions = questions;
            cx.notify();
        }
    }
}

/// A row of the Bots section: a bot, or the heading of a machine's bots while they are grouped by
/// machine.
#[derive(Clone)]
enum Entry {
    Machine(crate::model::Home),
    Bot(Box<Bot>),
}

/// The machine `bot` runs on, among `homes`; `None` for this machine's own. One the machines do
/// not list yet is marked as a machine whose state is not known, as a session's is.
fn home_of(homes: &[crate::model::Home], bot: &Bot) -> Option<crate::model::Home> {
    let machine = bot.machine.as_ref()?;
    Some(
        homes
            .iter()
            .find(|home| &home.machine == machine)
            .cloned()
            .unwrap_or_else(|| crate::model::Home {
                machine: machine.clone(),
                here: false,
                icon: "desktop".to_owned(),
                colour: "grey".to_owned(),
                state: String::new(),
                offline: false,
                project: String::new(),
            }),
    )
}

/// How wide a machine's mark is after a bot's state on its row: its gap, its icon and the room its
/// badge hangs into.
const MACHINE_MARK_WIDTH: f32 = 8. + 14. + 4.;

/// The mark of the machine of a bot of another machine on its row, the one a project's row has; it
/// unfolds and fades in, and folds away and fades out, as it comes and goes (the bots grouped by
/// machine, whose heading has it).
fn machine_mark(
    bot: &Bot,
    home: Option<&crate::model::Home>,
    shown: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let t = fade(
        ElementId::Name(format!("bot-machine-fade-{}", bot.id).into()),
        shown && home.is_some(),
        gpui_design_system::motion::HOVER,
        window,
        cx,
    );
    let Some(home) = home.filter(|_| t > 0.0) else {
        return div().into_any_element();
    };
    div()
        .flex_none()
        .w(px(MACHINE_MARK_WIDTH * t))
        // Cut only while it unfolds: at rest its badge hangs out of its icon whole, as a
        // project's does.
        .when(t < 1.0, |d| d.overflow_hidden())
        .opacity(t)
        .child(
            div()
                .id(bot_machine_mark_id(&bot.id))
                .pl(space::SM)
                // The mark says it to a client.
                .noted(SharedString::from(home.said()))
                .child(crate::tree::machine_mark(
                    ElementId::Name(format!("bot-machine-icon-{}", bot.id).into()),
                    home,
                    gpui_design_system::MarkSize::Medium,
                    None,
                ))
                .test_support(),
        )
        .into_any_element()
}

/// The heading of a machine's bots while they are grouped by machine: its mark and its name, as
/// the heading of its projects' section, greyed while it is off. It does not fold: the Bots
/// section does not.
fn machine_heading(home: &crate::model::Home, window: &mut Window, cx: &mut App) -> AnyElement {
    let (id, mark) = (
        ElementId::Name(format!("bots-machine-mark-{}", home.machine).into()),
        home.clone(),
    );
    let row = crate::tree::TreeLevel::Project
        .row(bots_machine_id(&home.machine), home.machine.clone())
        .foldable(false)
        .leading_with(move |fill| {
            crate::tree::machine_mark(
                id.clone(),
                &mark,
                gpui_design_system::MarkSize::Large,
                Some(fill),
            )
        });
    let greyed = fade(
        ElementId::Name(format!("bots-machine-greyed-{}", home.machine).into()),
        home.offline,
        PANEL,
        window,
        cx,
    );
    div()
        .opacity(1.0 - crate::tree::GREYED * greyed)
        .child(row)
        .into_any_element()
}

impl Render for BotsSection {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        crate::timings::built::<Self>(cx);
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        let entries = self.entries();
        self.list.sync(entries, now, reduce);
        let p = palette(cx);
        let mut rows: Vec<AnyElement> = Vec::new();
        for row in self.list.rows() {
            let bot = match row.value.clone() {
                Entry::Bot(bot) => *bot,
                Entry::Machine(home) => {
                    rows.push(
                        Item::new(
                            ElementId::Name(format!("bot-item-{}", row.key).into()),
                            row.placement,
                            machine_heading(&home, window, cx),
                        )
                        .into_any_element(),
                    );
                    continue;
                }
            };
            let picture = self.pictures.get(&bot.id).cloned();
            let opens = self.shell.clone();
            let id = bot.id.clone();
            let waiting = self.questions.get(&bot.id).copied().unwrap_or(0);
            let shown = self.shown.get(&bot.id).cloned();
            let status = shown
                .as_ref()
                .map_or(BotStatus::Idle, |shown| shown.status.clone());
            // Its dot says that something waits: the click brings that card in sight (#2217).
            let waits = status == BotStatus::NeedsYou;
            let launched = shown
                .as_ref()
                .map(|shown| shown.launched)
                .unwrap_or_default();
            let is_face = matches!(bot.look, BotLook::Face { .. });
            let mark = status_mark(
                &format!("bot-row-{}", bot.id),
                &status,
                is_face,
                shown.as_ref().is_some_and(|shown| shown.unread),
                shown.as_ref().map(|shown| shown.icon.clone()),
                window,
                cx,
            );
            // A face is drawn at the row's size.
            let leading = face(
                &bot,
                row_face_id(&bot.id),
                FaceSize::Row,
                waiting > 0,
                window,
                cx,
            )
            .unwrap_or_else(|| avatar(&bot, ROW_AVATAR, picture, waiting > 0, window, cx));
            // As far from the left of the chosen fill as from its top and its bottom: what the
            // row's height leaves around it, in place of the row's own inset.
            let inset = px((gpui_design_system::rows::TWO_LINES - ROW_AVATAR) / 2.);
            let leading = div()
                .id(bot_row_avatar_id(&bot.id))
                .flex_none()
                .ml(inset - space::SM)
                .size(px(ROW_AVATAR))
                .flex()
                .items_center()
                .justify_center()
                .child(leading)
                .test_support();
            // Until when it waits at its usage limit, else how many sessions it launched are open,
            // its state being its mark's to say (#2112):
            // the line unfolds with the first and folds away with the last, the count cross-fading.
            let line_id = bot_row_line_id(&bot.id);
            let changes = ElementId::Name(format!("bot-row-sessions-{}", bot.id).into());
            let ink = p.faint;
            let line = gpui_design_system::presence_of(
                ElementId::Name(format!("bot-row-line-block-{}", bot.id).into()),
                shown
                    .as_ref()
                    .and_then(|shown| shown.waits.clone())
                    .or_else(|| launched.said())
                    .map(SharedString::from),
                move |said| {
                    changing(changes, said.clone(), move |count| {
                        div()
                            .id(line_id)
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .mono_code()
                            .text_color(ink)
                            .reads(count.clone())
                            .child(count)
                            .test_support()
                            .into_any_element()
                    })
                    .into_any_element()
                },
            );
            // Its machine's mark after its state's, when it is another machine's: grouped by
            // machine, its heading says it.
            let home = home_of(&self.homes, &bot);
            let machine = machine_mark(&bot, home.as_ref(), !self.grouped, window, cx);
            let trailing = div().flex().items_center().child(mark).child(machine);
            let mut line_row =
                TreeRow::new(bot_row_id(&bot.id), SharedString::from(bot.name.clone()))
                    .leading(leading)
                    .second(line)
                    .trailing(trailing)
                    .selected(self.selected.as_deref() == Some(bot.id.as_str()))
                    .on_click(move |_, window, cx| {
                        opens
                            .update(cx, |shell, cx| {
                                shell.open_bot(&id, window, cx);
                                if waits {
                                    shell.seek_waiting(&id, cx);
                                }
                            })
                            .ok();
                    });
            if let Some(shown) = shown {
                line_row = line_row.menu(shown.menu);
            }
            rows.push(
                Item::new(
                    ElementId::Name(format!("bot-item-{}", row.key).into()),
                    row.placement,
                    line_row,
                )
                .into_any_element(),
            );
        }
        let makes = self.shell.clone();
        let new_bot =
            Button::icon(new_bot_id(), Icon::Plus, NEW_BOT).on_click(move |_, window, cx| {
                makes.update(cx, |shell, cx| shell.new_bot(window, cx)).ok();
            });
        let heading = crate::tree::section_heading(bots_heading_id(), "Bots", new_bot, cx);
        // While there is no bot, a quiet line under the heading; it folds away with the first.
        let none = div()
            .id(no_bot_id())
            .px(space::XS)
            .pb(space::XS)
            .text_detail()
            .text_color(p.faint)
            .reads(NO_BOT_YET)
            .child(NO_BOT_YET)
            .test_support();
        // A bot hidden on this machine is no reason to say there is none.
        let empty = self.read && self.bots.is_empty() && self.list.rows().next().is_none();
        // Every bot hidden: one faint line, and nothing else.
        let all_hidden =
            self.read && !self.bots.is_empty() && !self.bots.iter().any(|bot| self.shows(&bot.id));
        let hidden_line = div()
            .id(all_hidden_id())
            .px(space::XS)
            .pb(space::XS)
            .text_detail()
            .text_color(p.faint)
            .reads(ALL_HIDDEN)
            .child(ALL_HIDDEN)
            .test_support();
        div()
            .id(section_id())
            .flex()
            .flex_col()
            .pb(space::SM)
            .child(heading)
            .child(presence("bots-none-block", empty, none))
            .child(presence("bots-all-hidden-block", all_hidden, hidden_line))
            .children(rows)
            .test_support()
    }
}
