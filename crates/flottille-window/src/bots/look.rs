//! How a bot looks, chosen in its two dialogs: its preview, a face, an icon or a picture, and its
//! colour.

use std::sync::Arc;

use gpui_design_system::color::mix;
use gpui_design_system::motion::PANEL;
use gpui_design_system::{
    Button, Field, Segmented, Swatch, Swatches, Switch, Toast, Type as _, changed, fade, icon,
    palette, presence, space, tipped,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement as _, Styled, TestSupportExt as _, WeakEntity, Window,
    div, img, px,
};
use serde_json::{Value, json};

use super::BOT_ICONS;
use super::avatar::{colour_hex, face_shade, hex_of, on_colour};
use crate::a11y::Told as _;
use crate::commands::{spaced, stack};
use crate::face::{
    Expression, Eyes, Face, FaceSize, Head, Locked, Look, Mark, PALETTE, Style, Temper, Top,
    hat_of, look_of,
};
use crate::face_maker::{self, Act, Being, Family, Free, Maker};
use crate::machines::{COLOURS, shade};
use crate::model::{Bot, BotLook};
use crate::sentences::say;
use crate::shell::Shell;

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
    pub(super) fn new() -> Self {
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
    pub(super) fn of(look: &BotLook) -> Self {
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
    pub(super) fn of_bot(bot: &Bot) -> Self {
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
    pub(super) fn params(&self) -> (Value, Option<String>) {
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
    pub(super) fn keeps_its_picture(&self) -> bool {
        self.kind == LookKind::Picture && self.picture.is_none() && self.has_picture
    }

    /// Takes the kind `kind`: what the one left held is cleared (a face, an icon and a picture
    /// never stay together), and a face or an icon starts on the first, so that it shows at once.
    pub(super) fn choose_kind(&mut self, kind: LookKind) {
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
pub(super) fn faces_of(shell: &WeakEntity<Shell>, but: Option<&Bot>, cx: &App) -> Vec<Look> {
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

/// Says that a bot made on `machine`, of before it kept a list of models, has the first of those
/// `given` alone.
pub(crate) fn say_models_left_out(
    given: &Value,
    answer: &Value,
    machine: Option<&str>,
    cx: &mut App,
) {
    let bot = &answer["bot"];
    if let Some(machine) = machine
        && given.as_array().is_some_and(|given| given.len() > 1)
        && !bot["models"]["sessions_models"].is_array()
    {
        let name = bot["name"].as_str().unwrap_or_default();
        gpui_design_system::toast(
            Toast::notice(say!("bots.models.not_kept", name = name))
                .detail(say!("bots.models.update", machine = machine)),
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
pub(super) fn sections(sections: impl IntoIterator<Item = AnyElement>, cx: &App) -> gpui_kit::Div {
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
pub(super) fn section(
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
pub(super) fn look_row<T: Looks>(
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
