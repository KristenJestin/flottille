//! The bots in the window (`docs/bots.md`): the sidebar's "Bots" section above the projects, one
//! row per bot with its avatar, its name and its state, and "New bot" at its end; the dialog that
//! makes one; and the settings of a bot, from its page's "⋯": role, mode, models, home project,
//! look, Mark as default and Remove bot…. There is no Stop and no Start: a bot is always on.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_design_system::{
    Button, Field, Icon, Item, Listing, Menu, Select, SelectOption, Swatch, Swatches, TreeRow,
    changed, icon, palette, presence, space,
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
use crate::machines::{COLOURS, shade};
use crate::model::{Bot, BotLook};
use crate::shell::Shell;

/// The placeholder of a new bot's role, which starts empty.
pub const ROLE_PLACEHOLDER: &str = "What this bot may do alone, and what it asks you first";
/// "New bot", at the end of the section.
pub const NEW_BOT: &str = "New bot";
/// The ⋯ menu's entries of a bot's page.
pub const SETTINGS_ENTRY: &str = "Settings…";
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
pub fn bot_state_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-state-{id}").into())
}
pub fn bot_menu_id() -> ElementId {
    "bot-menu".into()
}
pub fn bot_settings_entry_id() -> ElementId {
    "bot-menu-settings".into()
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
}

/// The `#rrggbb` of a colour of the swatches.
pub fn colour_hex(at: usize) -> String {
    format!("#{:06x}", COLOURS[at.min(COLOURS.len() - 1)].2)
}

/// The colour of a bot's look: its own, or grey for an icon or a picture's ground.
fn ground(look: &BotLook) -> gpui_kit::Hsla {
    match look {
        BotLook::Colour(colour) => {
            gpui_design_system::color::parse_hex(colour).unwrap_or_else(|| shade("grey"))
        }
        _ => shade("grey"),
    }
}

/// The bot's avatar, `size` px round: its colour, its icon or its picture.
pub fn avatar(bot: &Bot, size: f32, picture: Option<Arc<gpui_kit::Image>>, cx: &App) -> AnyElement {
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

/// The colour of a state's dot.
fn state_colour(state: &str, cx: &App) -> gpui_kit::Hsla {
    let p = palette(cx);
    match state {
        "working" => p.acc,
        "offline" => p.fail,
        _ => p.faint,
    }
}

/// A bot's state: its dot and its word, which cross-fade together when it changes.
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
        .child(
            div()
                .size(px(6.))
                .rounded_full()
                .bg(state_colour(&bot.state, cx)),
        )
        .child(
            div()
                .text_size(px(11.5))
                .text_color(palette(cx).faint)
                .child(word),
        )
        .test_support()
}

/// The Bots section, above the projects: its heading folds it as the others do.
pub struct BotsSection {
    shell: WeakEntity<Shell>,
    open: bool,
    bots: Vec<Bot>,
    list: Listing<Bot>,
    selected: Option<String>,
    pictures: HashMap<String, Arc<gpui_kit::Image>>,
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
        }
    }

    pub fn bots(&self) -> &[Bot] {
        &self.bots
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

    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        self.open = !self.open;
        cx.notify();
    }
}

impl Render for BotsSection {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
            let mark = state_mark(&bot, window, cx).into_any_element();
            let line = TreeRow::new(bot_row_id(&bot.id), SharedString::from(bot.name.clone()))
                .leading(avatar(&bot, 16., picture, cx))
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

/// The dialog that makes a bot: a name, a look and its role, an empty field with its placeholder.
/// The rest has defaults, changed in its settings.
pub struct NewBot {
    shell: WeakEntity<Shell>,
    open: bool,
    name: Entity<InputState>,
    role: Entity<TextareaState>,
    colour: usize,
    /// The icon of `BOT_ICONS` chosen, after "None" (0).
    icon: usize,
    error: Option<SharedString>,
    asking: bool,
    _subscription: Subscription,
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
            colour: 6,
            icon: 0,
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

    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open = true;
        self.error = None;
        self.asking = false;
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
        let look = match self.icon {
            0 => json!({"colour": colour_hex(self.colour)}),
            at => json!({"icon": BOT_ICONS[at - 1].0}),
        };
        let role = self.role.read(cx).value().to_string();
        Ok(json!({"name": name, "look": look, "role": role}))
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
                cx.defer(move |cx| {
                    shell
                        .update(cx, |shell, cx| {
                            shell.ask_bot("bot.create", params, Then::Created, None, cx)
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let look = look_fields("new-bot", self.colour, self.icon, cx);
        crate::dialogs::modal("new-bot-dialog", NEW_BOT, self.open, cx)
            .sentence("Someone you talk to, always on, who works in your first project until you change it.")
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
                    .child(problem_line("new-bot-error", self.error.clone(), space::SM, cx)),
            )
            .action(
                Button::primary("new-bot-create", "Create")
                    .disabled(self.asking)
                    .on_click(cx.listener(|this, _, _, cx| this.create(cx))),
            )
    }
}

/// Something that holds a look being chosen: a colour of the swatches and an icon (0: none).
pub trait Looks: 'static {
    fn choose_colour(&mut self, at: usize, cx: &mut Context<Self>)
    where
        Self: Sized;
    fn choose_icon(&mut self, at: usize, cx: &mut Context<Self>)
    where
        Self: Sized;
}

impl Looks for NewBot {
    fn choose_colour(&mut self, at: usize, cx: &mut Context<Self>) {
        self.colour = at;
        cx.notify();
    }
    fn choose_icon(&mut self, at: usize, cx: &mut Context<Self>) {
        self.icon = at;
        cx.notify();
    }
}

/// The look's two fields: the colours as swatches, the icon as a select (None first).
fn look_fields<T: Looks>(
    scope: &str,
    colour: usize,
    icon: usize,
    cx: &mut Context<T>,
) -> AnyElement {
    let colours_of = cx.entity().downgrade();
    let colours = COLOURS
        .iter()
        .fold(
            Swatches::new(format!("{scope}-colour"), "The bot's colour"),
            |swatches, (key, title, _)| swatches.swatch(Swatch::new(*key, *title, shade(key))),
        )
        .chosen(colour)
        .on_choose(move |at, _, cx| {
            colours_of
                .update(cx, |this, cx| this.choose_colour(at, cx))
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
        icon,
    )
    .on_choose(move |at, _, cx| {
        icons_of
            .update(cx, |this, cx| this.choose_icon(at, cx))
            .ok();
    });
    stack(space::MD)
        .child(Field::new(
            format!("{scope}-colour-field"),
            "Colour",
            colours,
        ))
        .child(Field::new(format!("{scope}-icon-field"), "Icon", icons))
        .into_any_element()
}

/// A bot's settings, from its page's "⋯": role, mode, models, home project and look; Mark as
/// default and Remove bot… are the menu's own entries.
pub struct BotSettings {
    shell: WeakEntity<Shell>,
    bot: Option<Bot>,
    projects: Vec<String>,
    role: Entity<TextareaState>,
    sessions_model: Entity<InputState>,
    helpers_model: Entity<InputState>,
    mode: usize,
    home: usize,
    colour: usize,
    icon: usize,
    error: Option<SharedString>,
    asking: bool,
    /// The removal's confirmation is open.
    removing: bool,
}

/// The modes, as the select offers them.
const MODES: [(&str, &str); 3] = [("ask", "Ask"), ("auto", "Auto"), ("full", "Full")];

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
            role,
            sessions_model: line_field("the provider's default", window, cx),
            helpers_model: line_field("the provider's default", window, cx),
            mode: 1,
            home: 0,
            colour: 6,
            icon: 0,
            error: None,
            asking: false,
            removing: false,
        }
    }

