//! The bots in the window (`docs/bots.md`): the sidebar's "Bots" section above the projects, its
//! heading the Projects heading with a "+" (New bot), one row per bot with its avatar, its name,
//! its state and how many sessions it launched are open; the dialog that makes one; and the
//! settings of a bot, from its page's "⋯" or its row's menu: role, mode, models,
//! scope, look, Mark as default and Remove bot…. There is no Stop and no Start: a bot is always on.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_design_system::color::mix;
use gpui_design_system::motion::PANEL;
use gpui_design_system::{
    Button, ChipOption, ChipPicker, ChoiceRow, Chosen, Field, Icon, Item, ListCard, ListRow,
    Listing, Menu, ModelChoice, Segmented, Select, SelectOption, Swatch, Swatches, Switch, Toast,
    TreeRow, Type as _, changed, changing, fade, icon, palette, presence, presence_of, space,
    tipped,
};
use gpui_kit::base::input::{Input, InputEvent, InputState, TextareaState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, Focusable as _,
    InteractiveElement, IntoElement, ParentElement, Render, ScrollAnchor, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, TestSupportExt as _, WeakEntity, Window,
    div, img, px,
};
use serde_json::{Value, json};

use crate::a11y::Told as _;
use crate::commands::{boxed, line_field, problem_line, spaced, stack};
use crate::face::{
    Expression, Eyes, Face, FaceSize, Head, Locked, Look, Mark, PALETTE, Reaction, Style, Temper,
    Top, hat_of, look_of,
};
use crate::face_maker::{self, Act, Being, Family, Free, Maker};
use crate::link::BotReaction;
use crate::machines::{COLOURS, shade};
use crate::model::{Bot, BotLook, BotStatus, Launched};
use crate::opening::{For, Opened};
use crate::shell::Shell;
use crate::state::StateIcon;

/// The placeholder of a new bot's role, which starts empty.
pub const ROLE_PLACEHOLDER: &str = "What this bot may do alone, and what it asks you first";
/// "New bot", at the end of the section.
pub const NEW_BOT: &str = "New bot";
/// "All projects", the scope that follows the projects as they are registered.
pub const ALL_PROJECTS: &str = "All projects";
/// What the role's field says under it: what no role changes.
pub const GATE_STAYS_YOURS: &str = "Requests of the gate stay yours whatever the role says.";
/// The ⋯ menu's entries of a bot's page.
pub const SETTINGS_ENTRY: &str = "Settings…";
pub const NOTEBOOK_ENTRY: &str = "Notebook";
pub const MEMORY_ENTRY: &str = "Memory";
/// The switch of the ⋯ menu that shows the bot's work beside what it tells the user.
pub const SHOW_WORK: &str = "Show its work";
pub const MARK_DEFAULT: &str = "Mark as default";
pub const REMOVE_BOT: &str = "Remove bot…";
/// The entry of a bot's menus that shows it again, while this machine hides it.
pub const SHOW_HERE: &str = "Show on this machine";
/// What the empty Bots section says under its heading.
pub const NO_BOT_YET: &str = "No bot yet.";
/// What the Bots section says when this machine hides every bot.
pub const ALL_HIDDEN: &str = "Every bot is hidden on this machine";
/// The side of a bot's avatar on its row, and in its page's header (#2042).
pub const ROW_AVATAR: f32 = 36.;
pub const PAGE_AVATAR: f32 = 40.;

/// The ⋯ menu's entry of a bot's routines: how many it owns.
pub fn routines_entry(count: usize) -> String {
    format!("Routines ({count})")
}

/// The icons a bot may wear: the kit's, by the name the daemon keeps.
pub const BOT_ICONS: [(&str, &str, Icon); 8] = [
    ("terminal", "Terminal", Icon::Terminal),
    ("service", "Server", Icon::Service),
    ("search", "Search", Icon::Search),
    ("bell", "Bell", Icon::Bell),
    ("key", "Key", Icon::Key),
    ("branch", "Branch", Icon::Branch),
    ("folder", "Folder", Icon::Folder),
    ("clock", "Clock", Icon::Clock),
];

/// The face drawn in a bot's row of the sidebar.
pub fn row_face_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-row-face-{id}").into())
}
/// The face drawn on a bot's page header.
pub fn page_face_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-page-face-{id}").into())
}

/// The expression named `said`; loading for a name the window does not know.
pub fn face_expression(said: &str) -> Expression {
    Expression::named(said).unwrap_or(Expression::Loading)
}

/// What a bot's face shows: the expression its daemon says (`expression` of a bot), the one
/// answer of every client. A bot of a machine of before is said none: its state gives it, asking
/// while something of it waits for the user (`waiting`).
pub fn face_of(bot: &Bot, waiting: bool) -> Expression {
    match &bot.expression {
        Some(said) => face_expression(said),
        None => face_expression(flottille_core::bot::face_expression(&bot.state, waiting)),
    }
}

/// The bots that listen: a message the user sent each from its page waits to be read. Its face is
/// busy meanwhile wherever it is drawn, before its daemon says it (#2118, #2317).
#[derive(Default)]
struct Listening(HashSet<String>);

impl gpui_kit::Global for Listening {}

/// Says whether the bot `id` listens; every face of it follows.
pub(crate) fn say_listening(id: &str, listens: bool, cx: &mut App) {
    if listens_now(id, cx) == listens {
        return;
    }
    let said = &mut cx.default_global::<Listening>().0;
    match listens {
        true => said.insert(id.to_owned()),
        false => said.remove(id),
    };
    cx.refresh_windows();
}

fn listens_now(id: &str, cx: &App) -> bool {
    cx.try_global::<Listening>()
        .is_some_and(|said| said.0.contains(id))
}

/// What the face of each bot last played, by its machine and its id: every face of it plays it,
/// wherever it is drawn.
#[derive(Default)]
struct Reactions(HashMap<(Option<String>, String), Reaction>);

impl gpui_kit::Global for Reactions {}

/// Something of a bot's went well or wrong: every face of it plays it once, now.
pub(crate) fn say_reaction(said: BotReaction, cx: &mut App) {
    let kind = match said.error {
        true => Expression::Error,
        false => Expression::Done,
    };
    let reaction = Reaction {
        kind,
        nth: said.nth,
    };
    let played = &mut cx.default_global::<Reactions>().0;
    played.insert((said.machine, said.bot), reaction);
    cx.refresh_windows();
}

fn reaction_of(bot: &Bot, cx: &App) -> Option<Reaction> {
    let played = &cx.try_global::<Reactions>()?.0;
    played.get(&(bot.machine.clone(), bot.id.clone())).copied()
}

/// The head named `name`, a squircle for a name it does not know.
fn face_head(name: &str) -> Head {
    Head::ALL
        .into_iter()
        .find(|head| head.name() == name)
        .unwrap_or(Head::Squircle)
}

/// The shade of a face's or an icon's colour as its look says it: a name of the palette in its own
/// shade, any `#rrggbb` in the shade the face's rule gives it ([`crate::face::free_shade`]), light
/// enough for the dark eyes and glyph drawn on it.
pub fn face_shade(colour: &str) -> gpui_kit::Hsla {
    match gpui_design_system::color::parse_hex(colour) {
        Some(free) if flottille_core::bot::is_hex(colour) => crate::face::free_shade(free),
        _ => shade(colour),
    }
}

/// The bot's face, when its look is one: `id` its element (`docs/bots.md`, "Its face"); a view of
/// its own, so that what it moves redraws it alone where GPUI can ([`Face::view`]). Its expression
/// is the one its daemon says, wherever it is ([`face_of`], `waiting` whether something of a bot of
/// a machine of before waits), or busy while it listens at rest ([`say_listening`]).
pub fn face(
    bot: &Bot,
    id: ElementId,
    size: FaceSize,
    waiting: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let BotLook::Face {
        head,
        colour,
        mouth,
        style,
    } = &bot.look
    else {
        return None;
    };
    let expression = match face_of(bot, waiting) {
        Expression::Awake | Expression::Asleep | Expression::Waiting | Expression::Unread
            if listens_now(&bot.id, cx) =>
        {
            Expression::Busy
        }
        said => said,
    };
    let face = Face::new(id, face_head(head), face_shade(colour), expression)
        .size(size)
        .mouth(*mouth)
        .style(*style)
        .since(bot.unread_since)
        .reaction(reaction_of(bot, cx))
        .life(format!(
            "{}/{}",
            bot.machine.as_deref().unwrap_or_default(),
            bot.id
        ))
        .view(window, cx);
    Some(face)
}

/// The face of the bot `id` where its avatar is drawn (a session's row).
pub fn avatar_face_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-face-{id}").into())
}

pub fn section_id() -> ElementId {
    "bots-section".into()
}
/// The section's heading, the Projects heading's twin.
pub fn bots_heading_id() -> ElementId {
    "bots-heading".into()
}
pub fn bot_row_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-row-{id}").into())
}
/// The "+" of the section's heading.
pub fn new_bot_id() -> ElementId {
    "new-bot".into()
}
/// The line of the empty section.
pub fn no_bot_id() -> ElementId {
    "bots-none".into()
}
/// The line of the section when this machine hides every bot.
pub fn all_hidden_id() -> ElementId {
    "bots-all-hidden".into()
}
/// A bot's row's second line: its state and how many sessions it launched are open.
pub fn bot_row_line_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-row-line-{id}").into())
}
/// A bot's avatar on its row, and in its page's header.
pub fn bot_row_avatar_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-row-avatar-{id}").into())
}
pub fn bot_page_avatar_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-page-avatar-{id}").into())
}
/// The Settings button of a bot's page's header.
pub fn bot_settings_button_id() -> ElementId {
    "bot-settings".into()
}
/// The menu a right click on a bot's row opens.
pub fn bot_row_menu_id(id: &str) -> String {
    format!("bot-row-menu-{id}")
}

/// The toggle of a bot's page's header that opens and closes its rail (#2124), and what it says
/// the rail holds while it is closed (`2 tasks · 1 agent`).
pub fn rail_toggle_id() -> ElementId {
    "bot-rail-toggle".into()
}
pub fn rail_toggle_counts_id() -> ElementId {
    "bot-rail-toggle-counts".into()
}
/// Its mark, while the rail is closed and something waits for the user in it.
pub fn rail_toggle_waiting_id() -> ElementId {
    "bot-rail-toggle-waiting".into()
}

pub fn bot_state_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-state-{id}").into())
}
pub fn bot_menu_id() -> ElementId {
    BOT_MENU.into()
}
const BOT_MENU: &str = "bot-menu";
pub fn bot_settings_entry_id() -> ElementId {
    "bot-menu-settings".into()
}
pub fn bot_notebook_entry_id() -> ElementId {
    "bot-menu-notebook".into()
}
pub fn bot_memory_entry_id() -> ElementId {
    "bot-menu-memory".into()
}
pub fn bot_done_entry_id() -> ElementId {
    "bot-menu-done".into()
}
pub fn bot_work_entry_id() -> ElementId {
    "bot-menu-work".into()
}
/// The "Show its work" switch of a bot's row's menu.
pub fn bot_row_work_entry_id(id: &str) -> ElementId {
    ElementId::Name(format!("{}-work", bot_row_menu_id(id)).into())
}
pub fn bot_default_entry_id() -> ElementId {
    "bot-menu-default".into()
}
pub fn bot_remove_entry_id() -> ElementId {
    "bot-menu-remove".into()
}
pub fn bot_routines_entry_id() -> ElementId {
    "bot-menu-routines".into()
}
/// Hide on this machine, in a bot's page's "⋯" (#2101).
pub fn bot_hide_entry_id() -> ElementId {
    "bot-menu-hide".into()
}
/// Hide on this machine, in a bot's row's menu.
pub fn bot_row_hide_entry_id(id: &str) -> ElementId {
    ElementId::Name(format!("{}-hide", bot_row_menu_id(id)).into())
}
/// The mark of the machine a bot of another machine runs on, on its row: its icon in its colour,
/// its name and state in its tooltip, as a project's row of another machine has it.
pub fn bot_machine_mark_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-machine-{id}").into())
}
/// The same mark in its page's header.
pub fn bot_page_machine_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-page-machine-{id}").into())
}
/// The heading of a machine's bots, while the projects are shown by machine.
pub fn bots_machine_id(machine: &str) -> ElementId {
    ElementId::Name(format!("bots-machine-{machine}").into())
}

/// What an answer of the daemon about bots is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    /// `bot.create`, with the face sent (null for another look), of which its machine may keep a
    /// part, for the New bot it was asked from ([`NewBot::answered`]); with the provider chosen, which
    /// one of before does not take.
    Created {
        sent: Value,
        provider: Option<String>,
        machine: Option<String>,
        asked: For,
    },
    /// `bot.set` of this bot, with the face sent, for the settings it was asked from
    /// ([`BotSettings::answered`]), or no form from a menu.
    Set(String, Value, For),
    /// `bot.set` of this bot's "Show its work": only a failure is said, the switch says the rest.
    ShowWork(String),
    /// `bot.remove` of this bot, for the confirmation it was asked from.
    Removed(String, For),
    /// `bot.show` of this bot, read for its picture.
    Shown(String),
    /// `bot.show` of this bot on its machine, read to open its settings.
    Settings(String),
    /// `project.list` of the bot's machine, the projects its settings offer; the bot as it was
    /// read.
    Projects(Box<Bot>),
    /// `bot.notebook` of this bot on its machine, read to show it.
    Notebook(String),
    /// `provider.list` of this machine, read for the dialog of a bot of it.
    Providers(String),
    /// `routine.list` of the bot's machine, read for the routines its settings list.
    Routines(String),
    /// `routine.list` of the bot's machine, read for how many routines it owns, which its menus
    /// say (#2042).
    Owned(String),
}

/// The `#rrggbb` of a colour picked.
fn hex_of(colour: gpui_kit::Hsla) -> String {
    let c = gpui_kit::Rgba::from(colour);
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    format!("#{:02x}{:02x}{:02x}", byte(c.r), byte(c.g), byte(c.b))
}

/// The `#rrggbb` of a colour of the swatches.
pub fn colour_hex(at: usize) -> String {
    format!("#{:06x}", COLOURS[at.min(COLOURS.len() - 1)].2)
}

/// The colour of a bot's look: its own, its face's, or grey for an icon or a picture's ground.
fn ground(look: &BotLook) -> gpui_kit::Hsla {
    match look {
        BotLook::Colour(colour) => {
            gpui_design_system::color::parse_hex(colour).unwrap_or_else(|| shade("grey"))
        }
        BotLook::Face { colour, .. }
        | BotLook::Icon {
            colour: Some(colour),
            ..
        } => face_shade(colour),
        _ => shade("grey"),
    }
}

/// The ink of a glyph drawn on a colour of the palette: dark, as each of them is light enough.
fn on_colour() -> gpui_kit::Hsla {
    gpui_design_system::color::parse_hex("#141414").unwrap_or_else(|| shade("grey"))
}

