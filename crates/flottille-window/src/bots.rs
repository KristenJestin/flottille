//! The bots in the window (`docs/bots.md`): the sidebar's "Bots" section above the projects, one
//! row per bot with its avatar, its name and its state, and "New bot" at its end; the dialog that
//! makes one; and the settings of a bot, from its page's "⋯": role, mode, models, home project,
//! scope, look, Mark as default and Remove bot…. There is no Stop and no Start: a bot is always on.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_design_system::{
    Button, CheckState, Checkbox, Field, Icon, Item, ListCard, ListRow, Listing, Menu, Select,
    SelectOption, Swatch, Swatches, Switch, TreeRow, Type as _, changed, changing, fade, icon,
    palette, presence, presence_of, space, tipped,
};
use gpui_kit::base::input::{Input, InputEvent, InputState, TextareaState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, Focusable as _,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, TestSupportExt as _, WeakEntity, Window,
    div, img, px,
};
use serde_json::{Value, json};

use crate::commands::{boxed, boxed_short, line_field, problem_line, stack};
use crate::face::{Expression, Face, FaceSize, Head};
use crate::machines::{COLOURS, shade};
use crate::model::{Bot, BotLook};
use crate::shell::Shell;

/// The placeholder of a new bot's role, which starts empty.
pub const ROLE_PLACEHOLDER: &str = "What this bot may do alone, and what it asks you first";
/// "New bot", at the end of the section.
pub const NEW_BOT: &str = "New bot";
/// "All projects", the scope that follows the projects as they are registered.
pub const ALL_PROJECTS: &str = "All projects";
/// Why the home project's box of the scope cannot be unticked: its tooltip.
pub const HOME_IN_SCOPE: &str = "The home project is always in the scope";
/// The ⋯ menu's entries of a bot's page.
pub const SETTINGS_ENTRY: &str = "Settings…";
pub const NOTEBOOK_ENTRY: &str = "Notebook";
pub const MEMORY_ENTRY: &str = "Memory";
pub const MARK_DEFAULT: &str = "Mark as default";
pub const REMOVE_BOT: &str = "Remove bot…";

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

/// The heads a face may have, with their titles, in the order of `flottille_core::bot::FACE_HEADS`.
pub const FACE_HEAD_TITLES: [&str; 10] = [
    "Squircle", "Dome", "Pill", "Circle", "Hexagon", "TV", "Bean", "Egg", "Eared", "Cloud",
];

/// The face drawn in a bot's row of the sidebar.
pub fn row_face_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-row-face-{id}").into())
}
/// The face drawn on a bot's page header.
pub fn page_face_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-page-face-{id}").into())
}

/// What a bot's face says: awake at rest (a bot is always on, its face lives), thinking in a
/// turn, asking while a question of its waits for the user, offline; loading while its state is
/// not read. Its compaction is not seen. No state of a bot says asleep.
pub fn face_expression(state: &str, waiting: bool) -> Expression {
    match state {
        "offline" => Expression::Offline,
        _ if waiting => Expression::Asking,
        "working" => Expression::Thinking,
        "at_rest" => Expression::Awake,
        _ => Expression::Loading,
    }
}

/// The head named `name`, a squircle for a name it does not know.
fn face_head(name: &str) -> Head {
    Head::ALL
        .into_iter()
        .find(|head| head.name() == name)
        .unwrap_or(Head::Squircle)
}

/// The bot's face, when its look is one: `id` its element. Still, with its events, wherever it
/// is (`docs/bots.md`, "Its face"); a view of its own, so that what it moves redraws it alone
/// where GPUI can ([`Face::view`]).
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
    } = &bot.look
    else {
        return None;
    };
    let face = Face::new(
        id,
        face_head(head),
        shade(colour),
        face_expression(&bot.state, waiting),
    )
    .size(size)
    .mouth(*mouth)
    .view(window, cx);
    Some(face)
}

/// The face's size for an avatar of `size` px: the slot's own (14, 16, 22, 40), else the next
/// one up.
fn face_size(size: f32) -> FaceSize {
    if size <= 14. {
        FaceSize::Mini
    } else if size <= 16. {
        FaceSize::Tiny
    } else if size <= 22. {
        FaceSize::Small
    } else if size <= 40. {
        FaceSize::Medium
    } else {
        FaceSize::Large
    }
}

/// The face of the bot `id` where its avatar is drawn (a bell's group, a session's row).
pub fn avatar_face_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-face-{id}").into())
}

pub fn section_id() -> ElementId {
    "bots-section".into()
}
pub fn bots_header_id() -> ElementId {
    "bots-header".into()
}
pub fn bot_row_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-row-{id}").into())
}
pub fn new_bot_id() -> ElementId {
    "new-bot".into()
}
/// The count of a bot's questions waiting, on its row.
pub fn bot_questions_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-{id}-questions").into())
}

pub fn bot_state_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-state-{id}").into())
}
pub fn bot_menu_id() -> ElementId {
    "bot-menu".into()
}
pub fn bot_settings_entry_id() -> ElementId {
    "bot-menu-settings".into()
}
pub fn bot_notebook_entry_id() -> ElementId {
    "bot-menu-notebook".into()
}
pub fn bot_memory_entry_id() -> ElementId {
    "bot-menu-memory".into()
}
pub fn bot_default_entry_id() -> ElementId {
    "bot-menu-default".into()
}
pub fn bot_remove_entry_id() -> ElementId {
    "bot-menu-remove".into()
}