    pub fn is_open(&self) -> bool {
        self.bot.is_some() && !self.removing
    }

    pub fn is_removing(&self) -> bool {
        self.removing
    }

    pub fn role_field(&self) -> &Entity<TextareaState> {
        &self.role
    }

    /// Opens the settings of `bot`, its fields holding what it has.
    pub fn open(
        &mut self,
        bot: Bot,
        projects: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        self.home = projects
            .iter()
            .position(|name| *name == bot.home)
            .unwrap_or(0);
        (self.colour, self.icon) = match &bot.look {
            BotLook::Colour(colour) => (
                COLOURS
                    .iter()
                    .position(|(_, _, hex)| format!("#{hex:06x}") == colour.to_lowercase())
                    .unwrap_or(6),
                0,
            ),
            BotLook::Icon(name) => (
                6,
                BOT_ICONS
                    .iter()
                    .position(|(key, _, _)| key == name)
                    .map_or(0, |at| at + 1),
            ),
            BotLook::Picture => (6, 0),
        };
        self.projects = projects;
        self.bot = Some(bot);
        self.error = None;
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

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(bot) = self.bot.clone() else { return };
        if self.asking {
            return;
        }
        let text = |field: &Entity<InputState>| {
            Some(field.read(cx).value().trim().to_owned()).filter(|text| !text.is_empty())
        };
        let mut params = json!({
            "bot": bot.id,
            "role": self.role.read(cx).value().to_string(),
            "mode": MODES[self.mode].0,
            "models": {"sessions": text(&self.sessions_model), "helpers": text(&self.helpers_model)},
        });
        if let Some(home) = self.projects.get(self.home) {
            params["home"] = home.clone().into();
        }
        // A picture stays one unless a colour or an icon is chosen over it.
        let look = match self.icon {
            0 => json!({"colour": colour_hex(self.colour)}),
            at => json!({"icon": BOT_ICONS[at - 1].0}),
        };
        if bot.look != BotLook::Picture || look != json!({"colour": colour_hex(6)}) {
            params["look"] = look;
        }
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

impl Looks for BotSettings {
    fn choose_colour(&mut self, at: usize, cx: &mut Context<Self>) {
        self.colour = at;
        cx.notify();
    }
    fn choose_icon(&mut self, at: usize, cx: &mut Context<Self>) {
        self.icon = at;
        cx.notify();
    }
}

impl Render for BotSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self
            .bot
            .as_ref()
            .map(|bot| bot.name.clone())
            .unwrap_or_default();
        let closes = cx.entity().downgrade();
        let look = look_fields("bot-settings", self.colour, self.icon, cx);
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
                .child(look)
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
            "Its conversation and its settings go with it. The sessions it launched stay yours.",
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

/// The ⋯ menu of a bot's page: its settings, Mark as default, Remove bot…; no Stop, no Start.
pub fn page_menu(
    shell: WeakEntity<Shell>,
    bot: &str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Menu> {
    let _ = window;
    let (settings, default, remove) = (shell.clone(), shell.clone(), shell);
    let (a, b, c) = (bot.to_owned(), bot.to_owned(), bot.to_owned());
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

/// A row of the bot's page header: its avatar, its name and its state, nothing more.
pub fn header(
    bot: &Bot,
    picture: Option<Arc<gpui_kit::Image>>,
    menu: Option<Entity<Menu>>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let name = SharedString::from(bot.name.clone());
    let fade = changed(&"bot-title".into(), &name, window, cx);
    div()
        .id("bot-header")
        .flex()
        .items_center()
        .gap(space::SM)
        .min_w_0()
        .flex_1()
        .child(avatar(bot, 22., picture, cx))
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