/// Whether two reads of the bots' pictures hold the same ones: the same bots, each with the same
/// image.
pub fn same_pictures(
    a: &HashMap<String, Arc<gpui_kit::Image>>,
    b: &HashMap<String, Arc<gpui_kit::Image>>,
) -> bool {
    a.len() == b.len()
        && a.iter()
            .all(|(id, picture)| b.get(id).is_some_and(|other| other.id() == picture.id()))
}

/// The bot's avatar, `size` px round: its colour, its icon, its picture, or its face, at the
/// avatar's size, in the expression its daemon says ([`face_of`], `waiting` whether something of it waits).
pub fn avatar(
    bot: &Bot,
    size: f32,
    picture: Option<Arc<gpui_kit::Image>>,
    waiting: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id = avatar_face_id(&bot.id);
    if let Some(face) = face(bot, id, FaceSize::of_side(size), waiting, window, cx) {
        return face;
    }
    let p = palette(cx);
    // A rounded square, as the prototype's: 6 px of radius at 22 px.
    let frame = div()
        .size(px(size))
        .flex_none()
        .rounded(px(size * 6. / 22.))
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center();
    match (&bot.look, picture) {
        (BotLook::Picture, Some(picture)) => {
            frame.child(img(picture).size(px(size))).into_any_element()
        }
        (BotLook::Icon { name, colour }, _) => {
            let glyph = BOT_ICONS
                .iter()
                .find(|(key, _, _)| key == name)
                .map_or(Icon::Terminal, |(_, _, glyph)| *glyph);
            // On its colour, in the dark ink a colour of the palette carries; one kept before it
            // had a colour, on grey.
            let (ground, ink) = match colour {
                Some(colour) => (face_shade(colour), on_colour()),
                None => (p.line2, p.text),
            };
            frame
                .bg(ground)
                .child(icon(glyph).size(px(size * 0.62)).text_color(ink))
                .into_any_element()
        }
        (look, _) => frame.bg(ground(look)).into_any_element(),
    }
}

/// The bot as a choice of a select, `key` its key: its name, after a mark of its look (its icon,
/// or a bot in its colour).
pub fn option(bot: &Bot, key: String) -> SelectOption {
    let chosen = SelectOption::new(key, bot.name.clone());
    match &bot.look {
        BotLook::Icon { name, colour } => {
            let chosen = chosen.leading(
                BOT_ICONS
                    .iter()
                    .find(|(key, _, _)| key == name)
                    .map_or(Icon::Terminal, |(_, _, glyph)| *glyph),
            );
            match colour {
                Some(colour) => chosen.tint(face_shade(colour)),
                None => chosen,
            }
        }
        look => chosen.leading(crate::glyphs::BOT).tint(ground(look)),
    }
}

/// The mark of a bot whose machine is off: a dashed ring, as the prototype draws it.
pub fn off_mark(ink: gpui_kit::Hsla) -> gpui_kit::Div {
    div()
        .flex_none()
        .size(px(8.))
        .rounded_full()
        .border_1()
        .border_dashed()
        .border_color(ink)
}

/// How wide a bot's mark is: the state icon's box.
const MARK: f32 = 16.;

/// The one mark a bot's row ends with, its state said once (#2112): the dashed ring while its
/// machine is off, the pulsing dot while it needs the user, the spinner while it works when its look
/// is no face (a face says it), else the unread dot while a message it told waits to be seen
/// (`unread`), else nothing. Each unfolds and fades in, and folds away and fades out, over `PANEL`,
/// one taking the other's place; the icon swaps one state for the other itself.
pub fn status_mark(
    scope: &str,
    status: &BotStatus,
    face: bool,
    unread: bool,
    icon: Option<Entity<StateIcon>>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let off = matches!(status, BotStatus::Off(_));
    let moving = match status {
        BotStatus::NeedsYou => true,
        BotStatus::Working => !face,
        _ => false,
    };
    let shown = fade(
        ElementId::Name(format!("{scope}-mark-fade").into()),
        moving,
        PANEL,
        window,
        cx,
    );
    let ringed = fade(
        ElementId::Name(format!("{scope}-off-fade").into()),
        off,
        PANEL,
        window,
        cx,
    );
    let new = fade(
        ElementId::Name(format!("{scope}-unread-fade").into()),
        unread && !off && !moving,
        PANEL,
        window,
        cx,
    );
    let faint = palette(cx).faint;
    let slot = |id: String, t: f32| {
        div()
            .id(ElementId::Name(id.into()))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .w(px(MARK * t))
            .opacity(t)
    };
    div()
        .flex_none()
        .flex()
        .items_center()
        .when_some(icon.filter(|_| shown > 0.0), |d, icon| {
            d.child(
                slot(format!("{scope}-mark"), shown)
                    .child(icon)
                    .test_support(),
            )
        })
        .when(ringed > 0.0, |d| {
            d.child(
                slot(format!("{scope}-off"), ringed)
                    .child(off_mark(faint))
                    .test_support(),
            )
        })
        .when(new > 0.0, |d| {
            d.child(
                slot(format!("{scope}-unread"), new)
                    .reads(SharedString::from(UNREAD))
                    .child(crate::tree::unread_dot(cx))
                    .test_support(),
            )
        })
        .into_any_element()
}

/// What the unread dot of a bot's row means.
const UNREAD: &str = "Something new";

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
                            .mono(12.)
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
            .text_size(px(12.5))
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
            .text_size(px(12.5))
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

/// What a look is, beside its colour: one of these, never two.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LookKind {
    /// Its colour alone.
    #[default]
    Colour,
    Face,
    Icon,
    Picture,
}

/// The kinds, as the look's segmented control offers them: its key and its words.
const LOOK_KINDS: [(LookKind, &str, &str); 4] = [
    (LookKind::Colour, "colour", "Colour"),
    (LookKind::Face, "face", "Face"),
    (LookKind::Icon, "icon", "Icon"),
    (LookKind::Picture, "picture", "Picture"),
];

/// A look being chosen: its kind, a colour of the swatches (the custom one after them), an icon
/// (0: none), a face's head (0: none) in the colour chosen, with a mouth or not, or a picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LookChoice {
    pub kind: LookKind,
    /// The swatch chosen: one of [`COLOURS`], or `COLOURS.len()` for the custom one.
    pub colour: usize,
    /// The custom swatch's colour, `#rrggbb`, once one is picked: kept while another is chosen.
    pub custom: Option<String>,
    pub icon: usize,
    pub face: usize,
    /// The last head shown (0: none yet), drawn while the preview folds away once none is.
    pub shown_face: usize,
    /// The face has a mouth.
    pub mouth: bool,
    /// What the face has beside them. No temper is a bot's of before, on a machine not updated yet.
    pub style: Style,
    /// What "Surprise me" keeps: what was chosen by hand locks itself.
    pub locked: Locked,
    /// The picture chosen, in base64, and the name of its file.
    pub picture: Option<(String, String)>,
    /// The look holds a picture already (another bot's settings): kept unless another is chosen.
    pub has_picture: bool,
    /// The picture shown in the preview: the one chosen, or the one the bot has.
    pub image: Option<Arc<gpui_kit::Image>>,
}

impl LookChoice {
    fn new() -> Self {
        Self {
            colour: 6,
            // A face chosen has a temper, always.
            style: Style {
                temper: Some(Temper::default()),
                ..Style::default()
            },
            ..Self::default()
        }
    }

    /// The custom colour, when it is the one chosen.
    fn custom_chosen(&self) -> Option<&str> {
        self.custom
            .as_deref()
            .filter(|_| self.colour == COLOURS.len())
    }

    /// The name of the swatch chosen, or the custom colour's `#rrggbb`.
    fn colour_said(&self) -> String {
        // The custom swatch is chosen only once it holds a colour (`look_row`'s `on_choose`).
        debug_assert!(
            self.colour < COLOURS.len() || self.custom.is_some(),
            "the custom swatch chosen with no colour"
        );
        match self.custom_chosen() {
            Some(hex) => hex.to_owned(),
            None => COLOURS[self.colour.min(COLOURS.len() - 1)].0.to_owned(),
        }
    }

    /// The colour chosen as a plain look draws it: the swatch's shade, or the custom colour itself.
    fn ground(&self) -> gpui_kit::Hsla {
        match self.custom_chosen() {
            Some(hex) => gpui_design_system::color::parse_hex(hex).unwrap_or_else(|| shade("grey")),
            None => shade(COLOURS[self.colour.min(COLOURS.len() - 1)].0),
        }
    }

    /// The choice on `colour`, a `#rrggbb` that is none of the swatches: the custom one.
    fn on_custom(self, colour: &str) -> Self {
        Self {
            colour: COLOURS.len(),
            custom: Some(colour.to_lowercase()),
            ..self
        }
    }

    /// The choice that says `look`.
    fn of(look: &BotLook) -> Self {
        match look {
            BotLook::Colour(colour) => match COLOURS
                .iter()
                .position(|(_, _, hex)| format!("#{hex:06x}") == colour.to_lowercase())
            {
                Some(at) => Self {
                    colour: at,
                    ..Self::new()
                },
                None if flottille_core::bot::is_hex(colour) => Self::new().on_custom(colour),
                None => Self::new(),
            },
            BotLook::Icon { name, colour } => Self {
                kind: LookKind::Icon,
                icon: BOT_ICONS
                    .iter()
                    .position(|(key, _, _)| key == name)
                    .map_or(0, |at| at + 1),
                colour: colour
                    .as_ref()
                    .and_then(|colour| COLOURS.iter().position(|(key, _, _)| key == colour))
                    .unwrap_or(6),
                ..match colour {
                    Some(colour) if flottille_core::bot::is_hex(colour) => {
                        Self::new().on_custom(colour)
                    }
                    _ => Self::new(),
                }
            },
            BotLook::Picture => Self {
                kind: LookKind::Picture,
                has_picture: true,
                ..Self::new()
            },
            BotLook::Face {
                head,
                colour,
                mouth,
                style,
            } => {
                let face = Self {
                    kind: LookKind::Face,
                    mouth: *mouth,
                    style: *style,
                    face: flottille_core::bot::FACE_HEADS
                        .iter()
                        .position(|known| known == head)
                        .map_or(0, |at| at + 1),
                    shown_face: flottille_core::bot::FACE_HEADS
                        .iter()
                        .position(|known| known == head)
                        .map_or(0, |at| at + 1),
                    colour: COLOURS
                        .iter()
                        .position(|(key, _, _)| key == colour)
                        .unwrap_or(6),
                    ..Self::new()
                };
                if flottille_core::bot::is_hex(colour) {
                    face.on_custom(colour)
                } else {
                    face
                }
            }
        }
    }

    /// The choice that says the look of `bot`, in its settings: the head and the colour, by which
    /// it is known, are locked. A bot that is no face now wears again what its face wore.
    fn of_bot(bot: &Bot) -> Self {
        let choice = Self::of(&bot.look);
        Self {
            style: match (&bot.look, bot.worn) {
                (BotLook::Face { .. }, _) | (_, None) => choice.style,
                (_, Some(worn)) => worn,
            },
            locked: Locked {
                head: true,
                colour: true,
                ..Locked::default()
            },
            ..choice
        }
    }

    /// The face as the model draws it.
    fn drawn(&self) -> Look {
        let head = Head::ALL[self.shown_face.max(1) - 1];
        look_of(head.name(), &self.colour_said(), self.mouth, self.style)
            .expect("a head and a colour of the form")
    }

    /// Takes the look a surprise gave: a free colour it kept stays as it was picked.
    fn wear(&mut self, look: Look) {
        if look.colour != self.drawn().colour
            && let Some(at) = PALETTE.iter().position(|(_, shade)| *shade == look.colour)
        {
            self.colour = at;
        }
        let head = Head::ALL.iter().position(|head| *head == look.head);
        self.face = head.map_or(self.face, |at| at + 1);
        self.shown_face = self.face;
        self.style = look.style;
    }

    /// Takes the option `at` of `family`, chosen by hand: it locks itself.
    pub fn choose(&mut self, family: Family, at: usize) {
        match family {
            Family::Head => {
                self.face = at + 1;
                self.shown_face = at + 1;
            }
            Family::Colour => self.colour = at,
            Family::Top => self.style.top = Top::ALL[at],
            Family::Eyes => self.style.eyes = Eyes::ALL[at],
            Family::Mark => self.style.mark = Mark::ALL[at],
            Family::Temper => self.style.temper = Some(Temper::ALL[at]),
        }
        *family.lock(&mut self.locked) = true;
    }

    /// Takes any colour, picked in the custom swatch.
    fn pick(&mut self, colour: gpui_kit::Hsla) {
        self.custom = Some(hex_of(colour));
        self.choose(Family::Colour, COLOURS.len());
    }

    /// The look and the picture `bot.create` and `bot.set` take: its kind's, its colour while
    /// the kind has nothing chosen yet.
    fn params(&self) -> (Value, Option<String>) {
        match (self.kind, &self.picture) {
            (LookKind::Picture, Some((data, _))) => (json!({"picture": true}), Some(data.clone())),
            (LookKind::Face, _) if self.face > 0 => (
                {
                    let mut face = json!({
                        "head": flottille_core::bot::FACE_HEADS[self.face - 1],
                        "colour": self.colour_said(),
                    });
                    // Written only when it has one, as the store keeps it.
                    if self.mouth {
                        face["mouth"] = true.into();
                    }
                    face["eyes"] = self.style.eyes.name().into();
                    face["top"] = self.style.top.name().into();
                    face["mark"] = self.style.mark.name().into();
                    if let Some(temper) = self.style.temper {
                        face["temper"] = temper.name().into();
                    }
                    json!({ "face": face })
                },
                None,
            ),
            (LookKind::Icon, _) if self.icon > 0 => (
                json!({"icon": {
                    "name": BOT_ICONS[self.icon - 1].0,
                    "colour": self.colour_said(),
                }}),
                None,
            ),
            _ => (
                json!({"colour": self.custom_chosen().map_or_else(|| colour_hex(self.colour), str::to_owned)}),
                None,
            ),
        }
    }

    /// The look is a picture it already has, none other chosen: nothing of it to send.
    fn keeps_its_picture(&self) -> bool {
        self.kind == LookKind::Picture && self.picture.is_none() && self.has_picture
    }

    /// Takes the kind `kind`: what the one left held is cleared (a face, an icon and a picture
    /// never stay together), and a face or an icon starts on the first, so that it shows at once.
    fn choose_kind(&mut self, kind: LookKind) {
        self.kind = kind;
        if kind != LookKind::Face {
            self.face = 0;
        } else if self.face == 0 {
            // The head it had, looked away from.
            self.face = self.shown_face.max(1);
        }
        if self.face > 0 {
            self.shown_face = self.face;
        }
        if kind != LookKind::Icon {
            self.icon = 0;
        } else if self.icon == 0 {
            self.icon = 1;
        }
        if kind != LookKind::Picture {
            self.picture = None;
            if !self.has_picture {
                self.image = None;
            }
        }
    }