/// What an answer of the daemon about bots is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    /// `bot.create`.
    Created,
    /// `bot.set` of this bot.
    Set(String),
    /// `bot.remove` of this bot.
    Removed(String),
    /// `bot.show` of this bot, read for its picture.
    Shown(String),
    /// `bot.show` of this bot on its machine, read to open its settings.
    Settings(String),
    /// `project.list` of the bot's machine, the homes its settings offer; the bot as it was read.
    Homes(Box<Bot>),
    /// `bot.notebook` of this bot on its machine, read to show it.
    Notebook(String),
    /// `bot.tasks` of this bot on its machine, read to show its task history.
    Tasks(String),
    /// `routine.list` of the bot's machine, read for the routines its settings list.
    Routines(String),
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
        BotLook::Face { colour, .. } => shade(colour),
        _ => shade("grey"),
    }
}

/// The bot's avatar, `size` px round: its colour, its icon, its picture, or its face, still, at
/// the avatar's size.
pub fn avatar(
    bot: &Bot,
    size: f32,
    picture: Option<Arc<gpui_kit::Image>>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id = avatar_face_id(&bot.id);
    if let Some(face) = face(bot, id, face_size(size), false, window, cx) {
        return face;
    }
    let p = palette(cx);
    let frame = div()
        .size(px(size))
        .flex_none()
        .rounded_full()
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center();
    match (&bot.look, picture) {
        (BotLook::Picture, Some(picture)) => {
            frame.child(img(picture).size(px(size))).into_any_element()
        }
        (BotLook::Icon(name), _) => {
            let glyph = BOT_ICONS
                .iter()
                .find(|(key, _, _)| key == name)
                .map_or(Icon::Terminal, |(_, _, glyph)| *glyph);
            frame
                .bg(p.line2)
                .child(icon(glyph).size(px(size * 0.62)).text_color(p.text))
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
        BotLook::Icon(name) => chosen.leading(
            BOT_ICONS
                .iter()
                .find(|(key, _, _)| key == name)
                .map_or(Icon::Terminal, |(_, _, glyph)| *glyph),
        ),
        look => chosen.leading(crate::glyphs::BOT).tint(ground(look)),
    }
}

/// The colour of a state's dot.
fn state_colour(state: &str, cx: &App) -> gpui_kit::Hsla {
    let p = palette(cx);
    match state {
        "working" => p.acc,
        "offline" => p.fail,
        _ => p.faint,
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

/// A bot's state: its dot and its word, which cross-fade together when it changes; a bot whose
/// machine is off has the dashed ring.
pub fn state_mark(bot: &Bot, window: &mut Window, cx: &mut App) -> impl IntoElement {
    let word = SharedString::from(bot.state_word());
    let fade = changed(&bot_state_id(&bot.id), &word, window, cx);
    div()
        .id(bot_state_id(&bot.id))
        .flex()
        .items_center()
        .gap(space::XS)
        .opacity(fade)
        .aria_label(word.clone())
        .child(match bot.off() {
            true => off_mark(palette(cx).faint).into_any_element(),
            false => div()
                .size(px(6.))
                .rounded_full()
                .bg(state_colour(&bot.state, cx))
                .into_any_element(),
        })
        .child(
            div()
                .text_size(px(11.5))
                .text_color(palette(cx).faint)
                .child(word),
        )
        .test_support()
}

/// How many of a bot's questions wait, on its row: it unfolds and fades in with the first, the
/// number cross-fades as it changes, and it folds away still saying the last number when none
/// waits, its space after it going with it. Built on every frame, as the Routines group's counts.
fn questions_mark(id: &str, waiting: usize, cx: &App) -> impl IntoElement {
    let ink = palette(cx).acc;
    let (fade, change, count) = (
        ElementId::Name(format!("bot-{id}-questions-fade").into()),
        ElementId::Name(format!("bot-{id}-questions-change").into()),
        bot_questions_id(id),
    );
    presence_of(
        fade,
        (waiting > 0).then(|| SharedString::from(waiting.to_string())),
        move |number| {
            let said = match number.as_ref() {
                "1" => "1 question waiting".to_owned(),
                n => format!("{n} questions waiting"),
            };
            let number = changing(change, number, move |number| {
                div()
                    .id(count)
                    .aria_label(SharedString::from(said))
                    .text_size(px(11.5))
                    .text_color(ink)
                    .child(number)
                    .test_support()
                    .into_any_element()
            });
            div().pr(space::SM).child(number).into_any_element()
        },
    )
}

/// The Bots section, above the projects: its heading folds it as the others do.
pub struct BotsSection {
    shell: WeakEntity<Shell>,
    open: bool,
    bots: Vec<Bot>,
    list: Listing<Bot>,
    selected: Option<String>,
    pictures: HashMap<String, Arc<gpui_kit::Image>>,
    /// How many questions of each bot wait for the user, as the bells say them.
    questions: HashMap<String, usize>,
    /// How many times it was rendered: a scenario counts what its faces cost.
    renders: usize,
}

impl BotsSection {
    pub fn new(shell: WeakEntity<Shell>) -> Self {
        Self {
            shell,
            open: true,
            bots: Vec::new(),
            list: Listing::default(),
            selected: None,
            pictures: HashMap::new(),
            questions: HashMap::new(),
            renders: 0,
        }
    }

    pub fn bots(&self) -> &[Bot] {
        &self.bots
    }

    /// How many times the section was rendered.
    pub fn renders(&self) -> usize {
        self.renders
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn set(
        &mut self,
        bots: Vec<Bot>,
        selected: Option<String>,
        pictures: HashMap<String, Arc<gpui_kit::Image>>,
        cx: &mut Context<Self>,
    ) {
        if self.bots != bots || self.selected != selected || self.pictures.len() != pictures.len() {
            self.bots = bots;
            self.selected = selected;
            self.pictures = pictures;
            cx.notify();
        }
    }

    /// How many questions of the bot `id` wait for the user.
    pub fn waiting(&self, id: &str) -> usize {
        self.questions.get(id).copied().unwrap_or(0)
    }

    /// How many questions of each bot wait for the user.
    pub fn set_questions(&mut self, questions: HashMap<String, usize>, cx: &mut Context<Self>) {
        if self.questions != questions {
            self.questions = questions;
            cx.notify();
        }
    }

    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        self.open = !self.open;
        cx.notify();
    }
}

impl Render for BotsSection {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        let now = cx.background_executor().now();
        let reduce = cx.reduce_motion();
        self.list.sync(
            self.bots.iter().map(|bot| (bot.id.clone(), bot.clone())),
            now,
            reduce,
        );
        let mut rows: Vec<AnyElement> = Vec::new();
        for row in self.list.rows() {
            let bot = row.value.clone();
            let picture = self.pictures.get(&bot.id).cloned();
            let opens = self.shell.clone();
            let id = bot.id.clone();
            let waiting = self.questions.get(&bot.id).copied().unwrap_or(0);
            let mark = div()
                .flex()
                .items_center()
                .child(questions_mark(&bot.id, waiting, cx))
                .child(state_mark(&bot, window, cx))
                .into_any_element();
            // A face is drawn at its main size in a row, still: it only blinks, glances and
            // changes.
            let leading = face(
                &bot,
                row_face_id(&bot.id),
                FaceSize::Small,
                waiting > 0,
                window,
                cx,
            )
            .unwrap_or_else(|| avatar(&bot, 16., picture, window, cx));
            let line = TreeRow::new(bot_row_id(&bot.id), SharedString::from(bot.name.clone()))
                .leading(leading)
                .trailing(mark)
                .selected(self.selected.as_deref() == Some(bot.id.as_str()))
                .on_click(move |_, window, cx| {
                    opens
                        .update(cx, |shell, cx| shell.open_bot(&id, window, cx))
                        .ok();
                });
            rows.push(
                Item::new(
                    ElementId::Name(format!("bot-item-{}", row.key).into()),
                    row.placement,
                    line,
                )
                .into_any_element(),
            );
        }
        let makes = self.shell.clone();
        let new_bot = TreeRow::new(new_bot_id(), NEW_BOT)
            .leading(icon(Icon::Plus).size(px(14.)).text_color(palette(cx).faint))
            .faint(true)
            .on_click(move |_, window, cx| {
                makes.update(cx, |shell, cx| shell.new_bot(window, cx)).ok();
            });
        let body = div().flex().flex_col().children(rows).child(new_bot);
        let header = TreeRow::new(bots_header_id(), "Bots")
            .top()
            .foldable(true)
            .expanded(self.open)
            .on_click(cx.listener(|this, _, _, cx| this.toggle(cx)));
        div()
            .id(section_id())
            .flex()
            .flex_col()
            .pb(space::SM)
            .child(header)
            .child(presence("bots-body", self.open, body))
            .test_support()
    }
}

/// A look being chosen: a colour of the swatches, an icon (0: none), a face's head (0: none) in
/// the colour chosen, with a mouth or not, or a picture, which wins.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LookChoice {
    pub colour: usize,
    pub icon: usize,
    pub face: usize,
    /// The last head shown (0: none yet), drawn while the preview folds away once none is.
    pub shown_face: usize,
    /// The face has a mouth.
    pub mouth: bool,
    /// The picture chosen, in base64, and the name of its file.
    pub picture: Option<(String, String)>,
    /// The look holds a picture already (another bot's settings): kept unless another is chosen.
    pub has_picture: bool,
}

impl LookChoice {
    fn new() -> Self {
        Self {
            colour: 6,
            ..Self::default()
        }
    }

    /// The choice that says `look`.
    fn of(look: &BotLook) -> Self {
        match look {
            BotLook::Colour(colour) => Self {
                colour: COLOURS
                    .iter()
                    .position(|(_, _, hex)| format!("#{hex:06x}") == colour.to_lowercase())
                    .unwrap_or(6),
                ..Self::new()
            },
            BotLook::Icon(name) => Self {
                icon: BOT_ICONS
                    .iter()
                    .position(|(key, _, _)| key == name)
                    .map_or(0, |at| at + 1),
                ..Self::new()
            },
            BotLook::Picture => Self {
                has_picture: true,
                ..Self::new()
            },
            BotLook::Face {
                head,
                colour,
                mouth,
            } => Self {
                mouth: *mouth,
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
            },
        }
    }

    /// The look and the picture `bot.create` and `bot.set` take.
    fn params(&self) -> (Value, Option<String>) {
        match (&self.picture, self.face, self.icon) {
            (Some((data, _)), _, _) => (json!({"picture": true}), Some(data.clone())),
            (None, 0, 0) => (json!({"colour": colour_hex(self.colour)}), None),
            (None, 0, at) => (json!({"icon": BOT_ICONS[at - 1].0}), None),
            (None, at, _) => (
                {
                    let mut face = json!({
                        "head": flottille_core::bot::FACE_HEADS[at - 1],
                        "colour": COLOURS[self.colour.min(COLOURS.len() - 1)].0,
                    });
                    // Written only when it has one, as the store keeps it.
                    if self.mouth {
                        face["mouth"] = true.into();
                    }
                    json!({ "face": face })
                },
                None,
            ),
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
            base64::engine::general_purpose::STANDARD.encode(small),
            name,
        ));
        // A picture wins over a face: the picker says none.
        self.face = 0;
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

/// The look's fields: the colours as swatches, the icon as a select (None first), and a picture
/// of the user's, which wins over both while it is chosen.
fn look_fields<T: Looks>(
    scope: &str,
    choice: &LookChoice,
    window: &mut Window,
    cx: &mut Context<T>,
) -> AnyElement {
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
                    // A face keeps its head, in the colour chosen.
                    let look = this.look();
                    look.colour = at;
                    look.icon = 0;
                    look.picture = None;
                    look.has_picture = false;
                    cx.notify();
                })
                .ok();
        });
    let icons_of = cx.entity().downgrade();
    let icons = Select::new(
        format!("{scope}-icon"),
        std::iter::once(SelectOption::new("none", "None: its colour")).chain(
            BOT_ICONS
                .iter()
                .map(|(key, title, _)| SelectOption::new(*key, *title)),
        ),
        choice.icon,
    )
    .on_choose(move |at, _, cx| {
        icons_of
            .update(cx, |this, cx| {
                let look = this.look();
                look.icon = at;
                look.face = 0;
                look.picture = None;
                look.has_picture = false;
                cx.notify();
            })
            .ok();
    });
    let faces_of = cx.entity().downgrade();
    let faces = Select::new(
        format!("{scope}-face"),
        std::iter::once(SelectOption::new("none", "None")).chain(
            flottille_core::bot::FACE_HEADS
                .iter()
                .zip(FACE_HEAD_TITLES)
                .map(|(key, title)| SelectOption::new(*key, title)),
        ),
        choice.face,
    )
    .on_choose(move |at, _, cx| {
        faces_of
            .update(cx, |this, cx| {
                let look = this.look();
                look.face = at;
                if at > 0 {
                    look.shown_face = at;
                    look.icon = 0;
                    look.picture = None;
                    look.has_picture = false;
                }
                cx.notify();
            })
            .ok();
    });
    // The face chosen, as it will be: it unfolds and fades in when a head is chosen, folds away
    // when none is; a new head morphs, a new colour eases in.
    let chosen_face = (choice.face > 0 && choice.picture.is_none()).then(|| {
        SharedString::from(format!(
            "{}:{}",
            choice.face - 1,
            COLOURS[choice.colour.min(COLOURS.len() - 1)].0
        ))
    });
    // The face as it will be, a view of its own made here, placed by the presence below. Still,
    // with its events: a dialog is drawn in a layer, which GPUI never draws again around a view
    // from its last frame, so an alive face would build the whole dialog on every frame.
    let preview = (choice.shown_face > 0).then(|| {
        Face::new(
            SharedString::from(format!("{scope}-face-preview")),
            Head::ALL[choice.shown_face - 1],
            shade(COLOURS[choice.colour.min(COLOURS.len() - 1)].0),
            Expression::Thinking,
        )
        .size(FaceSize::Medium)
        .mouth(choice.mouth)
        .entity(window, cx)
    });
    // The mouth, beside the head: it unfolds with a face and folds away with it. Turned on or
    // off, the preview's mouth grows in or out.
    let mouths_of = cx.entity().downgrade();
    let mouth_switch =
        Switch::new(format!("{scope}-mouth"), choice.mouth, "Mouth").on_click(move |_, _, cx| {
            mouths_of
                .update(cx, |this, cx| {
                    let look = this.look();
                    look.mouth = !look.mouth;
                    cx.notify();
                })
                .ok();
        });
    let mouth_shown = (choice.face > 0 && choice.picture.is_none())
        .then(|| SharedString::from(format!("{scope}-mouth-shown")));
    let face = div()
        .flex()
        .items_center()
        .gap(space::SM)
        .child(faces)
        .child(gpui_design_system::presence_of(
            SharedString::from(format!("{scope}-mouth-field")),
            mouth_shown,
            move |_| mouth_switch.into_any_element(),
        ))
        .child(gpui_design_system::presence_of(
            SharedString::from(format!("{scope}-face-shown")),
            chosen_face,
            move |_| {
                preview.map_or_else(|| div().into_any_element(), |view| view.into_any_element())
            },
        ));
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
            Button::secondary(format!("{scope}-picture"), "Choose a picture…")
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
    stack(space::MD)
        .child(Field::new(
            format!("{scope}-colour-field"),
            "Colour",
            colours,
        ))
        .child(Field::new(format!("{scope}-face-field"), "Face", face))
        .child(Field::new(format!("{scope}-icon-field"), "Icon", icons))
        .child(Field::new(
            format!("{scope}-picture-field"),
            "Picture",
            picture,
        ))
        .into_any_element()
}

