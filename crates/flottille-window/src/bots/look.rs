//! How a bot looks, at the top of its form: the bot as it will be and its name, then what makes its
//! face, or its icon or its picture, and its colour.

use std::sync::Arc;

use gpui_design_system::color::mix;
use gpui_design_system::motion::PANEL;
use gpui_design_system::toast::uncovered;
use gpui_design_system::{
    Button, Field, Icon, Segmented, Swatch, Swatches, Switch, TextStep, Toast, changed, fade,
    hoverable, icon, palette, presence, presence_of, space, tipped,
};
use gpui_kit::base::input::{Input, InputState};
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, Focusable as _, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement as _, Styled, TestSupportExt as _,
    WeakEntity, Window, canvas, div, img, px,
};
use serde_json::{Value, json};

use super::BOT_ICONS;
use super::avatar::{colour_hex, face_shade, hex_of, on_colour};
use super::form::Form;
use crate::a11y::Told as _;
use crate::commands::{spaced, stack};
use crate::design::{self, Scale as _, radius, step};
use crate::face::{
    Expression, Face, Head, Kept, Look, PALETTE, Part, Style, Temper, hat_for, look_of,
};
use crate::face_maker::{self, Act, Being, Free, Maker, family_of};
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

/// The kinds, in the order of the form.
const LOOK_KINDS: [LookKind; 4] = [
    LookKind::Colour,
    LookKind::Face,
    LookKind::Icon,
    LookKind::Picture,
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
    pub locked: Kept,
    /// The picture chosen, in base64, and the name of its file.
    pub picture: Option<(String, String)>,
    /// The look holds a picture already (another bot's settings): kept unless another is chosen.
    pub has_picture: bool,
    /// The picture shown in the preview: the one chosen, or the one the bot has.
    pub image: Option<Arc<gpui_kit::Image>>,
}