    /// Takes the picture of the file at `path`, shrunk here to the square the daemon keeps: sent
    /// whole, a large file would not fit in a frame of the link to another machine. Why not, when
    /// it cannot be read.
    fn take(&mut self, path: &std::path::Path) -> Result<(), String> {
        use base64::Engine as _;
        use flottille_core::images::{MAX_SIDE, Refused, is_picture, thumbnail};
        let bytes = std::fs::read(path)
            .map_err(|error| format!("{} cannot be read: {error}", path.display()))?;
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mime = ["image/png", "image/jpeg", "image/gif", "image/webp"]
            .into_iter()
            .find(|mime| is_picture(mime, &bytes))
            .ok_or_else(|| format!("{name} is not a PNG, JPEG, GIF or WebP"))?;
        let side = flottille_core::bot::PICTURE_SIDE;
        let small = thumbnail(mime, &bytes, (side, side)).map_err(|refused| match refused {
            Refused::TooLarge => format!("{name} is larger than {MAX_SIDE} px on a side"),
            Refused::NotAPicture | Refused::Unreadable => format!("{name} cannot be read"),
        })?;
        self.picture = Some((
            base64::engine::general_purpose::STANDARD.encode(&small),
            name,
        ));
        self.image = Some(Arc::new(gpui_kit::Image::from_bytes(
            gpui_kit::ImageFormat::Png,
            small,
        )));
        self.choose_kind(LookKind::Picture);
        Ok(())
    }
}

/// Something that holds a look being chosen.
pub trait Looks: 'static + Sized {
    fn look(&mut self) -> &mut LookChoice;
    /// Where the window's file picker opens from, for a picture.
    fn picked(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        let taken = self.look().take(&path);
        self.said_picture(taken.err(), cx);
        cx.notify();
    }
    fn said_picture(&mut self, _why: Option<String>, _cx: &mut Context<Self>) {}
    /// The look being chosen and what its maker keeps.
    fn maker(&mut self) -> (&mut LookChoice, &mut Maker);
    /// The faces of the user's other bots, on every machine: the shell's, which is not being updated.
    fn others(&self, cx: &App) -> Vec<Look>;
    /// The role as it is written.
    fn role(&self, cx: &App) -> String;

    /// "Surprise me": another face, with what is locked kept, unlike the user's other bots.
    fn surprise(&mut self, cx: &mut Context<Self>) {
        let (others, role) = (self.others(cx), self.role(cx));
        let (choice, maker) = self.maker();
        let next = maker
            .surprise
            .next(&choice.drawn(), choice.locked, &others, &role);
        maker.nothing_left = next.is_none();
        if let Some(next) = next {
            choice.wear(next);
        }
        cx.notify();
    }

    /// What the user does in the grids.
    fn act(&mut self, act: Act, cx: &mut Context<Self>) {
        let (choice, maker) = self.maker();
        match act {
            Act::Choose(family, at) => choice.choose(family, at),
            Act::Free if choice.custom.is_none() => return,
            Act::Free => choice.choose(Family::Colour, COLOURS.len()),
            Act::Picked(colour) => {
                // The options wait for it to rest: some eighty pictures at each move of the pointer
                // would hold the large face, which follows at once.
                maker.rests.get_or_insert(choice.drawn().colour);
                choice.pick(colour);
            }
            Act::Show(option) => {
                let now = cx.background_executor().now();
                if maker.show(option, now, cx.reduce_motion()) {
                    cx.notify();
                }
                return;
            }
            Act::Turn(family) => {
                let lock = family.lock(&mut choice.locked);
                *lock = !*lock;
            }
        }
        maker.nothing_left = false;
        maker.rested = maker.rests.map(|_| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(face_maker::RESTED).await;
                this.update(cx, |this, cx| {
                    this.maker().1.rests = None;
                    cx.notify();
                })
                .ok();
            })
        });
        cx.notify();
    }

    /// The hat the role suggests now, as it is written.
    fn suggest(&mut self, cx: &mut Context<Self>) {
        let hat = hat_of(&self.role(cx));
        let (_, maker) = self.maker();
        if maker.hat != hat {
            maker.hat = hat;
            cx.notify();
        }
    }

    /// The form opens afresh: its maker with it.
    fn opens(&mut self, cx: &mut Context<Self>) {
        let (_, maker) = self.maker();
        *maker = Maker::new();
        maker.drawn = true;
        self.suggest(cx);
    }

    /// The form closed: nothing of it is built once it has faded out. `open` says whether it was
    /// opened again meanwhile.
    fn closes(&mut self, open: fn(&Self) -> bool, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PANEL * 2).await;
            this.update(cx, |this, cx| {
                if !open(this) && std::mem::take(&mut this.maker().1.drawn) {
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }
}

/// The faces of the bots of every machine, but that of `but`.
fn faces_of(shell: &WeakEntity<Shell>, but: Option<&Bot>, cx: &App) -> Vec<Look> {
    let Some(shell) = shell.upgrade() else {
        return Vec::new();
    };
    let section = shell.read(cx).bots_section().read(cx);
    section
        .bots()
        .iter()
        .filter(|bot| but.is_none_or(|but| (&but.id, &but.machine) != (&bot.id, &bot.machine)))
        .filter_map(|bot| match &bot.look {
            BotLook::Face {
                head,
                colour,
                mouth,
                style,
            } => look_of(head, colour, *mouth, *style),
            _ => None,
        })
        .collect()
}

/// What the machine kept of the face it was `sent` is not all of it: its Flottille is of before what
/// a face wears, and says nothing of what it drops.
fn left_out(sent: &Value, kept: &Value) -> bool {
    ["eyes", "top", "mark", "temper"]
        .iter()
        .any(|key| sent[key].is_string() && sent[key] != kept[key])
}

/// Says that the machine `machine` kept a part only of the face of the bot named `name`, when it
/// did.
pub(crate) fn say_left_out(sent: &Value, answer: &Value, machine: Option<&str>, cx: &mut App) {
    let bot = &answer["bot"];
    if let Some(machine) = machine
        && left_out(sent, &bot["look"]["face"])
    {
        let name = bot["name"].as_str().unwrap_or("The bot");
        gpui_design_system::toast(
            Toast::notice(format!("{name} has a part of its face only")).detail(format!(
                "Update Flottille on {machine} to keep the rest of it."
            )),
            cx,
        );
    }
}

/// Says that the machine `machine` made the bot on a provider of its own choice, one of before that
/// takes none.
pub(crate) fn say_provider_left_out(
    provider: Option<&str>,
    answer: &Value,
    machine: Option<&str>,
    cx: &mut App,
) {
    let bot = &answer["bot"];
    if let (Some(_), Some(machine)) = (provider, machine)
        && bot["models"]["bot_provider"].is_null()
    {
        let name = bot["name"].as_str().unwrap_or("The bot");
        gpui_design_system::toast(
            Toast::notice(format!("{name} runs on the provider of new sessions")).detail(format!(
                "Update Flottille on {machine} to choose another one."
            )),
            cx,
        );
    }
}

/// Opens the system's file picker for a picture of `this`'s look.
fn pick_picture<T: Looks>(this: WeakEntity<T>, cx: &mut App) {
    let picked = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Choose".into()),
    });
    cx.spawn(async move |cx| {
        if let Ok(Ok(Some(paths))) = picked.await
            && let Some(path) = paths.into_iter().next()
        {
            this.update(cx, |this, cx| this.picked(path, cx)).ok();
        }
    })
    .detach();
}

/// The side of the look's preview: the avatar as it will be, the hero of its section.
const PREVIEW: f32 = 128.;

/// The dialog's sections in one column, each under a rule but the first, as the prototype draws
/// them: what is one thing reads as one.
fn sections(sections: impl IntoIterator<Item = AnyElement>, cx: &App) -> gpui_kit::Div {
    let line = palette(cx).line;
    stack(space::LG).children(sections.into_iter().enumerate().map(|(at, section)| {
        let section = match at {
            0 => div().child(section),
            _ => div()
                .border_t_1()
                .border_color(line)
                .pt(space::LG)
                .child(section),
        };
        spaced(space::LG, section)
    }))
}

/// One of the dialog's titled sections, held tight as the prototype does: its heading, one line
/// under it saying what it is for, and what it holds `space::MD` under them, a column of fields
/// each `space::LG` under the one before. A page's `Section` (a 30 px title row, `MD` under its
/// sentence) is for a page, not a part of a dialog.
fn section(
    id: String,
    title: &'static str,
    sentence: &'static str,
    fields: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    let p = palette(cx);
    div()
        .id(SharedString::from(format!("{id}-block")))
        .flex()
        .flex_col()
        .child(
            div()
                .id(SharedString::from(format!("{id}-title")))
                .reads(title)
                .text_size(px(13.5))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(p.text)
                .title_text()
                .child(title)
                .test_support(),
        )
        .child(
            div()
                .id(SharedString::from(format!("{id}-sentence")))
                .reads(sentence)
                .mt(space::XS)
                .text_size(px(12.5))
                .text_color(p.mute)
                .child(sentence)
                .test_support(),
        )
        // Its content as wide as the dialog, never wider: a row of selects shrinks to it.
        .child(
            div().mt(space::MD).flex().flex_col().min_w_0().child(
                stack(space::LG).min_w_0().children(
                    fields
                        .into_iter()
                        .map(|field| spaced(space::LG, field).into_any_element()),
                ),
            ),
        )
        .test_support()
        .into_any_element()
}

/// The look's preview: the avatar as the choice makes it, its face, its icon, its picture or its
/// colour; a new kind or a new colour fades in where the former one was.
fn look_preview(scope: &str, choice: &LookChoice, window: &mut Window, cx: &mut App) -> AnyElement {
    let colour = choice.ground();
    let frame = div()
        .size(px(PREVIEW))
        .flex_none()
        .rounded(px(PREVIEW / 4.))
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center();
    let (key, drawn) = match (choice.kind, &choice.image) {
        (LookKind::Face, _) if choice.face > 0 => (
            "face".to_owned(),
            Face::new(
                SharedString::from(format!("{scope}-face-preview")),
                Head::ALL[choice.face - 1],
                face_shade(&choice.colour_said()),
                Expression::Awake,
            )
            .size(FaceSize::Large)
            .mouth(choice.mouth)
            .style(choice.style)
            .view(window, cx),
        ),
        (LookKind::Icon, _) if choice.icon > 0 => (
            format!("icon:{}:{}", choice.icon, choice.colour),
            frame
                .bg(face_shade(&choice.colour_said()))
                .child(
                    icon(BOT_ICONS[choice.icon - 1].2)
                        .size(px(PREVIEW * 0.5))
                        .text_color(on_colour()),
                )
                .into_any_element(),
        ),
        (LookKind::Picture, Some(image)) => (
            format!("picture:{}", image.id()),
            frame
                .child(img(image.clone()).size(px(PREVIEW)))
                .into_any_element(),
        ),
        _ => (
            format!("colour:{}", choice.colour),
            frame.bg(colour).into_any_element(),
        ),
    };
    let id = SharedString::from(format!("{scope}-look-preview"));
    let shown = changed(
        &ElementId::Name(id.clone()),
        &SharedString::from(key),
        window,
        cx,
    );
    div()
        .id(id)
        .flex_none()
        .size(px(PREVIEW))
        .opacity(shown)
        .child(drawn)
        .test_support()
        .into_any_element()
}