/// The dialog that makes a bot: a name, a look and its role, an empty field with its placeholder,
/// and the machine it runs on when there is more than one. The rest has defaults, changed in its
/// settings.
pub struct NewBot {
    shell: WeakEntity<Shell>,
    open: bool,
    name: Entity<InputState>,
    role: Entity<TextareaState>,
    look: LookChoice,
    /// The machine chosen, by its name; `None` for this one.
    machine: Option<String>,
    error: Option<SharedString>,
    asking: bool,
    _subscription: Subscription,
}

impl Looks for NewBot {
    fn look(&mut self) -> &mut LookChoice {
        &mut self.look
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
        let subscription = cx.subscribe_in(&name, window, |this, _, event, _, cx| {
            if let InputEvent::PressEnter { .. } = event {
                this.create(cx);
            }
        });
        Self {
            shell,
            open: false,
            name,
            role,
            look: LookChoice::new(),
            machine: None,
            error: None,
            asking: false,
            _subscription: subscription,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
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
        self.machine = Some(name.to_owned());
        cx.notify();
    }

    /// Takes the picture at `path` for the look: what the picker does with the file chosen.
    pub fn take_picture(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        self.picked(path.to_owned(), cx);
    }

    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open = true;
        self.error = None;
        self.asking = false;
        self.look = LookChoice::new();
        self.machine = None;
        self.name
            .update(cx, |field, cx| field.set_value("", window, cx));
        self.role
            .update(cx, |field, cx| field.set_value("", window, cx));
        let focus = self.name.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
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
        let mut params = json!({"name": name, "look": look, "role": role});
        if let Some(picture) = picture {
            params["picture"] = picture.into();
        }
        Ok(params)
    }