/// The place of a head in the choice, from 1.
fn place_of(head: Head) -> usize {
    let at = Head::REDRAWN.iter().position(|known| *known == head);
    at.map_or(1, |at| at + 1)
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

    /// The user chose some of it by hand.
    pub(super) fn is_touched(&self) -> bool {
        self.kind != LookKind::Face || self.locked != Kept::default()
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
                // A head it does not draw is the one drawn in its place, and is kept: what did not
                // change is not sent.
                let head = Head::redrawn(head).unwrap_or(Head::Squircle);
                let at = place_of(head);
                let face = Self {
                    kind: LookKind::Face,
                    mouth: *mouth,
                    style: *style,
                    face: at,
                    shown_face: at,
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
            locked: Kept::these([Part::Head, Part::Colour]),
            ..choice
        }
    }

    /// The face as the model draws it.
    fn drawn(&self) -> Look {
        let head = Head::REDRAWN[self.shown_face.max(1) - 1];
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
        self.face = place_of(look.head);
        self.shown_face = self.face;
        self.style = look.style;
    }

    /// Takes the option `at` of `part`, chosen by hand: it locks itself.
    pub fn choose(&mut self, part: Part, at: usize) {
        match part {
            Part::Head => {
                self.face = at + 1;
                self.shown_face = at + 1;
            }
            Part::Colour => self.colour = at,
            _ => self.style.wear(part.key(), part.pieces()[at]),
        }
        // With the family it is chosen in.
        for part in family_of(part).1 {
            self.locked.keep(*part);
        }
    }

    /// Takes any colour, picked in the custom swatch.
    fn pick(&mut self, colour: gpui_kit::Hsla) {
        self.custom = Some(hex_of(colour));
        self.choose(Part::Colour, COLOURS.len());
    }

    /// The look and the picture `bot.create` and `bot.set` take: its kind's, its colour while
    /// the kind has nothing chosen yet.
    pub(super) fn params(&self) -> (Value, Option<String>) {
        match (self.kind, &self.picture) {
            (LookKind::Picture, Some((data, _))) => (json!({"picture": true}), Some(data.clone())),
            (LookKind::Face, _) if self.face > 0 => (
                {
                    let mut face = json!({
                        "head": Head::REDRAWN[self.face - 1].name(),
                        "colour": self.colour_said(),
                    });
                    // Written only when it has one, as the store keeps it.
                    if self.mouth {
                        face["mouth"] = true.into();
                    }
                    // What only the new faces have is written once there is some of it.
                    let plain = Style::default();
                    for key in Part::ALL.map(Part::key) {
                        let always = ["eyes", "top", "mark", "temper"].contains(&key);
                        let piece = self.style.worn(key);
                        if let Some(piece) = piece.filter(|_| always || piece != plain.worn(key)) {
                            face[key] = piece.into();
                        }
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
            .map_err(|error| say!("bot_form.picture.why", name = path.display(), why = error))?;
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mime = ["image/png", "image/jpeg", "image/gif", "image/webp"]
            .into_iter()
            .find(|mime| is_picture(mime, &bytes))
            .ok_or_else(|| say!("bot_form.picture.kind", name = name))?;
        let side = flottille_core::bot::PICTURE_SIDE;
        let small = thumbnail(mime, &bytes, (side, side)).map_err(|refused| match refused {
            Refused::TooLarge => say!("bot_form.picture.large", name = name, side = MAX_SIDE),
            Refused::NotAPicture | Refused::Unreadable => {
                say!("bot_form.picture.unread", name = name)
            }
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
    /// It makes a face of any look.
    fn surprise(&mut self, cx: &mut Context<Self>) {
        let (others, role) = (self.others(cx), self.role(cx));
        let (choice, maker) = self.maker();
        choice.choose_kind(LookKind::Face);
        let next = maker
            .surprise
            .next(&choice.drawn(), choice.locked, &others, &role);
        maker.nothing_left = next.is_none();
        if let Some(next) = next {
            choice.wear(next);
        }
        cx.notify();
    }

    /// "Surprise me" was pressed: a new bot draws another name too.
    fn surprised(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

    /// What the user does in the grids.
    fn act(&mut self, act: Act, cx: &mut Context<Self>) {
        let (choice, maker) = self.maker();
        match act {
            Act::Choose(part, at) => choice.choose(part, at),
            Act::Free if choice.custom.is_none() => return,
            Act::Free => choice.choose(Part::Colour, COLOURS.len()),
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
            Act::Turn(part) => {
                let kept = choice.locked.has(part);
                for part in family_of(part).1 {
                    if choice.locked.has(*part) == kept {
                        choice.locked.turn(*part);
                    }
                }
            }
            Act::Family(part) => {
                maker.family = part;
                cx.notify();
                return;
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
        let hat = hat_for(&self.role(cx));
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
    let mut keys = Part::ALL.into_iter().map(Part::key);
    keys.any(|key| {
        let known = !["head", "colour"].contains(&key);
        known && sent[key].is_string() && sent[key] != kept[key]
    })
}

/// Says that the machine `machine` kept a part only of the face of the bot named `name`, when it
/// did.
pub(crate) fn say_left_out(sent: &Value, answer: &Value, machine: Option<&str>, cx: &mut App) {
    let bot = &answer["bot"];
    if let Some(machine) = machine
        && left_out(sent, &bot["look"]["face"])
    {
        let name = bot["name"].as_str().unwrap_or_default();
        gpui_design_system::toast(
            Toast::notice(say!("bot_form.kept.face", name = name))
                .detail(say!("bot_form.kept.face_update", machine = machine)),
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
        let name = bot["name"].as_str().unwrap_or_default();
        gpui_design_system::toast(
            Toast::notice(say!("bot_form.kept.provider", name = name))
                .detail(say!("bot_form.kept.provider_update", machine = machine)),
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
        prompt: Some(say!("bot_form.picture.choose").into()),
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

/// The look's preview: the avatar as the choice makes it, its face, its icon, its picture or its
/// colour; a new kind or a new colour fades in where the former one was.
fn look_preview(
    scope: &str,
    choice: &LookChoice,
    side: f32,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let colour = choice.ground();
    let frame = div()
        .size(px(side))
        .flex_none()
        .rounded(px(side / 4.))
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center();
    let (key, drawn) = match (choice.kind, &choice.image) {
        (LookKind::Face, _) if choice.face > 0 => (
            "face".to_owned(),
            Face::new(
                SharedString::from(format!("{scope}-face-preview")),
                Head::REDRAWN[choice.face - 1],
                face_shade(&choice.colour_said()),
                Expression::Awake,
            )
            .side(side)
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
                        .size(px(side * 0.5))
                        .text_color(on_colour()),
                )
                .into_any_element(),
        ),
        (LookKind::Picture, Some(image)) => (
            format!("picture:{}", image.id()),
            frame
                .child(img(image.clone()).size(px(side)))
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
        .size(px(side))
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
                .rounded(radius::CONTROL)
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
        .reads(say!("bot_form.look.its_icon"))
        .flex()
        .flex_wrap()
        .gap(space::SM)
        .children(tiles)
        .test_support()
        .into_any_element()
}

/// In a field of gpui-kit's own, which says nothing of where it is to the dialog that brings each stop of
/// the Tab key in sight: this does, as `field` takes the focus. The field's box is `relative`.
pub(super) fn reached<V: Looks>(
    id: String,
    field: &Entity<InputState>,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Option<AnyElement> {
    let on = field.read(cx).focus_handle(cx).is_focused(window);
    let had = window.use_keyed_state(SharedString::from(id), cx, |_, _| false);
    let had = had.update(cx, |had, _| std::mem::replace(had, on));
    (on && !had).then(|| {
        let this = cx.entity().downgrade();
        let shows = move |bounds, _: &mut Window, cx: &mut App| {
            cx.defer(move |cx| {
                this.update(cx, |this, cx| this.act(Act::Show(bounds), cx))
                    .ok();
            })
        };
        canvas(shows, |_, _, _, _| {})
            .absolute()
            .inset_0()
            .into_any_element()
    })
}

/// The top of the form: the bot as it will be, its name under it, "Surprise me" and "Change its face",
/// which unfolds its maker; and the hat its role suggests, put on by a press.
pub(super) fn stage<V: Form>(this: &mut V, window: &mut Window, cx: &mut Context<V>) -> AnyElement {
    let fields = this.fields();
    let (id, name, side) = (fields.id, fields.name.clone(), fields.preview);
    if !fields.maker.drawn {
        return div().into_any_element();
    }
    fields.maker.glide(window, cx);
    let (choice, unfolded) = (fields.look.clone(), fields.maker.unfolded);
    let suggested = fields.maker.hat;
    let suggested =
        suggested.filter(|hat| choice.kind == LookKind::Face && choice.style.top != *hat);
    let nothing_left = fields.maker.nothing_left;
    let (surprises, opens, hats) = (
        cx.entity().downgrade(),
        cx.entity().downgrade(),
        cx.entity().downgrade(),
    );
    let p = palette(cx);
    let preview = look_preview(id, &choice, side, window, cx);
    let name_reached = reached(format!("{id}-name-reached"), &name, window, cx);
    let named = hoverable(
        div()
            .id(SharedString::from(format!("{id}-name")))
            .w_full()
            .max_w(design::maker::NAME)
            .px(step::SNUG)
            .py(step::HAIR)
            .rounded(radius::CONTROL)
            .on_step(TextStep::Large)
            .relative()
            .child(Input::new(&name))
            .child(uncovered("uncovered"))
            .children(name_reached),
        move |name, over| name.bg(p.card.opacity(over)),
    );
    let acts = div()
        .id(SharedString::from(format!("{id}-face")))
        .reads(say!("bot_form.face.title"))
        .flex()
        .flex_wrap()
        .justify_center()
        .gap(space::XS)
        .child(
            Button::secondary(
                format!("{id}-face-surprise"),
                say!("bot_form.face.surprise"),
            )
            .leading(Icon::Lucide("sparkles"))
            .on_click(move |_, window, cx| {
                surprises
                    .update(cx, |this, cx| {
                        this.surprise(cx);
                        this.surprised(window, cx);
                    })
                    .ok();
            }),
        )
        .child(
            Button::quiet(format!("{id}-face-change"), say!("bot_form.face.change"))
                .expanded(unfolded)
                .leading(match unfolded {
                    true => Icon::Chevron,
                    false => Icon::Next,
                })
                .on_click(move |_, _, cx| {
                    opens
                        .update(cx, |this, cx| {
                            let maker = this.maker().1;
                            maker.unfolded = !maker.unfolded;
                            cx.notify();
                        })
                        .ok();
                }),
        )
        .test_support();
    let none = crate::face_words::nothing_left();
    let none = div()
        .id(SharedString::from(format!("{id}-face-nothing-left")))
        .reads(none)
        .text_detail()
        .text_color(p.wait_ink())
        .child(none)
        .test_support();
    let hat = presence_of(
        SharedString::from(format!("{id}-hat-block")),
        suggested.map(|hat| {
            let hat = crate::face_words::piece(Part::Top, hat.name());
            say!("bot_form.face.hat", hat = hat).into()
        }),
        move |said| {
            let wears = Button::secondary(SharedString::from(format!("{id}-hat")), said).on_click(
                move |_, _, cx| {
                    let at = suggested.and_then(|hat| {
                        let pieces = Part::Top.pieces();
                        pieces.iter().position(|piece| *piece == hat.name())
                    });
                    if let Some(at) = at {
                        hats.update(cx, |this, cx| this.act(Act::Choose(Part::Top, at), cx))
                            .ok();
                    }
                },
            );
            div()
                .flex()
                .justify_center()
                .child(wears)
                .into_any_element()
        },
    )
    .space(space::MD);
    // Folded, nothing of the maker is built.
    let shown = fade(
        SharedString::from(format!("{id}-maker-unfolded")),
        unfolded,
        PANEL,
        window,
        cx,
    );
    let maker = match unfolded || shown > 0.0 {
        true => maker(this, &choice, window, cx),
        false => div().into_any_element(),
    };
    div()
        .id(SharedString::from(format!("{id}-look")))
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .child(preview)
                .child(
                    div()
                        .w_full()
                        .flex()
                        .justify_center()
                        .mt(space::MD)
                        .child(named),
                )
                .child(div().mt(space::MD).child(acts))
                .child(
                    presence(
                        SharedString::from(format!("{id}-face-nothing-left-block")),
                        nothing_left,
                        none,
                    )
                    .space(space::SM),
                )
                .child(hat),
        )
        .child(
            presence(SharedString::from(format!("{id}-maker")), unfolded, maker).space(space::LG),
        )
        .test_support()
        .into_any_element()
}

/// What changes the look by hand: the families of a face, or its colour and its icon or its picture;
/// and, under them, what it is shown as, one of these and never two.
fn maker<V: Form>(
    this: &mut V,
    choice: &LookChoice,
    window: &mut Window,
    cx: &mut Context<V>,
) -> AnyElement {
    let id = this.fields().id;
    let colours_of = cx.entity().downgrade();
    let colours = COLOURS
        .iter()
        .fold(
            Swatches::new(format!("{id}-colour"), say!("bot_form.look.its_colour")),
            |swatches, (key, title, _)| swatches.swatch(Swatch::new(*key, *title, shade(key))),
        )
        .chosen(choice.colour)
        .on_choose(move |at, _, cx| {
            colours_of
                .update(cx, |this, cx| {
                    let look = this.look();
                    // The custom swatch is chosen by a click only once it holds a colour.
                    if at < COLOURS.len() || look.custom.is_some() {
                        look.choose(Part::Colour, at);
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
        format!("{id}-look-kind"),
        say!("bot_form.look.kind"),
        [
            ("colour", say!("bot_form.look.colour")),
            ("face", say!("bot_form.look.face")),
            ("icon", say!("bot_form.look.icon")),
            ("picture", say!("bot_form.look.picture")),
        ],
        LOOK_KINDS
            .iter()
            .position(|kind| *kind == choice.kind)
            .unwrap_or(0),
    )
    .on_choose(move |at, _, cx| {
        kinds_of
            .update(cx, |this, cx| {
                this.look().choose_kind(LOOK_KINDS[at]);
                cx.notify();
            })
            .ok();
    });
    let icons = icon_tiles(id, choice, window, cx);
    let picks = cx.entity().downgrade();
    let faint = palette(cx).faint;
    let said: Option<SharedString> = match (&choice.picture, choice.has_picture) {
        (Some((_, name)), _) => Some(say!("bot_form.look.picture_kept", name = name).into()),
        (None, true) => Some(say!("bot_form.look.its_picture").into()),
        (None, false) => None,
    };
    let picture = div()
        .flex()
        .items_center()
        .gap(space::SM)
        .child(
            Button::secondary(format!("{id}-picture"), say!("bot_form.look.upload"))
                .on_click(move |_, _, cx| pick_picture(picks.clone(), cx)),
        )
        .child(presence_of(
            SharedString::from(format!("{id}-picture-said")),
            said,
            move |line| {
                div()
                    .text_detail()
                    .text_color(faint)
                    .child(line)
                    .into_any_element()
            },
        ));
    let is_face = choice.kind == LookKind::Face;
    // The grid folds away with the kind, then nothing of it is built.
    let shown = fade(
        SharedString::from(format!("{id}-face-unfolded")),
        is_face,
        PANEL,
        window,
        cx,
    );
    let families = match is_face || shown > 0.0 {
        true => families(this, choice, window, cx),
        false => div().into_any_element(),
    };
    let block = |name: &str, there: bool, label: &'static str, control: AnyElement| {
        presence(
            SharedString::from(format!("{id}-{name}-block")),
            there,
            Field::new(format!("{id}-{name}-field"), label, control),
        )
        .space(space::LG)
    };
    stack(space::LG)
        .min_w_0()
        .child(
            presence(
                SharedString::from(format!("{id}-face-families-block")),
                is_face,
                families,
            )
            .space(space::LG),
        )
        .child(block(
            "icon",
            choice.kind == LookKind::Icon,
            say!("bot_form.look.icon"),
            icons,
        ))
        .child(block(
            "picture",
            choice.kind == LookKind::Picture,
            say!("bot_form.look.picture"),
            picture.into_any_element(),
        ))
        // A face's colour is one of its families, and a picture has none.
        .child(block(
            "colour",
            matches!(choice.kind, LookKind::Colour | LookKind::Icon),
            say!("bot_form.look.colour"),
            colours.into_any_element(),
        ))
        .child(spaced(
            space::LG,
            Field::new(
                format!("{id}-look-kind-field"),
                say!("bot_form.look.kind"),
                div().flex().child(kinds),
            ),
        ))
        .into_any_element()
}

/// A face's families, one shown at a time; the mouth is with what the face has on it.
fn families<V: Form>(
    this: &mut V,
    choice: &LookChoice,
    window: &mut Window,
    cx: &mut Context<V>,
) -> AnyElement {
    let (id, maker) = (this.fields().id, &this.fields().maker);
    let being = Being {
        look: choice.drawn(),
        rests: maker.rests,
        locked: choice.locked,
        free: Free {
            colour: choice
                .custom
                .as_deref()
                .and_then(gpui_design_system::color::parse_hex),
            chosen: choice.custom_chosen().is_some(),
        },
        hat: maker.hat,
        family: maker.family,
    };
    let on_a_face = maker.family == Part::Mark;
    let acts = cx.entity().downgrade();
    let on_act = move |act, cx: &mut App| {
        acts.update(cx, |this, cx| this.act(act, cx)).ok();
    };
    let family = face_maker::family(id, being, on_act, window, cx);
    let mouths_of = cx.entity().downgrade();
    let mouth = Switch::new(
        format!("{id}-mouth"),
        choice.mouth,
        say!("bot_form.face.mouth"),
    )
    .on_click(move |_, _, cx| {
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
        .child(family)
        .child(presence(format!("{id}-mouth-block"), on_a_face, mouth).space(space::LG))
        .into_any_element()
}