/// The icons as a row of tiles, each its glyph, the chosen one ringed: the ring moves to the tile
/// chosen, and fades in half way under the pointer.
fn icon_tiles<T: Looks>(
    scope: &str,
    choice: &LookChoice,
    window: &mut Window,
    cx: &mut Context<T>,
) -> AnyElement {
    let p = palette(cx);
    let tiles: Vec<AnyElement> = BOT_ICONS
        .iter()
        .enumerate()
        .map(|(at, (key, title, glyph))| {
            let chosen = choice.icon == at + 1;
            let id = format!("{scope}-icon-{key}");
            let picks = cx.entity().downgrade();
            let mut tile = div()
                .id(SharedString::from(id.clone()))
                .reads(*title)
                .aria_selected(chosen)
                .flex_none()
                .size(px(32.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .border_1()
                // The glyph carries its own ink: the chosen one's whole, the others' muted.
                .child(
                    icon(*glyph)
                        .size(px(16.))
                        .text_color(if chosen { p.text } else { p.mute }),
                );
            if !chosen {
                tile = tile.cursor_pointer().presses(move |_, _, cx| {
                    picks
                        .update(cx, |this, cx| {
                            this.look().icon = at + 1;
                            cx.notify();
                        })
                        .ok();
                });
            }
            let tile = gpui_design_system::selectable(tile, chosen, move |tile, hover, chosen| {
                tile.bg(p.hover.opacity(hover.max(chosen)))
                    .border_color(mix(p.line2, p.text, chosen.max(hover * 0.5)))
            });
            tipped(
                div()
                    .id(SharedString::from(format!("{id}-tip")))
                    .flex_none()
                    .child(tile),
                *title,
                32.,
                window,
                cx,
            )
            .into_any_element()
        })
        .collect();
    div()
        .id(SharedString::from(format!("{scope}-icon")))
        .reads("The bot's icon")
        .flex()
        .flex_wrap()
        .gap(space::SM)
        .children(tiles)
        .test_support()
        .into_any_element()
}

/// The look: its preview, big, beside its colour, the kind of look (its colour alone, a face,
/// an icon or a picture: one, never two) and only the chosen kind's control, which unfolds when
/// the kind is chosen and folds away when another is.
fn look_row<T: Looks>(
    scope: &str,
    this: &mut T,
    window: &mut Window,
    cx: &mut Context<T>,
) -> AnyElement {
    let (choice, maker) = this.maker();
    maker.glide(window, cx);
    let (choice, hat, nothing_left) = (&choice.clone(), maker.hat, maker.nothing_left);
    let rests = maker.rests;
    let colours_of = cx.entity().downgrade();
    let colours = COLOURS
        .iter()
        .fold(
            Swatches::new(format!("{scope}-colour"), "The bot's colour"),
            |swatches, (key, title, _)| swatches.swatch(Swatch::new(*key, *title, shade(key))),
        )
        .chosen(choice.colour)
        .on_choose(move |at, _, cx| {
            colours_of
                .update(cx, |this, cx| {
                    let look = this.look();
                    // The custom swatch is chosen by a click only once it holds a colour.
                    if at < COLOURS.len() || look.custom.is_some() {
                        look.choose(Family::Colour, at);
                        cx.notify();
                    }
                })
                .ok();
        });
    // Any colour, after the palette's.
    let picks = cx.entity().downgrade();
    let colours = colours.custom(
        choice
            .custom
            .as_deref()
            .and_then(gpui_design_system::color::parse_hex),
        move |colour, _, cx| {
            picks
                .update(cx, |this, cx| {
                    this.look().pick(colour);
                    cx.notify();
                })
                .ok();
        },
    );
    let kinds_of = cx.entity().downgrade();
    let kinds = Segmented::new(
        format!("{scope}-look-kind"),
        "Shown as",
        LOOK_KINDS.map(|(_, key, words)| (key, words)),
        LOOK_KINDS
            .iter()
            .position(|(kind, _, _)| *kind == choice.kind)
            .unwrap_or(0),
    )
    .on_choose(move |at, _, cx| {
        kinds_of
            .update(cx, |this, cx| {
                this.look().choose_kind(LOOK_KINDS[at].0);
                cx.notify();
            })
            .ok();
    });
    let icons = icon_tiles(scope, choice, window, cx);
    let picks = cx.entity().downgrade();
    let faint = palette(cx).faint;
    let said: Option<SharedString> = match (&choice.picture, choice.has_picture) {
        (Some((_, name)), _) => Some(format!("{name}, kept as a 128 px square").into()),
        (None, true) => Some("Its picture".into()),
        (None, false) => None,
    };
    let picture = div()
        .flex()
        .items_center()
        .gap(space::SM)
        .child(
            Button::secondary(format!("{scope}-picture"), "Upload a picture")
                .on_click(move |_, _, cx| pick_picture(picks.clone(), cx)),
        )
        .child(gpui_design_system::presence_of(
            SharedString::from(format!("{scope}-picture-said")),
            said,
            move |line| {
                div()
                    .text_size(px(12.5))
                    .text_color(faint)
                    .child(line)
                    .into_any_element()
            },
        ));
    let is_face = choice.kind == LookKind::Face;
    let surprises = cx.entity().downgrade();
    let face = face_maker::surprise(
        scope,
        choice.locked,
        nothing_left,
        move |cx| {
            surprises.update(cx, |this, cx| this.surprise(cx)).ok();
        },
        cx,
    );
    // The grids fold away with the kind, then nothing of them is built.
    let unfolded = fade(
        SharedString::from(format!("{scope}-face-unfolded")),
        is_face,
        PANEL,
        window,
        cx,
    );
    let families = match is_face || unfolded > 0.0 {
        true => face_families(scope, choice, rests, hat, window, cx),
        false => div().into_any_element(),
    };
    let block = |kind: LookKind, name: &str, label: &'static str, control: AnyElement| {
        presence(
            SharedString::from(format!("{scope}-{name}-block")),
            choice.kind == kind,
            Field::new(format!("{scope}-{name}-field"), label, control),
        )
        .space(space::LG)
    };
    let narrow = face_maker::narrow(window);
    let column = stack(space::LG)
        .when(!narrow, |column| column.flex_1())
        .min_w_0()
        // A face's colour is one of its grids.
        .child(
            presence(
                SharedString::from(format!("{scope}-colour-block")),
                !is_face,
                Field::new(format!("{scope}-colour-field"), "Colour", colours),
            )
            .space(space::LG),
        )
        .child(spaced(
            space::LG,
            Field::new(format!("{scope}-look-kind-field"), "Shown as", kinds),
        ))
        .child(block(LookKind::Face, "face", "Face", face))
        .child(block(LookKind::Icon, "icon", "Icon", icons))
        .child(block(
            LookKind::Picture,
            "picture",
            "Picture",
            picture.into_any_element(),
        ));
    let hero = div()
        .flex()
        .map(|hero| match narrow {
            true => hero.flex_col().items_center(),
            false => hero.items_start(),
        })
        .gap(space::LG)
        .child(look_preview(scope, choice, window, cx))
        .child(column);
    div()
        .id(SharedString::from(format!("{scope}-look")))
        .flex()
        .flex_col()
        .child(hero)
        .child(
            presence(
                SharedString::from(format!("{scope}-face-families-block")),
                is_face,
                families,
            )
            .space(space::LG),
        )
        .test_support()
        .into_any_element()
}

/// A face's grids, one a family (in the colour `rests` while another is being picked), and under them the mouth: on or off, the preview's grows in or
/// out.
fn face_families<T: Looks>(
    scope: &str,
    choice: &LookChoice,
    rests: Option<u32>,
    hat: Option<Top>,
    window: &mut Window,
    cx: &mut Context<T>,
) -> AnyElement {
    let being = Being {
        look: choice.drawn(),
        rests,
        locked: choice.locked,
        free: Free {
            colour: choice
                .custom
                .as_deref()
                .and_then(gpui_design_system::color::parse_hex),
            chosen: choice.custom_chosen().is_some(),
        },
        hat,
    };
    let acts = cx.entity().downgrade();
    let on_act = move |act, cx: &mut App| {
        acts.update(cx, |this, cx| this.act(act, cx)).ok();
    };
    let families = face_maker::families(scope, being, on_act, window, cx);
    let mouths_of = cx.entity().downgrade();
    let mouth =
        Switch::new(format!("{scope}-mouth"), choice.mouth, "Mouth").on_click(move |_, _, cx| {
            mouths_of
                .update(cx, |this, cx| {
                    let look = this.look();
                    look.mouth = !look.mouth;
                    cx.notify();
                })
                .ok();
        });
    div()
        .flex()
        .flex_col()
        .gap(space::LG)
        .children(families)
        .child(mouth)
        .into_any_element()
}

/// The hat a role suggests follows it as it is written.
fn suggests<T: Looks>(role: &Entity<TextareaState>, cx: &mut Context<T>) -> Subscription {
    cx.subscribe(role, |this, _, event, cx| {
        if let InputEvent::Change = event {
            this.suggest(cx);
        }
    })
}

/// The role's box, under its section's title (the title is its label, said once), and the line
/// that says what no role changes: `<scope>-role-field`, its hint `<scope>-role-field-hint`.
fn role_field(scope: &str, role: Entity<TextareaState>, cx: &App) -> AnyElement {
    let p = palette(cx);
    div()
        .id(SharedString::from(format!("{scope}-role-field")))
        .reads("Role")
        .flex()
        .flex_col()
        .gap(space::SM)
        .child(boxed(SharedString::from(format!("{scope}-role")), role, cx))
        .child(
            div()
                .id(SharedString::from(format!("{scope}-role-field-hint")))
                .reads(GATE_STAYS_YOURS)
                .text_size(px(12.))
                .line_height(px(17.))
                .text_color(p.faint)
                .child(GATE_STAYS_YOURS)
                .test_support(),
        )
        .test_support()
        .into_any_element()
}

/// The modes, as the radios offer them: the daemon's word, the word said, and what it means.
const MODE_CHOICES: [(&str, &str, &str); 3] = [
    ("ask", "Ask", "Every write and every command waits for you."),
    (
        "auto",
        "Auto",
        "Safe calls go through; the judge asks you the rest.",
    ),
    ("full", "Full", "Your own terminal: nothing is held back."),
];

/// The mode as the kit's rows of a choice, `chosen` its index in [`MODE_CHOICES`]; `set` is given the one clicked.
fn mode_radios<V: 'static>(
    scope: &str,
    chosen: usize,
    set: fn(&mut V, usize, &mut Context<V>),
    cx: &mut Context<V>,
) -> AnyElement {
    // The kit's rows of a choice: the chosen one filled and bordered, its mark filling.
    let rows = MODE_CHOICES
        .iter()
        .enumerate()
        .map(|(at, (key, title, line))| {
            let this = cx.entity().downgrade();
            ChoiceRow::new(SharedString::from(format!("{scope}-mode-{key}")), *title)
                .description(*line)
                .chosen(at == chosen)
                .on_click(move |_, cx| {
                    this.update(cx, |this, cx| set(this, at, cx)).ok();
                })
        });
    div()
        .id(SharedString::from(format!("{scope}-mode")))
        .reads("Mode")
        .flex()
        .flex_col()
        .gap(space::XS)
        .children(rows)
        .test_support()
        .into_any_element()
}

/// The models a field of a bot offers, and what one left alone stands for.
struct ModelOffer<'a> {
    providers: &'a crate::providers::Providers,
    /// The provider of a model that names none: the bot's own for what it launches, which follows it.
    own: Option<String>,
    /// What is left alone names no provider, so that it follows the bot's.
    follows: bool,
    /// A machine of before takes no provider for a bot: the models of this one alone.
    only: Option<String>,
}

/// A model of a bot's, through the window's model choice: those of every provider enabled and ready,
/// as New session's. One left alone is its provider's recommended one, shown by its own name,
/// selected and marked, as everywhere a model is chosen.
fn model_field<V: 'static>(
    id: String,
    label: &'static str,
    pick: &ModelPick,
    offer: ModelOffer,
    set: fn(&mut V, ModelPick, &mut Context<V>),
    cx: &mut Context<V>,
) -> AnyElement {
    let own = offer.own.unwrap_or_default();
    let provider = pick.provider.as_deref().unwrap_or(&own);
    let chosen = match provider {
        // None is known yet.
        "" => Chosen::First,
        provider => offer.providers.chosen(provider, pick.model.as_deref()),
    };
    let (follows, before) = (offer.follows, offer.only.is_some());
    let this = cx.entity().downgrade();
    ModelChoice::new(id, label, chosen)
        .models(offer.providers.agent_entries(offer.only.as_deref(), None))
        .effort(pick.effort.clone().map(Into::into))
        .on_choose(move |chosen, effort, _, cx| {
            // The provider, the model and its effort, kept and sent together as New session keeps
            // them.
            let Chosen::Model(provider, model) = chosen else {
                return;
            };
            let left_alone = follows && model.is_none() && provider == own;
            let pick = ModelPick {
                provider: (!left_alone && !before).then(|| provider.to_string()),
                model: model.map(|model| model.to_string()),
                effort: effort.map(|effort| effort.to_string()),
            };
            this.update(cx, |this, cx| set(this, pick, cx)).ok();
        })
        .into_any_element()
}

/// A model and its effort, of a provider: no model for the provider's recommended one, no effort for
/// the model's own, no provider for the one it follows.
#[derive(Clone, Debug, Default, PartialEq)]
struct ModelPick {
    provider: Option<String>,
    model: Option<String>,
    effort: Option<String>,
}

impl ModelPick {
    /// What `bot` runs on, as its settings say it.
    fn of_bot(bot: &Bot) -> Self {
        Self {
            provider: bot.bot_provider.clone(),
            model: bot.bot_model.clone(),
            effort: bot.bot_effort.clone(),
        }
    }

    /// What it launches: a model that names no provider is one of the bot's, and stays so when the
    /// bot goes to another.
    fn launched(
        bot: &Bot,
        provider: &Option<String>,
        model: &Option<String>,
        effort: &Option<String>,
    ) -> Self {
        let own = bot.bot_provider.clone().filter(|_| model.is_some());
        Self {
            provider: provider.clone().or(own),
            model: model.clone(),
            effort: effort.clone(),
        }
    }

    fn of_sessions(bot: &Bot) -> Self {
        Self::launched(
            bot,
            &bot.sessions_provider,
            &bot.sessions_model,
            &bot.sessions_effort,
        )
    }

    fn of_helpers(bot: &Bot) -> Self {
        Self::launched(
            bot,
            &bot.helpers_provider,
            &bot.helpers_model,
            &bot.helpers_effort,
        )
    }
}

/// The provider a new bot starts on when none is chosen: the one of new sessions while it is ready,
/// else the first one ready.
fn starts_on(providers: &crate::providers::Providers) -> Option<String> {
    let set = providers.new_session.as_ref().map(|(name, _, _)| name);
    providers
        .offered()
        .find(|provider| Some(&provider.name) == set)
        .or_else(|| providers.offered().next())
        .map(|provider| provider.name.clone())
}

/// What the settings say of another model of the same provider, until the bot runs on it.
pub const TAKEN_NEXT: &str = "Taken with its next turn. Its conversation goes on.";

/// What they say of another provider, until the bot runs on it.
pub fn moves_to(provider: &str) -> String {
    format!(
        "It moves to {provider} with its next turn: same memory and tasks, starting from a summary \
         of the conversation."
    )
}

/// The providers of `machine`, read there for a dialog, once they were; those in front for this one,
/// and while another's could not be read.
#[derive(Default)]
struct ReadThere(Option<(String, Option<crate::providers::Providers>)>);

impl ReadThere {
    /// A dialog is on `machine` now: whether its providers are to be read.
    fn on(&mut self, machine: Option<&str>) -> bool {
        self.0 = machine.map(|machine| (machine.to_owned(), Some(Default::default())));
        machine.is_some()
    }

    /// What `machine` answered: whether this dialog is on it.
    fn read(&mut self, machine: &str, answer: Result<&Value, String>) -> bool {
        match &mut self.0 {
            Some((name, there)) if name == machine => {
                *there = answer
                    .ok()
                    .map(|listed| crate::providers::Providers::of(Ok(listed)));
                true
            }
            _ => false,
        }
    }

    fn providers(&self, shell: &WeakEntity<Shell>, cx: &App) -> crate::providers::Providers {
        match &self.0 {
            Some((_, Some(there))) => there.clone(),
            _ => providers_of(shell, cx),
        }
    }
}

/// Asks the providers of `machine`, for the dialog that is on it.
fn ask_providers(shell: &WeakEntity<Shell>, machine: String, cx: &mut App) {
    let shell = shell.clone();
    cx.defer(move |cx| {
        let then = Then::Providers(machine.clone());
        shell
            .update(cx, |shell, cx| {
                shell.ask_bot("provider.list", json!({}), then, Some(machine), cx)
            })
            .ok();
    });
}

/// The providers as the shell last read them.
fn providers_of(shell: &WeakEntity<Shell>, cx: &App) -> crate::providers::Providers {
    shell
        .upgrade()
        .map(|shell| shell.read(cx).providers().clone())
        .unwrap_or_default()
}

/// The scope: "All projects", and under it, unfolding when it is off, the projects it may act in
/// as chips, several at once, each of which can be removed: none is forced.
#[allow(clippy::too_many_arguments)]
fn scope_fields<V: 'static>(
    scope: &str,
    all: bool,
    chosen: &[String],
    offered: &[String],
    search: &Entity<InputState>,
    set_all: fn(&mut V, bool, &mut Context<V>),
    set: fn(&mut V, Vec<String>, &mut Context<V>),
    cx: &mut Context<V>,
) -> AnyElement {
    let flips = cx.entity().downgrade();
    let switch = Switch::new(
        SharedString::from(format!("{scope}-scope-all")),
        all,
        ALL_PROJECTS,
    )
    .on_click(move |_, _, cx| {
        flips.update(cx, |this, cx| set_all(this, !all, cx)).ok();
    });
    let changes = cx.entity().downgrade();
    let picker = ChipPicker::new(
        SharedString::from(format!("{scope}-scope-projects")),
        "Projects",
        search,
        offered
            .iter()
            .map(|project| ChipOption::new(project.clone(), project.clone())),
        chosen.iter().cloned().map(SharedString::from),
    )
    .placeholder("Add a project…")
    .on_change(move |keys, _, cx| {
        let projects = keys.iter().map(ToString::to_string).collect();
        changes.update(cx, |this, cx| set(this, projects, cx)).ok();
    });
    let list = div().flex().flex_col().gap(space::SM).child(picker);
    div()
        .id(SharedString::from(format!("{scope}-scope-field")))
        .flex()
        .flex_col()
        .child(switch)
        .child(
            presence(
                SharedString::from(format!("{scope}-scope-list")),
                !all,
                list,
            )
            .space(space::MD),
        )
        .test_support()
        .into_any_element()
}

/// What a scope left with no project is refused with: a bot covers one project at least, or all
/// (`docs/bots.md`, "Its scope"). The daemon refuses it too.
pub const PICK_A_PROJECT: &str = "Pick at least one project, or All projects.";