    pub fn create(&mut self, cx: &mut Context<Self>) {
        if !self.open || self.asking {
            return;
        }
        match self.params(cx) {
            Err(why) => {
                self.error = Some(why.into());
                cx.notify();
            }
            Ok(params) => {
                self.asking = true;
                let shell = self.shell.clone();
                let machine = self.machine.clone();
                cx.defer(move |cx| {
                    shell
                        .update(cx, |shell, cx| {
                            shell.ask_bot("bot.create", params, Then::Created, machine, cx)
                        })
                        .ok();
                });
                cx.notify();
            }
        }
    }

    /// The daemon answered `bot.create`.
    pub fn answered(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        self.asking = false;
        match refused {
            Some(why) => self.error = Some(why.into()),
            None => self.open = false,
        }
        cx.notify();
    }
}

impl Render for NewBot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let look = look_fields("new-bot", &self.look.clone(), window, cx);
        let machines = self.machines(cx);
        let chosen = machines
            .iter()
            .position(|(name, _)| *name == self.machine)
            .unwrap_or(0);
        let chooses = cx.entity().downgrade();
        let names: Vec<Option<String>> = machines.iter().map(|(name, _)| name.clone()).collect();
        let machine = (machines.len() > 1).then(|| {
            Field::new(
                "new-bot-machine-field",
                "Machine",
                Select::new(
                    "new-bot-machine",
                    machines.iter().map(|(name, title)| {
                        SelectOption::new(name.clone().unwrap_or_default(), title.clone())
                    }),
                    chosen,
                )
                .on_choose(move |at, _, cx| {
                    let name = names.get(at).cloned().flatten();
                    chooses
                        .update(cx, |this, cx| {
                            this.machine = name;
                            cx.notify();
                        })
                        .ok();
                }),
            )
        });
        crate::dialogs::modal("new-bot-dialog", NEW_BOT, self.open, cx)
            .sentence(
                "Someone you talk to, always on, who works in your first project until you change \
                 it.",
            )
            .takes_focus()
            .on_close(move |_, cx| {
                this.update(cx, |this, cx| this.close(cx)).ok();
            })
            .child(
                stack(space::LG)
                    .child(Field::new(
                        "new-bot-name-field",
                        "Name",
                        boxed_short("new-bot-name", Input::new(&self.name), cx),
                    ))
                    .child(look)
                    .child(Field::new(
                        "new-bot-role-field",
                        "Role",
                        boxed("new-bot-role", self.role.clone(), cx),
                    ))
                    .children(machine)
                    .child(problem_line(
                        "new-bot-error",
                        self.error.clone(),
                        space::SM,
                        cx,
                    )),
            )
            .action(
                Button::primary("new-bot-create", "Create")
                    .disabled(self.asking)
                    .on_click(cx.listener(|this, _, _, cx| this.create(cx))),
            )
    }
}