/// The scope as `chosen` leaves it: `None` when it would cover no project, which is refused at once
/// with its toast, the chips as they were.
fn kept_scope(projects: Vec<String>, cx: &mut App) -> Option<Vec<String>> {
    if projects.is_empty() {
        gpui_design_system::toast(Toast::failure(PICK_A_PROJECT), cx);
        return None;
    }
    Some(projects)
}

/// The dialog that makes a bot: a name, a look and its role, an empty field with its placeholder,
/// and the machine it runs on when there is more than one. The rest has defaults, changed in its
/// settings.
pub struct NewBot {
    shell: WeakEntity<Shell>,
    form: Opened,
    name: Entity<InputState>,
    role: Entity<TextareaState>,
    look: LookChoice,
    maker: Maker,
    /// "All projects" is on: its scope follows the projects as they are registered.
    scope_all: bool,
    /// The projects its scope covers while it is not all.
    scope: Vec<String>,
    scope_search: Entity<InputState>,
    /// Its mode, by its place in [`MODE_CHOICES`]; `None` until one is chosen, the mode of the
    /// sessions the user starts.
    mode: Option<usize>,
    /// The model it runs on and the one of its sessions.
    bot_model: ModelPick,
    sessions_model: ModelPick,
    /// The machine chosen, by its name; `None` for this one.
    machine: Option<String>,
    there: ReadThere,
    error: Option<SharedString>,
    _subscriptions: [Subscription; 2],
}

impl Looks for NewBot {
    fn look(&mut self) -> &mut LookChoice {
        &mut self.look
    }
    fn maker(&mut self) -> (&mut LookChoice, &mut Maker) {
        (&mut self.look, &mut self.maker)
    }
    fn others(&self, cx: &App) -> Vec<Look> {
        faces_of(&self.shell, None, cx)
    }
    fn role(&self, cx: &App) -> String {
        self.role.read(cx).value().to_string()
    }
    fn said_picture(&mut self, why: Option<String>, _: &mut Context<Self>) {
        self.error = why.map(SharedString::from);
    }
}

impl NewBot {
    pub fn new(shell: WeakEntity<Shell>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = line_field("for example Ada", window, cx);
        let role = cx.new(|cx| {
            let mut field = TextareaState::new(window, cx)
                .auto_grow(4, 12)
                .placeholder(ROLE_PLACEHOLDER);
            gpui_design_system::follow_theme(&mut field, cx);
            field
        });
        let subscriptions = [
            cx.subscribe_in(&name, window, |this, _, event, _, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.create(cx);
                }
            }),
            suggests(&role, cx),
        ];
        Self {
            shell,
            form: Opened::default(),
            name,
            role,
            look: LookChoice::new(),
            maker: Maker::new(),
            scope_all: true,
            scope: Vec::new(),
            scope_search: line_field("Add a project…", window, cx),
            mode: None,
            bot_model: ModelPick::default(),
            sessions_model: ModelPick::default(),
            machine: None,
            there: ReadThere::default(),
            error: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn is_open(&self) -> bool {
        self.form.is_open()
    }

    pub fn name_field(&self) -> &Entity<InputState> {
        &self.name
    }

    pub fn role_field(&self) -> &Entity<TextareaState> {
        &self.role
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The machines a bot can be made on: this one (`None`) first, then the user's other runners,
    /// by their names.
    pub fn machines(&self, cx: &App) -> Vec<(Option<String>, String)> {
        let mut machines = vec![(None, "This machine".to_owned())];
        if let Some(shell) = self.shell.upgrade()
            && let Some(read) = shell.read(cx).machines().read(cx).machines()
        {
            machines.extend(
                read.runners()
                    .map(|machine| (Some(machine.name.clone()), machine.name.clone())),
            );
        }
        machines
    }

    /// Chooses the machine named `name` to make the bot on.
    pub fn choose_machine(&mut self, name: &str, cx: &mut Context<Self>) {
        self.set_machine(Some(name.to_owned()), cx);
    }

    /// Its providers are that machine's, and so are its models: none stays chosen.
    fn set_machine(&mut self, machine: Option<String>, cx: &mut Context<Self>) {
        if self.machine != machine {
            self.bot_model = ModelPick::default();
            self.sessions_model = ModelPick::default();
        }
        if self.there.on(machine.as_deref())
            && let Some(machine) = &machine
        {
            ask_providers(&self.shell, machine.clone(), cx);
        }
        self.machine = machine;
        cx.notify();
    }

    /// `machine` answered its providers.
    pub fn providers_read(
        &mut self,
        machine: &str,
        answer: Result<&Value, String>,
        cx: &mut Context<Self>,
    ) {
        if self.there.read(machine, answer) {
            cx.notify();
        }
    }

    /// The model it starts on: what is set for new sessions until another is chosen.
    fn bot_model_shown(&self, providers: &crate::providers::Providers) -> ModelPick {
        if self.bot_model != ModelPick::default() {
            return self.bot_model.clone();
        }
        let provider = starts_on(providers);
        let (model, effort) = match &providers.new_session {
            Some((name, model, effort)) if Some(name) == provider.as_ref() => {
                (model.clone(), effort.clone())
            }
            _ => (None, None),
        };
        ModelPick {
            provider,
            model,
            effort,
        }
    }

    /// The model of the bot as it is asked: the recommended one by its name when another is set for
    /// new sessions, which would be taken for one left alone.
    fn bot_model_asked(&self, providers: &crate::providers::Providers) -> ModelPick {
        let mut pick = self.bot_model.clone();
        if let Some(provider) = &pick.provider
            && pick.model.is_none()
            && let Some((name, Some(_), _)) = &providers.new_session
            && name == provider
        {
            let own = providers.get(provider).and_then(|p| p.default_model());
            pick.model = own.map(|model| model.id.clone());
        }
        pick
    }

    /// The machine chosen, by its name; `None` for this one.
    pub fn machine(&self) -> Option<&str> {
        self.machine.as_deref()
    }

    /// The field that adds a project to its scope.
    pub fn scope_search(&self) -> &Entity<InputState> {
        &self.scope_search
    }

    fn set_all(&mut self, all: bool, cx: &mut Context<Self>) {
        self.scope_all = all;
        // Switched off with none chosen, it covers the first project: never none.
        if !all && self.scope.is_empty() {
            let first = self
                .shell
                .upgrade()
                .and_then(|shell| shell.read(cx).project_names().into_iter().next());
            self.scope.extend(first);
        }
        cx.notify();
    }

    fn set_scope(&mut self, projects: Vec<String>, cx: &mut Context<Self>) {
        if let Some(projects) = kept_scope(projects, cx) {
            self.scope = projects;
        }
        cx.notify();
    }

    fn set_mode(&mut self, at: usize, cx: &mut Context<Self>) {
        self.mode = Some(at);
        cx.notify();
    }

    /// Its mode as chosen, else the one a session the user starts is in.
    fn mode_shown(&self, cx: &App) -> usize {
        self.mode.unwrap_or_else(|| {
            let mode = providers_of(&self.shell, cx).new_session_mode;
            MODE_CHOICES
                .iter()
                .position(|(key, _, _)| Some(*key) == mode.as_deref())
                .unwrap_or(1)
        })
    }

    fn set_bot_model(&mut self, model: ModelPick, cx: &mut Context<Self>) {
        self.bot_model = model;
        cx.notify();
    }

    fn set_sessions_model(&mut self, model: ModelPick, cx: &mut Context<Self>) {
        self.sessions_model = model;
        cx.notify();
    }

    /// Takes the picture at `path` for the look: what the picker does with the file chosen.
    pub fn take_picture(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        self.picked(path.to_owned(), cx);
    }

    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form.open(());
        self.error = None;
        self.look = LookChoice::new();
        self.machine = None;
        self.there = ReadThere::default();
        self.scope_all = true;
        self.scope.clear();
        self.mode = None;
        self.bot_model = ModelPick::default();
        self.sessions_model = ModelPick::default();
        self.name
            .update(cx, |field, cx| field.set_value("", window, cx));
        self.role
            .update(cx, |field, cx| field.set_value("", window, cx));
        self.opens(cx);
        let focus = self.name.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.form.close();
        self.closes(Self::is_open, cx);
        cx.notify();
    }

    /// Its look a face and its role written, as the user does it: for a capture.
    pub fn make_a_face(&mut self, role: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.look.choose_kind(LookKind::Face);
        self.role
            .update(cx, |field, cx| field.set_value(role.to_owned(), window, cx));
        self.suggest(cx);
        cx.notify();
    }

    /// What `bot.create` is asked, once the name is there.
    pub fn params(&self, cx: &App) -> Result<Value, &'static str> {
        let name = self.name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            return Err("Give the bot a name.");
        }
        let (look, picture) = self.look.params();
        let role = self.role.read(cx).value().to_string();
        let bot_model = self.bot_model_asked(&self.there.providers(&self.shell, cx));
        let mut params = json!({
            "name": name,
            "look": look,
            "role": role,
            "mode": MODE_CHOICES[self.mode_shown(cx)].0,
            "scope": match self.scope_all {
                true => json!("all"),
                false => json!(self.scope),
            },
            "models": {
                "bot": bot_model.model,
                "bot_effort": bot_model.effort,
                "bot_provider": bot_model.provider,
                "sessions": self.sessions_model.model,
                "sessions_effort": self.sessions_model.effort,
                "sessions_provider": self.sessions_model.provider,
            },
        });
        if let Some(picture) = picture {
            params["picture"] = picture.into();
        }
        Ok(params)
    }

    pub fn create(&mut self, cx: &mut Context<Self>) {
        if !self.form.is_open() || self.form.is_waiting() {
            return;
        }
        // No project to pick (none is registered): said before anything is asked.
        if !self.scope_all && kept_scope(self.scope.clone(), cx).is_none() {
            return;
        }
        match self.params(cx) {
            Err(why) => {
                self.error = Some(why.into());
                cx.notify();
            }
            Ok(params) => {
                let sent = params["look"]["face"].clone();
                let shell = self.shell.clone();
                let machine = self.machine.clone();
                let then = Then::Created {
                    sent,
                    provider: params["models"]["bot_provider"].as_str().map(str::to_owned),
                    machine: machine.clone(),
                    asked: self.form.ask(()),
                };
                cx.defer(move |cx| {
                    shell
                        .update(cx, |shell, cx| {
                            shell.ask_bot("bot.create", params, then, machine, cx)
                        })
                        .ok();
                });
                cx.notify();
            }
        }
    }

    /// The daemon answered the `bot.create` that `asked` came from. Whether that opening is still
    /// open: the answer is for no other, whose fields are not lost for it.
    pub fn answered(
        &mut self,
        asked: &For,
        refused: Option<String>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.form.answered(asked, refused.is_none()) {
            return false;
        }
        match refused {
            Some(why) => self.error = Some(why.into()),
            None => self.closes(Self::is_open, cx),
        }
        cx.notify();
        true
    }
}

impl Render for NewBot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let look = match self.maker.drawn {
            true => look_row("new-bot", self, window, cx),
            false => div().into_any_element(),
        };
        let providers = self.there.providers(&self.shell, cx);
        let choices = self
            .shell
            .upgrade()
            .and_then(|shell| shell.read(cx).machines().read(cx).machines().cloned())
            .map(|read| crate::machines::choices(&read))
            .unwrap_or_default();
        let offered = self
            .shell
            .upgrade()
            .map(|shell| shell.read(cx).project_names())
            .unwrap_or_default();
        // Switched off before the projects were read: the first is ticked once they are.
        if !self.scope_all && self.scope.is_empty() {
            self.scope.extend(offered.first().cloned());
        }
        let machine = (choices.len() > 1).then(|| {
            let chosen = choices
                .iter()
                .position(|choice| choice.name == self.machine)
                .unwrap_or(0);
            let names: Vec<Option<String>> =
                choices.iter().map(|choice| choice.name.clone()).collect();
            let chooses = cx.entity().downgrade();
            section(
                "new-bot-machine-section".into(),
                "Machine",
                "Where it runs, its conversation and its memory with it.",
                vec![crate::machines::machine_choice(
                    "new-bot-machine",
                    "Machine",
                    &choices,
                    chosen,
                    Some(Box::new(move |at, _, cx| {
                        let name = names.get(at).cloned().flatten();
                        chooses
                            .update(cx, |this, cx| this.set_machine(name, cx))
                            .ok();
                    })),
                )],
                cx,
            )
        });
        // One under the other: side by side, a model's name would be cut.
        let bot_model = self.bot_model_shown(&providers);
        let models = vec![
            model_field(
                "new-bot-bot-model".into(),
                "Model of the bot",
                &bot_model,
                ModelOffer {
                    providers: &providers,
                    own: None,
                    follows: false,
                    only: None,
                },
                Self::set_bot_model,
                cx,
            ),
            model_field(
                "new-bot-sessions-model".into(),
                "Model of its sessions",
                &self.sessions_model,
                ModelOffer {
                    providers: &providers,
                    own: bot_model.provider.clone(),
                    follows: true,
                    only: None,
                },
                Self::set_sessions_model,
                cx,
            ),
        ];
        let sections_of = vec![
            section(
                "new-bot-name-look-section".into(),
                "Name and look",
                "How it shows in the sidebar.",
                vec![
                    Field::new(
                        "new-bot-name-field",
                        "Name",
                        boxed("new-bot-name", Input::new(&self.name), cx),
                    )
                    .into_any_element(),
                    look,
                ],
                cx,
            ),
            section(
                "new-bot-role-section".into(),
                "Role",
                "In your own words.",
                vec![role_field("new-bot", self.role.clone(), cx)],
                cx,
            ),
            section(
                "new-bot-scope-section".into(),
                "Scope",
                "The projects it may act in.",
                vec![scope_fields(
                    "new-bot",
                    self.scope_all,
                    &self.scope,
                    &offered,
                    &self.scope_search,
                    Self::set_all,
                    Self::set_scope,
                    cx,
                )],
                cx,
            ),
            section(
                "new-bot-mode-section".into(),
                "Mode",
                "Applied to the bot and to the sessions it launches.",
                vec![mode_radios(
                    "new-bot",
                    self.mode_shown(cx),
                    Self::set_mode,
                    cx,
                )],
                cx,
            ),
            section(
                "new-bot-models-section".into(),
                "Models",
                "Left alone, each uses the provider's recommended model.",
                models,
                cx,
            ),
        ];
        crate::dialogs::modal("new-bot-dialog", NEW_BOT, self.form.is_open(), cx)
            .sentence(
                "Someone you talk to: it launches sessions in its scope, follows them and reports \
                 to you.",
            )
            .wide()
            .scroll(&self.maker.scroll)
            .takes_focus()
            .on_close(move |_, cx| {
                this.update(cx, |this, cx| this.close(cx)).ok();
            })
            .child(
                sections(sections_of.into_iter().chain(machine), cx).child(problem_line(
                    "new-bot-error",
                    self.error.clone(),
                    space::SM,
                    cx,
                )),
            )
            .action(
                Button::primary("new-bot-create", "Create")
                    .disabled(self.form.is_waiting())
                    .on_click(cx.listener(|this, _, _, cx| this.create(cx))),
            )
    }
}

/// A bot's settings, from its page's "⋯": its name, role, mode, models, scope and look, and
/// the machine it runs on; Mark as default and Remove bot… are the menu's own entries. Filled from
/// `bot.show` on the bot's machine, and only what changed is sent.
pub struct BotSettings {
    shell: WeakEntity<Shell>,
    /// The bot as its machine said it when the dialog opened.
    bot: Option<Bot>,
    projects: Vec<String>,
    name: Entity<InputState>,
    role: Entity<TextareaState>,
    /// The model it runs on, and those of its sessions and its helpers.
    bot_model: ModelPick,
    sessions_model: ModelPick,
    helpers_model: ModelPick,
    /// Its mode, by its place in [`MODE_CHOICES`].
    mode: usize,
    /// The days after which a task that has not moved wakes the bot.
    stale_days: u32,
    /// The size of its context, in tokens, past which it compacts at rest.
    ceiling: u64,
    /// It is set apart from the user's other bots.
    apart: bool,
    /// "All projects" is ticked: the scope follows the projects as they are registered.
    scope_all: bool,
    /// The projects of its scope while it is not all.
    scope: Vec<String>,
    /// The projects the scope's list offers: those of the bot's machine, those of every machine
    /// the window shows, and those its scope names (machines are one).
    scope_projects: Vec<String>,
    scope_search: Entity<InputState>,
    look: LookChoice,
    maker: Maker,
    _suggests: Subscription,
    error: Option<SharedString>,
    /// Which opening of its two dialogs is open: what an answer is told from another's by, which
    /// comes once they closed and another bot's opened, or the same one's again.
    form: Opened,
    /// The removal's confirmation is open.
    removing: bool,
    /// The providers of its machine.
    there: ReadThere,
    /// The account chosen, `None` for the active one.
    account: Option<String>,
    /// The accounts offered last, still drawn while their field folds away.
    accounts: Vec<flottille_protocol::accounts::Offered>,
    /// The bot whose settings are asked for its account, and where it is in the dialog: it opens
    /// there.
    leads_to_account: Option<String>,
    account_at: ScrollAnchor,
    /// The routines it owns, read from its machine once the dialog opened.
    routines: Vec<crate::routines::Routine>,
    routine_rows: Listing<()>,
}

/// The days a task may go without movement, as the select offers them: a short list, not every
/// day up to the most.
const STALE_DAYS: [u32; 7] = [1, 2, 3, 5, 7, 14, 30];

/// The days the select offers: the short list, and `kept` in its place when it is another (a
/// value set elsewhere is shown as itself).
fn stale_days_offered(kept: u32) -> Vec<u32> {
    let mut offered = STALE_DAYS.to_vec();
    if !offered.contains(&kept) {
        offered.push(kept);
        offered.sort_unstable();
    }
    offered
}

/// The ceilings the select offers, in tokens: a short list, from the smallest the daemon takes.
const CEILINGS: [u64; 6] = [20_000, 60_000, 80_000, 120_000, 200_000, 400_000];

/// The ceilings the select offers: the short list, and `kept` in its place when it is another.
fn ceilings_offered(kept: u64) -> Vec<u64> {
    let mut offered = CEILINGS.to_vec();
    if !offered.contains(&kept) {
        offered.push(kept);
        offered.sort_unstable();
    }
    offered
}

/// A count of days as the select says it.
fn days_said(days: u32) -> String {
    match days {
        1 => "1 day".to_owned(),
        days => format!("{days} days"),
    }
}

impl Looks for BotSettings {
    fn look(&mut self) -> &mut LookChoice {
        &mut self.look
    }
    fn maker(&mut self) -> (&mut LookChoice, &mut Maker) {
        (&mut self.look, &mut self.maker)
    }
    fn others(&self, cx: &App) -> Vec<Look> {
        faces_of(&self.shell, self.bot.as_ref(), cx)
    }
    fn role(&self, cx: &App) -> String {
        self.role.read(cx).value().to_string()
    }
    fn said_picture(&mut self, why: Option<String>, _: &mut Context<Self>) {
        self.error = why.map(SharedString::from);
    }
}