/// A bot's settings, from its page's "⋯": its name, role, mode, models, home project and look, and
/// the machine it runs on; Mark as default and Remove bot… are the menu's own entries. Filled from
/// `bot.show` on the bot's machine, and only what changed is sent.
pub struct BotSettings {
    shell: WeakEntity<Shell>,
    /// The bot as its machine said it when the dialog opened.
    bot: Option<Bot>,
    projects: Vec<String>,
    name: Entity<InputState>,
    role: Entity<TextareaState>,
    sessions_model: Entity<InputState>,
    helpers_model: Entity<InputState>,
    mode: usize,
    home: usize,
    /// The days after which a task that has not moved wakes the bot.
    stale_days: u32,
    /// "All projects" is ticked: the scope follows the projects as they are registered.
    scope_all: bool,
    /// The projects ticked in the list, the home aside: it is always in the scope.
    scope: Vec<String>,
    /// The projects the scope's list offers: those of the bot's machine, those of every machine
    /// the window shows, and those its scope names (machines are one).
    scope_projects: Vec<String>,
    look: LookChoice,
    error: Option<SharedString>,
    asking: bool,
    /// The removal's confirmation is open.
    removing: bool,
    /// The routines it owns, read from its machine once the dialog opened.
    routines: Vec<crate::routines::Routine>,
    routine_rows: Listing<()>,
}

/// The days a task may go without movement, as the select offers them.
const STALE_DAYS: std::ops::RangeInclusive<u32> = 1..=flottille_core::bot::STALE_DAYS_MAX;

/// A count of days as the select says it.
fn days_said(days: u32) -> String {
    match days {
        1 => "1 day".to_owned(),
        days => format!("{days} days"),
    }
}

/// The modes, as the select offers them.
const MODES: [(&str, &str); 3] = [("ask", "Ask"), ("auto", "Auto"), ("full", "Full")];

impl Looks for BotSettings {
    fn look(&mut self) -> &mut LookChoice {
        &mut self.look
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
        Self {
            shell,
            bot: None,
            projects: Vec::new(),
            name: line_field("for example Ada", window, cx),
            role,
            sessions_model: line_field("the provider's default", window, cx),
            helpers_model: line_field("the provider's default", window, cx),
            mode: 1,
            home: 0,
            stale_days: flottille_core::bot::STALE_DAYS,
            scope_all: false,
            scope: Vec::new(),
            scope_projects: Vec::new(),
            look: LookChoice::new(),
            error: None,
            asking: false,
            removing: false,
            routines: Vec::new(),
            routine_rows: Listing::default(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.bot.is_some() && !self.removing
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

    /// The home project as chosen in the dialog.
    fn chosen_home(&self) -> Option<&String> {
        self.projects.get(self.home)
    }

    /// The scope as the dialog says it: `None` for all projects, else the projects ticked, the
    /// home first.
    pub fn chosen_scope(&self) -> Option<Vec<String>> {
        if self.scope_all {
            return None;
        }
        let home = self.chosen_home();
        let mut scope: Vec<String> = home.cloned().into_iter().collect();
        scope.extend(
            self.scope_projects
                .iter()
                .filter(|project| Some(*project) != home && self.scope.contains(project))
                .cloned(),
        );
        Some(scope)
    }

    /// Offers `projects` in the scope's list too, each once: those of the other machines.
    pub fn offer_in_scope(&mut self, projects: Vec<String>) {
        for project in projects {
            if !self.scope_projects.contains(&project) {
                self.scope_projects.push(project);
            }
        }
    }

    fn tick_all(&mut self, all: bool, cx: &mut Context<Self>) {
        self.scope_all = all;
        cx.notify();
    }

    fn tick(&mut self, project: &str, ticked: bool, cx: &mut Context<Self>) {
        self.scope.retain(|named| named != project);
        if ticked {
            self.scope.push(project.to_owned());
        }
        cx.notify();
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

    /// The projects offered as its home: those of the bot's machine.
    pub fn homes(&self) -> &[String] {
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
        let models = (bot.sessions_model.clone(), bot.helpers_model.clone());
        self.sessions_model.update(cx, |field, cx| {
            field.set_value(models.0.unwrap_or_default(), window, cx)
        });
        self.helpers_model.update(cx, |field, cx| {
            field.set_value(models.1.unwrap_or_default(), window, cx)
        });
        self.mode = MODES
            .iter()
            .position(|(key, _)| *key == bot.mode)
            .unwrap_or(1);
        let mut projects = projects;
        if !projects.contains(&bot.home) {
            projects.insert(0, bot.home.clone());
        }
        self.home = projects
            .iter()
            .position(|name| *name == bot.home)
            .unwrap_or(0);
        self.look = LookChoice::of(&bot.look);
        self.stale_days = bot.stale_days;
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
        self.asking = false;
        self.removing = false;
        cx.notify();
    }

    /// Opens the confirmation of removing `bot`.
    pub fn open_removal(&mut self, bot: Bot, cx: &mut Context<Self>) {
        self.bot = Some(bot);
        self.error = None;
        self.removing = true;
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.bot = None;
        self.removing = false;
        cx.notify();
    }

    /// What `bot.set` is asked: what differs from what the bot had, nothing else, so that its
    /// process is let go only for a new role or home.
    fn changes(&self, bot: &Bot, cx: &App) -> serde_json::Map<String, Value> {
        let text = |field: &Entity<InputState>| {
            Some(field.read(cx).value().trim().to_owned()).filter(|text| !text.is_empty())
        };
        let mut changes = serde_json::Map::new();
        let name = self.name.read(cx).value().trim().to_owned();
        if name != bot.name {
            changes.insert("name".into(), name.into());
        }
        let role = self.role.read(cx).value().to_string();
        if role != bot.role {
            changes.insert("role".into(), role.into());
        }
        if MODES[self.mode].0 != bot.mode {
            changes.insert("mode".into(), MODES[self.mode].0.into());
        }
        let models = (text(&self.sessions_model), text(&self.helpers_model));
        if models != (bot.sessions_model.clone(), bot.helpers_model.clone()) {
            changes.insert(
                "models".into(),
                json!({"sessions": models.0, "helpers": models.1}),
            );
        }
        if self.stale_days != bot.stale_days {
            changes.insert("stale_days".into(), self.stale_days.into());
        }
        if let Some(home) = self.projects.get(self.home)
            && *home != bot.home
        {
            changes.insert("home".into(), home.clone().into());
        }
        // The scope, as a set: the order of its projects changes nothing.
        let scope = self.chosen_scope();
        let had = match &bot.scope {
            None => None,
            Some(projects) => {
                let mut had = projects.clone();
                if let Some(home) = self.chosen_home()
                    && !had.contains(home)
                {
                    had.push(home.clone());
                }
                had.sort();
                Some(had)
            }
        };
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
        if !self.look.has_picture {
            let (look, picture) = self.look.params();
            if LookChoice::of(&bot.look).params().0 != look || picture.is_some() {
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
        if self.asking {
            return;
        }
        let changes = self.changes(&bot, cx);
        if changes.is_empty() {
            self.close(cx);
            return;
        }
        let mut params = Value::Object(changes);
        params["bot"] = bot.id.clone().into();
        self.asking = true;
        let shell = self.shell.clone();
        let machine = bot.machine.clone();
        cx.defer(move |cx| {
            shell
                .update(cx, |shell, cx| {
                    shell.ask_bot("bot.set", params, Then::Set(bot.id.clone()), machine, cx)
                })
                .ok();
        });
        cx.notify();
    }

    fn remove(&mut self, cx: &mut Context<Self>) {
        let Some(bot) = self.bot.clone() else { return };
        self.asking = true;
        let shell = self.shell.clone();
        cx.defer(move |cx| {
            shell
                .update(cx, |shell, cx| {
                    shell.ask_bot(
                        "bot.remove",
                        json!({"bot": bot.id}),
                        Then::Removed(bot.id.clone()),
                        bot.machine.clone(),
                        cx,
                    )
                })
                .ok();
        });
        cx.notify();
    }

    /// The daemon answered a set or a removal.
    pub fn answered(&mut self, refused: Option<String>, cx: &mut Context<Self>) {
        self.asking = false;
        match refused {
            Some(why) => self.error = Some(why.into()),
            None => {
                self.bot = None;
                self.removing = false;
            }
        }
        cx.notify();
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
            .aria_label(SharedString::from(last.clone()))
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
        .aria_label(NO_ROUTINES)
        .child(NO_ROUTINES)
        .test_support();
    Field::new(
        "bot-settings-routines-field",
        "Routines",
        div()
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
            )),
    )
    .into_any_element()
}

/// What a bot's settings say while it owns no routine.
pub const NO_ROUTINES: &str =
    "None yet: ask the bot for one, and each run's result comes back to it.";

/// The scope's control: "All projects", and under it, unfolding when it is unticked, a box per
/// project, the home's ticked and held, its tooltip saying why.
fn scope_field(
    this: &BotSettings,
    window: &mut Window,
    cx: &mut Context<BotSettings>,
) -> AnyElement {
    let all_of = cx.entity().downgrade();
    let all = Checkbox::new(
        "bot-settings-scope-all",
        if this.scope_all {
            CheckState::Checked
        } else {
            CheckState::Empty
        },
        ALL_PROJECTS,
    )
    .labelled()
    .on_change(move |state, _, cx| {
        all_of
            .update(cx, |this, cx| {
                this.tick_all(state == CheckState::Checked, cx)
            })
            .ok();
    });
    let home = this.chosen_home().cloned();
    let mut list = div().flex().flex_col().gap(space::SM);
    for project in &this.scope_projects {
        let is_home = home.as_ref() == Some(project);
        let ticked = is_home || this.scope.contains(project);
        let id = format!("bot-settings-scope-{project}");
        // The home's box is held, its ink faded; another chosen as home fades in and out alike.
        let held = fade(
            ElementId::Name(format!("{id}-held").into()),
            is_home,
            gpui_design_system::motion::HOVER,
            window,
            cx,
        );
        let mut checkbox = Checkbox::new(
            ElementId::Name(id.clone().into()),
            if ticked {
                CheckState::Checked
            } else {
                CheckState::Empty
            },
            project.clone(),
        )
        .labelled();
        if !is_home {
            let ticks = cx.entity().downgrade();
            let named = project.clone();
            checkbox = checkbox.on_change(move |state, _, cx| {
                ticks
                    .update(cx, |this, cx| {
                        this.tick(&named, state == CheckState::Checked, cx)
                    })
                    .ok();
            });
        }
        let row = div()
            .id(ElementId::Name(format!("{id}-row").into()))
            .opacity(1.0 - 0.45 * held)
            .child(checkbox);
        list = list.child(match is_home {
            true => tipped(row, HOME_IN_SCOPE, 20., window, cx).into_any_element(),
            false => row.test_support().into_any_element(),
        });
    }
    Field::new(
        "bot-settings-scope-field",
        "Scope",
        div()
            .flex()
            .flex_col()
            .child(all)
            .child(presence("bot-settings-scope-list", !this.scope_all, list).space(space::SM)),
    )
    .into_any_element()
}

impl Render for BotSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self
            .bot
            .as_ref()
            .map(|bot| bot.name.clone())
            .unwrap_or_default();
        let machine = SharedString::from(
            self.bot
                .as_ref()
                .and_then(|bot| bot.machine.clone())
                .unwrap_or_else(|| "This machine".to_owned()),
        );
        let closes = cx.entity().downgrade();
        let look = look_fields("bot-settings", &self.look.clone(), window, cx);
        let modes_of = cx.entity().downgrade();
        let modes = Select::new(
            "bot-settings-mode",
            MODES
                .iter()
                .map(|(key, title)| SelectOption::new(*key, *title)),
            self.mode,
        )
        .on_choose(move |at, _, cx| {
            modes_of
                .update(cx, |this, cx| {
                    this.mode = at;
                    cx.notify();
                })
                .ok();
        });
        let days_of = cx.entity().downgrade();
        let days = Select::new(
            "bot-settings-stale-days",
            STALE_DAYS.map(|days| SelectOption::new(days.to_string(), days_said(days))),
            STALE_DAYS
                .clone()
                .position(|days| days == self.stale_days)
                .or_else(|| {
                    STALE_DAYS
                        .clone()
                        .position(|days| days == flottille_core::bot::STALE_DAYS)
                })
                .unwrap_or_default(),
        )
        .on_choose(move |at, _, cx| {
            days_of
                .update(cx, |this, cx| {
                    this.stale_days = STALE_DAYS.start() + at as u32;
                    cx.notify();
                })
                .ok();
        });
        let homes_of = cx.entity().downgrade();
        let homes = Select::new(
            "bot-settings-home",
            self.projects
                .iter()
                .map(|name| SelectOption::new(name.clone(), name.clone())),
            self.home,
        )
        .on_choose(move |at, _, cx| {
            homes_of
                .update(cx, |this, cx| {
                    this.home = at;
                    cx.notify();
                })
                .ok();
        });
        let scope = scope_field(self, window, cx);
        let routines = routines_field(self, cx);
        let p = palette(cx);
        let settings = crate::dialogs::modal(
            "bot-settings",
            format!("{name}'s settings"),
            self.bot.is_some() && !self.removing,
            cx,
        )
        .takes_focus()
        .on_close(move |_, cx| {
            closes.update(cx, |this, cx| this.close(cx)).ok();
        })
        .child(
            stack(space::LG)
                .child(Field::new(
                    "bot-settings-name-field",
                    "Name",
                    boxed_short("bot-settings-name", Input::new(&self.name), cx),
                ))
                .child(Field::new(
                    "bot-settings-role-field",
                    "Role",
                    boxed("bot-settings-role", self.role.clone(), cx),
                ))
                .child(Field::new("bot-settings-mode-field", "Mode", modes))
                .child(Field::new(
                    "bot-settings-sessions-field",
                    "Model of its sessions",
                    boxed_short(
                        "bot-settings-sessions",
                        Input::new(&self.sessions_model),
                        cx,
                    ),
                ))
                .child(Field::new(
                    "bot-settings-helpers-field",
                    "Model of its helpers",
                    boxed_short("bot-settings-helpers", Input::new(&self.helpers_model), cx),
                ))
                .child(Field::new("bot-settings-home-field", "Home project", homes))
                .child(Field::new(
                    "bot-settings-stale-days-field",
                    "A task counts as not moving after",
                    days,
                ))
                .child(scope)
                .child(routines)
                .child(look)
                .child(Field::new(
                    "bot-settings-machine-field",
                    "Machine",
                    div()
                        .id("bot-settings-machine")
                        .text_size(px(13.))
                        .text_color(p.mute)
                        .aria_label(machine.clone())
                        .child(machine)
                        .test_support(),
                ))
                .child(problem_line(
                    "bot-settings-error",
                    self.error.clone().filter(|_| !self.removing),
                    space::SM,
                    cx,
                )),
        )
        .action(
            Button::primary("bot-settings-save", "Save")
                .disabled(self.asking)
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
                .aria_label(text.clone())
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
            Some((_, _, tab)) => modal.child(
                div()
                    .id("bot-memory-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(tab.clone()),
            ),
            None => modal,
        }
    }
}

/// The ⋯ menu of a bot's page: its settings, its notebook (read only), its task history, its
/// memory, Mark as default, Remove bot…; no Stop, no Start.
pub fn page_menu(
    shell: WeakEntity<Shell>,
    bot: &str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Menu> {
    let _ = window;
    let (settings, notebook, tasks, memory, default, remove) = (
        shell.clone(),
        shell.clone(),
        shell.clone(),
        shell.clone(),
        shell.clone(),
        shell,
    );
    let (a, n, t, m, b, c) = (
        bot.to_owned(),
        bot.to_owned(),
        bot.to_owned(),
        bot.to_owned(),
        bot.to_owned(),
        bot.to_owned(),
    );
    cx.new(|cx| {
        Menu::new(bot_menu_id(), "Bot actions", cx)
            .entry(
                bot_settings_entry_id(),
                SETTINGS_ENTRY,
                Some(Icon::Settings),
                move |window, cx| {
                    settings
                        .update(cx, |shell, cx| shell.open_bot_settings(&a, window, cx))
                        .ok();
                },
            )
            .entry(
                bot_notebook_entry_id(),
                NOTEBOOK_ENTRY,
                Some(Icon::File),
                move |_, cx| {
                    notebook
                        .update(cx, |shell, cx| shell.open_bot_notebook(&n, cx))
                        .ok();
                },
            )
            .entry(
                crate::bot_tasks::history_entry_id(),
                crate::bot_tasks::HISTORY_ENTRY,
                Some(Icon::Clock),
                move |_, cx| {
                    tasks
                        .update(cx, |shell, cx| shell.open_bot_tasks(&t, cx))
                        .ok();
                },
            )
            .entry(
                bot_memory_entry_id(),
                MEMORY_ENTRY,
                Some(Icon::Text),
                move |_, cx| {
                    memory
                        .update(cx, |shell, cx| shell.open_bot_memory(&m, cx))
                        .ok();
                },
            )
            .entry(
                bot_default_entry_id(),
                MARK_DEFAULT,
                Some(Icon::Check),
                move |_, cx| {
                    default
                        .update(cx, |shell, cx| shell.mark_default_bot(&b, cx))
                        .ok();
                },
            )
            .entry(
                bot_remove_entry_id(),
                REMOVE_BOT,
                Some(Icon::Trash),
                move |_, cx| {
                    remove
                        .update(cx, |shell, cx| shell.open_bot_removal(&c, cx))
                        .ok();
                },
            )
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

/// A row of the bot's page header: its avatar, its name and its state, nothing more. A face is
/// still there, with its events (blinks, glances, changes), not alive: a face's frames redraw it
/// alone only where GPUI can draw the view around it again from its last frame, and a page with
/// a composer cannot be (its slash menu is a deferred draw, which `gpui-fast` will not splice
/// around), so an alive face would build the whole page on every frame.
pub fn header(
    bot: &Bot,
    picture: Option<Arc<gpui_kit::Image>>,
    waiting: bool,
    menu: Option<Entity<Menu>>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let name = SharedString::from(bot.name.clone());
    let avatar = face(
        bot,
        page_face_id(&bot.id),
        FaceSize::Small,
        waiting,
        window,
        cx,
    )
    .unwrap_or_else(|| avatar(bot, 22., picture, window, cx));
    let fade = changed(&"bot-title".into(), &name, window, cx);
    div()
        .id("bot-header")
        .flex()
        .items_center()
        .gap(space::SM)
        .min_w_0()
        .flex_1()
        .child(avatar)
        .child(
            div()
                .id("bot-title")
                .text_size(px(14.))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .opacity(fade)
                .aria_label(name.clone())
                .child(name)
                .test_support(),
        )
        .child(state_mark(bot, window, cx))
        .child(div().flex_1())
        .when_some(menu, |d, menu| d.child(menu))
        .test_support()
}