impl BotSettings {
    pub fn new(shell: WeakEntity<Shell>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let role = cx.new(|cx| {
            let mut field = TextareaState::new(window, cx)
                .auto_grow(4, 12)
                .placeholder(ROLE_PLACEHOLDER);
            gpui_design_system::follow_theme(&mut field, cx);
            field
        });
        let maker = Maker::new();
        Self {
            _suggests: suggests(&role, cx),
            there: ReadThere::default(),
            account: None,
            accounts: Vec::new(),
            leads_to_account: None,
            account_at: ScrollAnchor::for_handle(maker.scroll.clone()),
            maker,
            shell,
            bot: None,
            projects: Vec::new(),
            name: line_field("for example Ada", window, cx),
            role,
            bot_model: ModelPick::default(),
            sessions_model: ModelPick::default(),
            helpers_model: ModelPick::default(),
            mode: 1,
            stale_days: flottille_core::bot::STALE_DAYS,
            ceiling: flottille_core::bot::CEILING,
            apart: false,
            scope_all: false,
            scope: Vec::new(),
            scope_projects: Vec::new(),
            scope_search: line_field("Add a project…", window, cx),
            look: LookChoice::new(),
            error: None,
            form: Opened::default(),
            removing: false,
            routines: Vec::new(),
            routine_rows: Listing::default(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.bot.is_some() && !self.removing
    }

    /// Whether one of its two dialogs is open: the settings, or the removal's confirmation.
    pub fn is_shown(&self) -> bool {
        self.bot.is_some()
    }

    /// The id of the bot whose settings are open.
    pub fn bot_id(&self) -> Option<&str> {
        self.bot
            .as_ref()
            .filter(|_| !self.removing)
            .map(|bot| bot.id.as_str())
    }

    /// Takes what `routine.list` answered on the bot's machine: the routines it owns.
    pub fn set_routines(&mut self, listed: &Value, cx: &mut Context<Self>) {
        let Some(bot) = &self.bot else {
            return;
        };
        self.routines = listed["routines"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|routine| routine["bot"]["id"] == bot.id.as_str())
            .filter_map(crate::routines::Routine::of)
            .collect();
        cx.notify();
    }

    /// The scope as the dialog says it: `None` for all projects, else the projects chosen, in
    /// the list's order.
    pub fn chosen_scope(&self) -> Option<Vec<String>> {
        if self.scope_all {
            return None;
        }
        Some(
            self.scope_projects
                .iter()
                .filter(|project| self.scope.contains(project))
                .cloned()
                .collect(),
        )
    }

    /// Offers `projects` in the scope's list too, each once: those of the other machines.
    pub fn offer_in_scope(&mut self, projects: Vec<String>) {
        for project in projects {
            if !self.scope_projects.contains(&project) {
                self.scope_projects.push(project);
            }
        }
    }

    fn set_all(&mut self, all: bool, cx: &mut Context<Self>) {
        self.scope_all = all;
        // Switched off with none chosen, it covers the first project of its machine: never none.
        if !all && self.scope.is_empty() {
            self.scope.extend(self.scope_projects.first().cloned());
        }
        cx.notify();
    }

    fn set_scope(&mut self, projects: Vec<String>, cx: &mut Context<Self>) {
        let Some(projects) = kept_scope(projects, cx) else {
            cx.notify();
            return;
        };
        // The order the chips were added in is the list's.
        for project in &projects {
            if !self.scope_projects.contains(project) {
                self.scope_projects.push(project.clone());
            }
        }
        self.scope = projects;
        cx.notify();
    }

    fn set_mode(&mut self, at: usize, cx: &mut Context<Self>) {
        self.mode = at;
        cx.notify();
    }

    /// The settings of `bot`, opened next, open on its account.
    pub fn lead_to_account(&mut self, bot: &str) {
        self.leads_to_account = Some(bot.to_owned());
    }

    /// `machine` answered its providers.
    pub fn providers_read(
        &mut self,
        machine: &str,
        answer: Result<&Value, String>,
        cx: &mut Context<Self>,
    ) {
        if self.there.read(machine, answer) {
            cx.notify();
        }
    }

    /// The accounts of the provider chosen, the active one first; none while there is nothing to
    /// choose.
    fn accounts_offered(&self) -> Vec<flottille_protocol::accounts::Offered> {
        let Some(bot) = &self.bot else {
            return Vec::new();
        };
        match self.bot_model.provider == bot.bot_provider {
            true => bot.accounts.clone(),
            false => self
                .bot_model
                .provider
                .as_ref()
                .and_then(|provider| bot.accounts_on.get(provider).cloned())
                .unwrap_or_default(),
        }
    }

    /// What the change chosen does, while it differs from what the bot runs on.
    fn change_said(&self, providers: &crate::providers::Providers) -> Option<SharedString> {
        let bot = self.bot.as_ref()?;
        let runs = bot.runs_on.as_ref()?;
        let pick = &self.bot_model;
        let provider = pick.provider.as_ref()?;
        let known = providers.get(provider);
        if *provider != runs.provider {
            let title = known.map_or(provider.as_str(), |known| known.title.as_str());
            return Some(moves_to(title).into());
        }
        // Each by the model it stands for: one left alone is the recommended one.
        let model = match &pick.model {
            Some(model) => known
                .and_then(|known| known.model(model))
                .map_or_else(|| Some(model.clone()), |known| Some(known.id.clone())),
            None => known.and_then(|known| Some(known.default_model()?.id.clone())),
        };
        let (Some(model), Some(on)) = (model, &runs.model) else {
            // What one of them stands for is not known: what is chosen is a change, or not.
            return (*pick != ModelPick::of_bot(bot)).then(|| TAKEN_NEXT.into());
        };
        let effort = pick.effort.clone().or_else(|| {
            known
                .and_then(|known| known.model(&model))
                .and_then(|model| model.default_effort.clone())
        });
        let differs = |chosen: &Option<String>, on: &Option<String>| {
            chosen.is_some() && on.is_some() && chosen != on
        };
        (model != *on || differs(&effort, &runs.effort)).then(|| TAKEN_NEXT.into())
    }

    /// Its account, beside its model: the active one, or one of its machine's, each with how much of
    /// it is used.
    fn account_field(
        &self,
        offered: Vec<flottille_protocol::accounts::Offered>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // The active one, first, while those of another provider fold away.
        offered.first()?;
        let chosen = offered
            .iter()
            .position(|one| one.name == self.account)
            .unwrap_or(0);
        let detail = SharedString::from(offered[chosen].detail.clone());
        let options = offered.iter().map(|one| {
            let key = one.name.clone().unwrap_or_else(|| "active-one".to_owned());
            SelectOption::new(key, one.title.clone()).line(one.detail.clone())
        });
        let this = cx.entity().downgrade();
        let names: Vec<Option<String>> = offered.iter().map(|one| one.name.clone()).collect();
        let select =
            Select::new("bot-settings-account", options, chosen).on_choose(move |at, _, cx| {
                let account = names[at].clone();
                this.update(cx, |this, cx| {
                    this.account = account;
                    cx.notify();
                })
                .ok();
            });
        let ink = palette(cx).mute;
        // How much of it is used: another account's fades in where it was.
        let used = changing("bot-settings-account-detail", detail, move |said| {
            div()
                .id("bot-settings-account-used")
                .reads(said.clone())
                .text_size(px(12.))
                .text_color(ink)
                .child(said)
                .test_support()
                .into_any_element()
        });
        Some(
            Field::new("bot-settings-account-field", "Account", select)
                .trailing(used)
                .hint("It goes on there with its next turn, at once when something waits.")
                .into_any_element(),
        )
    }

    fn set_bot_model(&mut self, model: ModelPick, cx: &mut Context<Self>) {
        // An account is its provider's: another one starts on its active one.
        if model.provider != self.bot_model.provider {
            self.account = self
                .bot
                .as_ref()
                .filter(|bot| bot.bot_provider == model.provider)
                .and_then(|bot| bot.account.clone());
        }
        self.bot_model = model;
        cx.notify();
    }

    fn set_sessions_model(&mut self, model: ModelPick, cx: &mut Context<Self>) {
        self.sessions_model = model;
        cx.notify();
    }

    fn set_helpers_model(&mut self, model: ModelPick, cx: &mut Context<Self>) {
        self.helpers_model = model;
        cx.notify();
    }

    /// The field that adds a project to its scope.
    pub fn scope_search(&self) -> &Entity<InputState> {
        &self.scope_search
    }

    /// Shows `picture` as the bot's own in the look's preview, while its look is one.
    pub fn show_picture(&mut self, picture: Option<Arc<gpui_kit::Image>>, cx: &mut Context<Self>) {
        if self.look.has_picture {
            self.look.image = picture;
            cx.notify();
        }
    }

    pub fn is_removing(&self) -> bool {
        self.removing
    }

    pub fn name_field(&self) -> &Entity<InputState> {
        &self.name
    }

    pub fn role_field(&self) -> &Entity<TextareaState> {
        &self.role
    }

    /// The projects of the bot's machine, which its scope offers.
    pub fn projects(&self) -> &[String] {
        &self.projects
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Takes the picture at `path` for the look.
    pub fn take_picture(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        self.picked(path.to_owned(), cx);
    }

    /// Opens the settings of `bot`, as its machine said it, its fields holding what it has.
    pub fn open(
        &mut self,
        bot: Bot,
        projects: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.name.update(cx, |field, cx| {
            field.set_value(bot.name.clone(), window, cx)
        });
        self.role.update(cx, |field, cx| {
            field.set_value(bot.role.clone(), window, cx)
        });
        self.bot_model = ModelPick::of_bot(&bot);
        self.sessions_model = ModelPick::of_sessions(&bot);
        self.helpers_model = ModelPick::of_helpers(&bot);
        if self.there.on(bot.machine.as_deref())
            && let Some(machine) = &bot.machine
        {
            ask_providers(&self.shell, machine.clone(), cx);
        }
        self.mode = MODE_CHOICES
            .iter()
            .position(|(key, _, _)| *key == bot.mode)
            .unwrap_or(1);
        self.look = LookChoice::of_bot(&bot);
        self.stale_days = bot.stale_days;
        self.ceiling = bot.ceiling;
        self.account = bot.account.clone();
        let leads = self.leads_to_account.take().as_ref() == Some(&bot.id);
        let leads = leads && !bot.accounts.is_empty();
        self.apart = bot.apart;
        self.scope_all = bot.scope.is_none();
        self.scope = bot.scope.clone().unwrap_or_default();
        self.scope_projects = projects.clone();
        self.offer_in_scope(self.scope.clone());
        self.projects = projects;
        // Its routines are read from its machine now: their rows unfold as they come.
        self.routines.clear();
        self.routine_rows = Listing::default();
        self.bot = Some(bot);
        self.error = None;
        self.form.open(());
        self.removing = false;
        self.opens(cx);
        self.account_at = ScrollAnchor::for_handle(self.maker.scroll.clone());
        if leads {
            // Where it is is known once the dialog was drawn.
            let (at, this) = (self.account_at.clone(), cx.entity().downgrade());
            window.on_next_frame(move |window, _| {
                window.on_next_frame(move |window, cx| {
                    at.scroll_to(window, cx);
                    window.on_next_frame(move |_, cx| {
                        this.update(cx, |_, cx| cx.notify()).ok();
                    });
                });
            });
        }
        cx.notify();
    }

    /// Opens the confirmation of removing `bot`.
    pub fn open_removal(&mut self, bot: Bot, cx: &mut Context<Self>) {
        self.bot = Some(bot);
        self.error = None;
        self.form.open(());
        self.removing = true;
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.form.close();
        self.closed(cx);
    }

    /// What a dialog closed lets go of.
    fn closed(&mut self, cx: &mut Context<Self>) {
        self.bot = None;
        self.removing = false;
        self.closes(Self::is_open, cx);
        cx.notify();
    }

    /// What `bot.set` is asked: what differs from what the bot had, nothing else, so that its
    /// process is let go only for a new role.
    fn changes(&self, bot: &Bot, cx: &App) -> serde_json::Map<String, Value> {
        let mut changes = serde_json::Map::new();
        let name = self.name.read(cx).value().trim().to_owned();
        if name != bot.name {
            changes.insert("name".into(), name.into());
        }
        let role = self.role.read(cx).value().to_string();
        if role != bot.role {
            changes.insert("role".into(), role.into());
        }
        if MODE_CHOICES[self.mode].0 != bot.mode {
            changes.insert("mode".into(), MODE_CHOICES[self.mode].0.into());
        }
        let models = [&self.bot_model, &self.sessions_model, &self.helpers_model];
        let had = [
            &ModelPick::of_bot(bot),
            &ModelPick::of_sessions(bot),
            &ModelPick::of_helpers(bot),
        ];
        if models != had {
            let [own, sessions, helpers] = models;
            changes.insert(
                "models".into(),
                json!({
                    "bot": own.model,
                    "bot_effort": own.effort,
                    "bot_provider": own.provider,
                    "sessions": sessions.model,
                    "sessions_effort": sessions.effort,
                    "sessions_provider": sessions.provider,
                    "helpers": helpers.model,
                    "helpers_effort": helpers.effort,
                    "helpers_provider": helpers.provider,
                }),
            );
        }
        if self.stale_days != bot.stale_days {
            changes.insert("stale_days".into(), self.stale_days.into());
        }
        if self.ceiling != bot.ceiling {
            changes.insert("ceiling".into(), self.ceiling.into());
        }
        if self.apart != bot.apart {
            changes.insert("apart".into(), self.apart.into());
        }
        // The account named for the provider it leaves goes with it, unsaid.
        let had = (self.bot_model.provider == bot.bot_provider)
            .then(|| bot.account.clone())
            .flatten();
        if self.account != had {
            changes.insert("account".into(), json!(self.account));
        }
        // The scope, as a set: the order of its projects changes nothing.
        let scope = self.chosen_scope();
        let had = bot.scope.clone().map(|mut had| {
            had.sort();
            had
        });
        let mut wanted = scope.clone();
        if let Some(wanted) = &mut wanted {
            wanted.sort();
        }
        if wanted != had {
            changes.insert(
                "scope".into(),
                match scope {
                    None => "all".into(),
                    Some(projects) => json!(projects),
                },
            );
        }
        // A picture already there stays unless a colour, an icon or another picture is chosen.
        if !self.look.keeps_its_picture() {
            let (mut look, picture) = self.look.params();
            let had = LookChoice::of(&bot.look).params().0;
            if had != look || picture.is_some() {
                // What changed is said alone, so that nothing changed elsewhere meanwhile is taken
                // back, and a name of a later version, which draws nothing here, is kept. A machine
                // of before is told the head, the colour and the mouth whatever changed.
                if let (Some(face), Some(had)) = (
                    look.get_mut("face").and_then(Value::as_object_mut),
                    had.get("face"),
                ) {
                    let whole =
                        |key: &str| !bot.takes_parts && ["head", "colour", "mouth"].contains(&key);
                    face.retain(|key, name| whole(key) || had[key] != *name);
                    if bot.takes_parts {
                        // No mouth is said, and one that did not change is null: left out beside a
                        // head and a colour, it would be none.
                        if had["mouth"].as_bool().unwrap_or(false) != self.look.mouth {
                            face.insert("mouth".to_owned(), self.look.mouth.into());
                        } else if face.contains_key("head") && face.contains_key("colour") {
                            face.insert("mouth".to_owned(), Value::Null);
                        }
                    }
                }
                changes.insert("look".into(), look);
                if let Some(picture) = picture {
                    changes.insert("picture".into(), picture.into());
                }
            }
        }
        changes
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(bot) = self.bot.clone() else { return };
        if self.form.is_waiting() {
            return;
        }
        if !self.scope_all && kept_scope(self.scope.clone(), cx).is_none() {
            return;
        }
        let changes = self.changes(&bot, cx);
        if changes.is_empty() {
            self.close(cx);
            return;
        }
        let mut params = Value::Object(changes);
        params["bot"] = bot.id.clone().into();
        let sent = params["look"]["face"].clone();
        let (shell, asked) = (self.shell.clone(), self.form.ask(()));
        let machine = bot.machine.clone();
        cx.defer(move |cx| {
            shell
                .update(cx, |shell, cx| {
                    shell.ask_bot(
                        "bot.set",
                        params,
                        Then::Set(bot.id.clone(), sent, asked),
                        machine,
                        cx,
                    )
                })
                .ok();
        });
        cx.notify();
    }

    fn remove(&mut self, cx: &mut Context<Self>) {
        let Some(bot) = self.bot.clone() else { return };
        let (shell, asked) = (self.shell.clone(), self.form.ask(()));
        cx.defer(move |cx| {
            shell
                .update(cx, |shell, cx| shell.remove_bot(&bot, asked, cx))
                .ok();
        });
        cx.notify();
    }

    /// The daemon answered the set or the removal that `asked` came from. Whether that opening is
    /// still open: the answer is for no other, whose changes are not lost for it.
    pub fn answered(
        &mut self,
        asked: &For,
        refused: Option<String>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.form.answered(asked, refused.is_none()) {
            return false;
        }
        match refused {
            Some(why) => self.error = Some(why.into()),
            None => self.closed(cx),
        }
        cx.notify();
        true
    }
}

/// The routines the bot owns (`docs/bots.md`, "Its routines"): one row each, its name, its
/// schedule or event and its last result, unfolding and fading in as it is read, opening the
/// routine's page; a quiet sentence while it owns none.
fn routines_field(this: &mut BotSettings, cx: &mut Context<BotSettings>) -> AnyElement {
    let (now, reduce) = (cx.background_executor().now(), cx.reduce_motion());
    let routines = this.routines.clone();
    this.routine_rows
        .sync(routines.iter().map(|r| (r.id.clone(), ())), now, reduce);
    let drawn: Vec<_> = this
        .routine_rows
        .rows()
        .map(|row| (row.key.to_owned(), row.placement))
        .collect();
    let p = palette(cx);
    let mut card = ListCard::new("bot-settings-routines");
    for (key, placement) in drawn {
        let Some(routine) = routines.iter().find(|r| r.id == key) else {
            continue;
        };
        let row_id = format!("bot-routine-{}", routine.name);
        let last = match &routine.last {
            Some(last) => format!(
                "{} · {}",
                crate::session::said_at(last.started_at),
                last.said()
            ),
            None => "Not run yet".to_owned(),
        };
        let meta = div()
            .id(ElementId::Name(format!("{row_id}-meta").into()))
            .reads(SharedString::from(last.clone()))
            .mono(11.)
            .text_color(p.faint)
            .whitespace_nowrap()
            .overflow_hidden()
            .text_ellipsis()
            .child(SharedString::from(last))
            .test_support();
        let (shell, closes) = (this.shell.clone(), cx.entity().downgrade());
        let (project, id) = (routine.project.clone(), routine.id.clone());
        let row = ListRow::new(ElementId::Name(row_id.into()), routine.name.clone())
            .line(routine.trigger())
            .trailing(meta)
            .on_click(move |_, window, cx| {
                closes.update(cx, |this, cx| this.close(cx)).ok();
                shell
                    .update(cx, |shell, cx| {
                        shell.open_routine(&project, &id, window, cx)
                    })
                    .ok();
            });
        card = card.item(
            ElementId::Name(format!("bot-routine-item-{}", routine.name).into()),
            placement,
            row,
        );
    }
    let none = div()
        .id("bot-settings-routines-none")
        .text_size(px(12.5))
        .text_color(p.mute)
        .reads(NO_ROUTINES)
        .child(NO_ROUTINES)
        .test_support();
    // Under its section's title, which names it once.
    div()
        .id("bot-settings-routines-field")
        .reads("Routines")
        .flex()
        .flex_col()
        .child(presence(
            "bot-settings-routines-none-block",
            routines.is_empty(),
            none,
        ))
        .child(presence(
            "bot-settings-routines-block",
            !routines.is_empty(),
            card,
        ))
        .test_support()
        .into_any_element()
}

/// What a bot's settings say while it owns no routine.
pub const NO_ROUTINES: &str =
    "None yet: ask the bot for one, and each run's result comes back to it.";

impl Render for BotSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self
            .bot
            .as_ref()
            .map(|bot| bot.name.clone())
            .unwrap_or_default();
        let closes = cx.entity().downgrade();
        let look = match self.maker.drawn {
            true => look_row("bot-settings", self, window, cx),
            false => div().into_any_element(),
        };
        let providers = self.there.providers(&self.shell, cx);
        let days_of = cx.entity().downgrade();
        let offered = stale_days_offered(self.stale_days);
        let chosen = offered
            .iter()
            .position(|days| *days == self.stale_days)
            .unwrap_or_default();
        let days = Select::new(
            "bot-settings-stale-days",
            offered
                .iter()
                .map(|days| SelectOption::new(days.to_string(), days_said(*days))),
            chosen,
        )
        .on_choose(move |at, _, cx| {
            let days = offered[at];
            days_of
                .update(cx, |this, cx| {
                    this.stale_days = days;
                    cx.notify();
                })
                .ok();
        });
        let ceiling_of = cx.entity().downgrade();
        let ceilings = ceilings_offered(self.ceiling);
        let chosen = ceilings
            .iter()
            .position(|tokens| *tokens == self.ceiling)
            .unwrap_or_default();
        let ceiling = Select::new(
            "bot-settings-ceiling",
            ceilings.iter().map(|tokens| {
                SelectOption::new(
                    tokens.to_string(),
                    format!("{} tokens", crate::settings::grouped(*tokens as usize)),
                )
            }),
            chosen,
        )
        .on_choose(move |at, _, cx| {
            let tokens = ceilings[at];
            ceiling_of
                .update(cx, |this, cx| {
                    this.ceiling = tokens;
                    cx.notify();
                })
                .ok();
        });
        let talks_of = cx.entity().downgrade();
        let talks = Switch::new(
            "bot-settings-talks",
            !self.apart,
            "Talks with your other bots",
        )
        .on_click(move |_, _, cx| {
            talks_of
                .update(cx, |this, cx| {
                    this.apart = !this.apart;
                    cx.notify();
                })
                .ok();
        });
        let scope = scope_fields(
            "bot-settings",
            self.scope_all,
            &self.scope,
            &self.scope_projects,
            &self.scope_search,
            Self::set_all,
            Self::set_scope,
            cx,
        );
        let routines = routines_field(self, cx);
        // Its machine, which it never leaves: said as the picker says a machine, its icon in its
        // colour.
        let choices = self
            .shell
            .upgrade()
            .and_then(|shell| shell.read(cx).machines().read(cx).machines().cloned())
            .map(|read| crate::machines::choices(&read))
            .unwrap_or_default();
        let its = self.bot.as_ref().and_then(|bot| bot.machine.clone());
        // Its machine, which it never leaves: said, not chosen, its icon in its colour as the
        // picker draws it, then its role and state.
        let shown = choices
            .iter()
            .find(|choice| choice.name == its)
            .cloned()
            .unwrap_or_else(|| crate::machines::Choice {
                name: its.clone(),
                title: its.clone().unwrap_or_else(|| "This machine".to_owned()),
                role: None,
                state: String::new(),
                icon: "desktop".to_owned(),
                colour: "grey".to_owned(),
                online: true,
            });
        let tint = shade(&shown.colour);
        let p = palette(cx);
        #[cfg(feature = "test-support")]
        crate::face::seen::note_colour(
            &ElementId::Name("bot-settings-machine-leading".into()),
            tint,
        );
        // Under its section's title, which names it once.
        let machine = div()
            .id("bot-settings-machine-field")
            .child(
                div()
                    .id("bot-settings-machine")
                    .reads(shown.title.clone())
                    .flex()
                    .items_center()
                    .gap(space::SM)
                    .child(
                        icon(crate::glyphs::device(&shown.icon))
                            .size(px(16.))
                            .text_color(tint),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(p.text)
                            .child(shown.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(p.mute)
                            .child(shown.detail()),
                    )
                    .test_support(),
            )
            .into_any_element();
        // One under the other: side by side, a model's name would be cut.
        // A machine of before says no provider of a bot, and takes none.
        let before = self
            .bot
            .as_ref()
            .filter(|bot| bot.bot_provider.is_none())
            .and_then(|_| starts_on(&providers));
        let own = self.bot_model.provider.clone().or_else(|| before.clone());
        let offer = |follows| ModelOffer {
            providers: &providers,
            own: own.clone(),
            follows,
            only: before.clone(),
        };
        let ink = p.mute;
        // What the change does, under the choice, only while there is one.
        let said = presence_of(
            "bot-settings-change-block",
            self.change_said(&providers),
            move |said| {
                changing("bot-settings-change-text", said, move |said| {
                    div()
                        .id("bot-settings-change")
                        .reads(said.clone())
                        .text_size(px(12.5))
                        .text_color(ink)
                        .child(said)
                        .test_support()
                        .into_any_element()
                })
                .into_any_element()
            },
        )
        .space(space::SM);
        let accounts = self.accounts_offered();
        let several = !accounts.is_empty();
        if several {
            self.accounts = accounts;
        }
        let account = self
            .account_field(self.accounts.clone(), cx)
            .unwrap_or_else(|| div().into_any_element());
        let bot_model = model_field(
            "bot-settings-bot-model".into(),
            "Model of the bot",
            &self.bot_model,
            offer(false),
            Self::set_bot_model,
            cx,
        );
        let models = vec![
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(bot_model)
                .child(said)
                .child(presence("bot-settings-account-block", several, account).space(space::LG))
                .into_any_element(),
            model_field(
                "bot-settings-sessions-model".into(),
                "Model of its sessions",
                &self.sessions_model,
                offer(true),
                Self::set_sessions_model,
                cx,
            ),
            model_field(
                "bot-settings-helpers-model".into(),
                "Model of its helpers",
                &self.helpers_model,
                offer(true),
                Self::set_helpers_model,
                cx,
            ),
        ];
        let sections_of = vec![
            section(
                "bot-settings-name-look-section".into(),
                "Name and look",
                "How it shows in the sidebar.",
                vec![
                    Field::new(
                        "bot-settings-name-field",
                        "Name",
                        boxed("bot-settings-name", Input::new(&self.name), cx),
                    )
                    .into_any_element(),
                    look,
                ],
                cx,
            ),
            section(
                "bot-settings-role-section".into(),
                "Role",
                "In your own words.",
                vec![role_field("bot-settings", self.role.clone(), cx)],
                cx,
            ),
            section(
                "bot-settings-scope-section".into(),
                "Scope",
                "The projects it may act in.",
                vec![scope],
                cx,
            ),
            section(
                "bot-settings-mode-section".into(),
                "Mode",
                "Applied to the bot and to the sessions it launches.",
                vec![mode_radios("bot-settings", self.mode, Self::set_mode, cx)],
                cx,
            ),
            div()
                .id("bot-settings-models-line")
                .anchor_scroll(Some(self.account_at.clone()))
                .child(section(
                    "bot-settings-models-section".into(),
                    "Models",
                    "Left alone, each uses the provider's recommended model.",
                    models,
                    cx,
                ))
                .into_any_element(),
            section(
                "bot-settings-tasks-section".into(),
                "Tasks",
                "A task that does not move wakes it.",
                vec![
                    Field::new(
                        "bot-settings-stale-days-field",
                        "A task counts as not moving after",
                        days,
                    )
                    .into_any_element(),
                ],
                cx,
            ),
            section(
                "bot-settings-compaction-section".into(),
                "Compaction",
                "Past this size, at rest, it files what lasts and starts afresh.",
                vec![
                    Field::new("bot-settings-ceiling-field", "Compacts past", ceiling)
                        .into_any_element(),
                ],
                cx,
            ),
            section(
                "bot-settings-others-section".into(),
                "Other bots",
                "Off, it writes to none of them and takes no message of theirs.",
                vec![talks.into_any_element()],
                cx,
            ),
            section(
                "bot-settings-routines-section".into(),
                "Routines",
                "What it runs on its own.",
                vec![routines],
                cx,
            ),
            section(
                "bot-settings-machine-section".into(),
                "Machine",
                "Where it runs, its conversation and its memory with it.",
                vec![machine],
                cx,
            ),
        ];
        let settings = crate::dialogs::modal(
            "bot-settings",
            format!("{name}'s settings"),
            self.bot.is_some() && !self.removing,
            cx,
        )
        .sentence("Changes apply from its next message.")
        .wide()
        .scroll(&self.maker.scroll)
        .takes_focus()
        .on_close(move |_, cx| {
            closes.update(cx, |this, cx| this.close(cx)).ok();
        })
        .child(sections(sections_of, cx).child(problem_line(
            "bot-settings-error",
            self.error.clone().filter(|_| !self.removing),
            space::SM,
            cx,
        )))
        .action(
            Button::primary("bot-settings-save", "Save")
                .disabled(self.form.is_waiting())
                .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
        );
        let confirms = cx.entity().downgrade();
        let cancels = cx.entity().downgrade();
        let removal = crate::dialogs::confirm(
            "bot-removal",
            format!("Remove the bot {name}?"),
            self.removing,
            cx,
        )
        .sentence(
            "Its conversation, its settings and its own memory go with it. What it noted in a \
             project's memory stays there, and the sessions it launched stay yours.",
        )
        .action("Remove bot")
        .refused(self.error.clone().filter(|_| self.removing))
        .on_confirm(move |_, cx| {
            confirms.update(cx, |this, cx| this.remove(cx)).ok();
        })
        .on_cancel(move |_, cx| {
            cancels.update(cx, |this, cx| this.close(cx)).ok();
        });
        div().child(settings).child(removal)
    }
}

/// A bot's notebook, read only, from its page's "⋯" (`docs/bots.md`, "Its notebook"): the text
/// the bot keeps for itself, as its machine gave it, scrolled in the kit's modal. The user reads it
/// and never has to; nothing here writes it.
pub struct BotNotebook {
    /// The bot's name and its text, while it is open; what it showed last stays while it fades out.
    shown: Option<(String, String)>,
    open: bool,
}

impl BotNotebook {
    pub fn new() -> Self {
        Self {
            shown: None,
            open: false,
        }
    }

    /// Opens the notebook of the bot `name`, holding `text`.
    pub fn show(&mut self, name: &str, text: &str, cx: &mut Context<Self>) {
        self.shown = Some((name.to_owned(), text.to_owned()));
        self.open = true;
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        cx.notify();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }
}

impl Default for BotNotebook {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for BotNotebook {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let (name, text) = self.shown.clone().unwrap_or_default();
        let closes = cx.entity().downgrade();
        let empty = text.trim().is_empty();
        let modal =
            crate::dialogs::modal("bot-notebook", format!("{name}'s notebook"), self.open, cx)
                .sentence(match empty {
                    true => {
                        "Its notebook is empty: the bot writes in it what it is in the middle of."
                    }
                    false => {
                        "What the bot keeps for itself: what it is in the middle of, why, what it \
                waits for. Read only."
                    }
                })
                .large()
                .takes_focus()
                .on_close(move |_, cx| {
                    closes.update(cx, |this, cx| this.close(cx)).ok();
                });
        if empty {
            return modal;
        }
        let text = SharedString::from(text);
        modal.child(
            div()
                .id("bot-notebook-text")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .py(space::SM)
                .px(space::MD)
                .rounded(px(8.))
                .bg(p.field)
                .border_1()
                .border_color(p.line)
                .text_size(px(13.))
                .text_color(p.text)
                .whitespace_normal()
                .reads(text.clone())
                .child(text)
                .test_support(),
        )
    }
}

/// A bot's own memory, from its page's "⋯" (`docs/memory.md`, "A bot's memory"): the list and
/// actions of a project's Memory tab, of the entries only this bot reads, asked of the machine it
/// runs on, in the kit's modal.
pub struct BotMemory {
    /// The bot's id and name, and its list, while it is open; what it showed last stays while it
    /// fades out.
    shown: Option<(String, String, Entity<crate::memory::MemoryTab>)>,
    open: bool,
}

impl BotMemory {
    pub fn new() -> Self {
        Self {
            shown: None,
            open: false,
        }
    }

    /// Opens the memory of the bot `id`, named `name`, with `tab`, its list.
    pub fn show(
        &mut self,
        id: &str,
        name: &str,
        tab: Entity<crate::memory::MemoryTab>,
        cx: &mut Context<Self>,
    ) {
        self.shown = Some((id.to_owned(), name.to_owned(), tab));
        self.open = true;
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        cx.notify();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The list of the bot `id`'s memory, while it is open.
    pub fn tab_of(&self, id: &str) -> Option<Entity<crate::memory::MemoryTab>> {
        self.shown
            .as_ref()
            .filter(|(shown, _, _)| self.open && shown == id)
            .map(|(_, _, tab)| tab.clone())
    }

    /// The list shown, while it is open.
    pub fn tab(&self) -> Option<Entity<crate::memory::MemoryTab>> {
        self.shown
            .as_ref()
            .filter(|_| self.open)
            .map(|(_, _, tab)| tab.clone())
    }
}

impl Default for BotMemory {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for BotMemory {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self
            .shown
            .as_ref()
            .map(|(_, name, _)| name.clone())
            .unwrap_or_default();
        let closes = cx.entity().downgrade();
        let modal = crate::dialogs::modal("bot-memory", format!("{name}'s memory"), self.open, cx)
            .large()
            .takes_focus()
            .on_close(move |_, cx| {
                closes.update(cx, |this, cx| this.close(cx)).ok();
            });
        match &self.shown {
            Some((_, _, tab)) => modal.child(crate::dialogs::following(
                "bot-memory-list",
                div()
                    .id("bot-memory-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(tab.clone()),
                window,
                cx,
            )),
            None => modal,
        }
    }
}

/// The menu of a bot: its page's ⋯ (`row` false) or its row's, which a right click opens (`row`
/// true), the same entries from this one code: its settings, its notebook (read only), its
/// routines (`routines` of them, which open the Routines showing its own), its
/// memory, what was done in its scope, Show its work (`show_work`), Mark as default, and Remove bot… as the danger entry,
/// after a line; no Stop, no Start.
pub fn menu(
    shell: WeakEntity<Shell>,
    bot: &str,
    routines: usize,
    show_work: bool,
    hidden: bool,
    row: bool,
    cx: &mut App,
) -> Entity<Menu> {
    let prefix = match row {
        true => bot_row_menu_id(bot),
        false => BOT_MENU.to_owned(),
    };
    let entry = |key: &str| ElementId::Name(format!("{prefix}-{key}").into());
    let (work, w) = (shell.clone(), bot.to_owned());
    let (done, d) = (shell.clone(), bot.to_owned());
    let (settings, notebook, owned, memory, default, hide, remove) = (
        shell.clone(),
        shell.clone(),
        shell.clone(),
        shell.clone(),
        shell.clone(),
        shell.clone(),
        shell,
    );
    let id = |_: ()| bot.to_owned();
    let (a, n, r, m, b, h, c) = (id(()), id(()), id(()), id(()), id(()), id(()), id(()));
    cx.new(|cx| {
        let menu = Menu::new(ElementId::Name(prefix.clone().into()), "Bot actions", cx);
        let menu = match row {
            true => menu.context(),
            false => menu,
        };
        menu.entry(
            entry("settings"),
            SETTINGS_ENTRY,
            Some(Icon::Settings),
            move |window, cx| {
                settings
                    .update(cx, |shell, cx| shell.open_bot_settings(&a, window, cx))
                    .ok();
            },
        )
        .entry(
            entry("notebook"),
            NOTEBOOK_ENTRY,
            Some(Icon::File),
            move |_, cx| {
                notebook
                    .update(cx, |shell, cx| shell.open_bot_notebook(&n, cx))
                    .ok();
            },
        )
        .entry(
            entry("routines"),
            routines_entry(routines),
            Some(crate::glyphs::ROUTINES),
            move |window, cx| {
                owned
                    .update(cx, |shell, cx| shell.open_bot_routines(&r, window, cx))
                    .ok();
            },
        )
        .entry(
            entry("memory"),
            MEMORY_ENTRY,
            Some(Icon::Text),
            move |_, cx| {
                memory
                    .update(cx, |shell, cx| shell.open_bot_memory(&m, cx))
                    .ok();
            },
        )
        .entry(
            entry("done"),
            crate::done::ENTRY,
            Some(Icon::Clock),
            move |_, cx| {
                done.update(cx, |shell, cx| shell.open_bot_done(&d, cx))
                    .ok();
            },
        )
        .switch(
            entry("work"),
            SHOW_WORK,
            Some(crate::glyphs::SHOW),
            show_work,
            move |_, cx| {
                work.update(cx, |shell, cx| shell.toggle_bot_work(&w, cx))
                    .ok();
            },
        )
        .entry(
            entry("default"),
            MARK_DEFAULT,
            Some(Icon::Check),
            move |_, cx| {
                default
                    .update(cx, |shell, cx| shell.mark_default_bot(&b, cx))
                    .ok();
            },
        )
        // This machine's view alone, as a project's row has it (#2101); a bot hidden, its page
        // opened from a notification or the switcher, is shown again from the same entry.
        .entry(
            entry("hide"),
            match hidden {
                true => SHOW_HERE,
                false => crate::tree::HIDE_LABEL,
            },
            // "Show its work" has the eye: this machine's own icon tells this one apart.
            Some(match hidden {
                true => crate::glyphs::device("desktop"),
                false => crate::glyphs::HIDE,
            }),
            move |window, cx| {
                hide.update(cx, |shell, cx| match shell.is_bot_hidden(&h) {
                    true => shell.show_bot(&h, window, cx),
                    false => shell.hide_bot(&h, window, cx),
                })
                .ok();
            },
        )
        .danger(entry("remove"), REMOVE_BOT, move |_, cx| {
            remove
                .update(cx, |shell, cx| shell.open_bot_removal(&c, cx))
                .ok();
        })
    })
}

/// A bot's picture, decoded from what `bot.show` gave.
pub fn picture_of(shown: &Value) -> Option<Arc<gpui_kit::Image>> {
    use base64::Engine as _;
    let data = shown["bot"]["picture"].as_str()?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .ok()?;
    Some(Arc::new(gpui_kit::Image::from_bytes(
        gpui_kit::ImageFormat::Png,
        bytes,
    )))
}

/// The bot's page header, as the prototype draws it: its avatar at 40 px, its name and, for a bot
/// of another machine, that machine's mark, whose badge alone says it is off (its state is its
/// face's or its row's to say, #2112; the mark's tooltip keeps the words), then Settings and its ⋯. A face is still there, with its events
/// (blinks, glances, changes), not alive: a face's frames redraw it alone only where GPUI can draw
/// the view around it again from its last frame, and a page with a composer cannot be (its slash
/// menu is a deferred draw, which `gpui-fast` will not splice around), so an alive face would
/// build the whole page on every frame.
#[allow(clippy::too_many_arguments)]
pub fn header(
    shell: WeakEntity<Shell>,
    bot: &Bot,
    picture: Option<Arc<gpui_kit::Image>>,
    waiting: bool,
    home: Option<&crate::model::Home>,
    menu: Option<Entity<Menu>>,
    rail: Option<AnyElement>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let name = SharedString::from(bot.name.clone());
    // Another machine's bot says which after its name, as its row does (#2101).
    let machine = home.map(|home| {
        div()
            .id(bot_page_machine_id(&bot.id))
            .flex_none()
            // The mark says it to a client.
            .noted(SharedString::from(home.said()))
            .child(crate::tree::machine_mark(
                ElementId::Name(format!("bot-page-machine-icon-{}", bot.id).into()),
                home,
                gpui_design_system::MarkSize::Medium,
                None,
            ))
            .test_support()
    });
    let face = face(
        bot,
        page_face_id(&bot.id),
        FaceSize::Medium,
        waiting,
        window,
        cx,
    );
    // A face's head is drawn inside its square with room around it for its moves: its frame
    // comes a step closer to the name, so that the head stands 12 px from it, as the prototype's
    // avatar does.
    let inset = match face.is_some() {
        true => -space::XS,
        false => gpui_kit::Pixels::ZERO,
    };
    let avatar = face.unwrap_or_else(|| avatar(bot, PAGE_AVATAR, picture, waiting, window, cx));
    let fade = changed(&"bot-title".into(), &name, window, cx);
    let id = bot.id.clone();
    let settings = Button::icon(bot_settings_button_id(), Icon::Settings, "Settings").on_click(
        move |_, window, cx| {
            shell
                .update(cx, |shell, cx| shell.open_bot_settings(&id, window, cx))
                .ok();
        },
    );
    div()
        .id("bot-header")
        .flex()
        .items_center()
        .gap(space::MD)
        .min_w_0()
        .flex_1()
        .child(
            div()
                .id(bot_page_avatar_id(&bot.id))
                .flex_none()
                .mr(inset)
                .size(px(PAGE_AVATAR))
                .flex()
                .items_center()
                .justify_center()
                .child(avatar)
                .test_support(),
        )
        .child(
            div()
                .id("bot-title")
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(14.))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .opacity(fade)
                .reads(name.clone())
                .child(name)
                .test_support(),
        )
        .children(machine)
        .child(div().flex_1())
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(space::XS)
                .children(rail)
                .child(settings)
                .when_some(menu, |d, menu| d.child(menu)),
        )
        .test_support()
}
