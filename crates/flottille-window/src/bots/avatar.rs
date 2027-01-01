//! A bot's picture: its live face, what it listens to and reacts to, or its icon on its colour, and
//! the mark of its state.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_design_system::motion::PANEL;
use gpui_design_system::{Icon, fade, icon, palette};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, Entity, InteractiveElement, IntoElement, ParentElement,
    SharedString, Styled, TestSupportExt as _, Window, div, img, px,
};

use super::BOT_ICONS;
use super::list::UNREAD;
use crate::a11y::Told as _;
use crate::face::{Expression, Face, FaceSize, Head, Reaction};
use crate::link::BotReaction;
use crate::machines::{COLOURS, shade};
use crate::model::{Bot, BotLook, BotStatus};
use crate::state::StateIcon;

/// The face drawn in a bot's row of the sidebar.
pub fn row_face_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-row-face-{id}").into())
}
/// The face that lives on a bot's page, beside its field.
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
    Head::redrawn(name).unwrap_or(Head::Squircle)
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

/// The bot's face, when its look is one, tuned as `size` and drawn `side` px: `id` its element
/// (`docs/bots.md`, "Its face"); a picture, which changes with its state and moves no more: only
/// the open bot's face lives, on its page ([`living`]). A view of its own, so that what it moves
/// redraws it alone where GPUI can ([`Face::view`]). Its expression is the one its daemon says,
/// wherever it is ([`face_of`], `waiting` whether something of a bot of a machine of before waits),
/// or busy while it listens at rest ([`say_listening`]).
pub fn face(
    bot: &Bot,
    id: ElementId,
    size: FaceSize,
    side: f32,
    waiting: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let face = face_shown(bot, id, waiting, cx)?.side(side).size(size);
    // Its pictures change together.
    let whose = format!("{}/{}", bot.machine.as_deref().unwrap_or_default(), bot.id);
    Some(face.still().life(whose).view(window, cx))
}

/// What stands for the bot on its page, `side` px: its living face, or its avatar when its look is
/// none.
pub(super) fn living(
    bot: &Bot,
    side: f32,
    picture: Option<Arc<gpui_kit::Image>>,
    waiting: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    match face_shown(bot, page_face_id(&bot.id), waiting, cx) {
        Some(face) => face.side(side).view(window, cx),
        None => avatar(bot, side, picture, waiting, window, cx),
    }
}

/// The bot in a list of many, `side` px, whatever its look, its face under `id`: a picture as
/// everywhere, under `<id>-still`, but for the one looked at (`alive`), whose face lives. The two are
/// two faces, so that the pictures of the bot, which share a life, do not put it to rest.
#[allow(clippy::too_many_arguments)]
pub fn one_of_many(
    bot: &Bot,
    id: ElementId,
    side: f32,
    picture: Option<Arc<gpui_kit::Image>>,
    waiting: bool,
    alive: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let drawn = match alive {
        true => face_shown(bot, id, waiting, cx).map(|face| face.side(side).view(window, cx)),
        false => {
            let id = ElementId::Name(format!("{id}-still").into());
            face(bot, id, FaceSize::of_side(side), side, waiting, window, cx)
        }
    };
    drawn.unwrap_or_else(|| avatar(bot, side, picture, waiting, window, cx))
}

/// The bot's face in the expression of the moment.
fn face_shown(bot: &Bot, id: ElementId, waiting: bool, cx: &App) -> Option<Face> {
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
        .mouth(*mouth)
        .style(*style)
        .since(bot.unread_since)
        .reaction(reaction_of(bot, cx));
    Some(face)
}

/// The face of the bot `id` where its avatar is drawn (a session's row).
pub fn avatar_face_id(id: &str) -> ElementId {
    ElementId::Name(format!("bot-face-{id}").into())
}

/// The `#rrggbb` of a colour picked.
pub(super) fn hex_of(colour: gpui_kit::Hsla) -> String {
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
pub(super) fn on_colour() -> gpui_kit::Hsla {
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
    let tuned = FaceSize::of_side(size);
    if let Some(face) = face(bot, id, tuned, tuned.side(), waiting, window, cx) {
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

/// The side of a bot's picture in a toast.
const TOAST_AVATAR: f32 = 36.;

/// The bot that speaks in the toast of the notification `n`, drawn in place of its icon.
/// `waiting`: it asks something.
pub(crate) fn speaks(
    bot: Bot,
    picture: Option<Arc<gpui_kit::Image>>,
    waiting: bool,
    n: u64,
) -> impl Fn(&mut Window, &mut App) -> AnyElement + 'static {
    move |window, cx| {
        let id = ElementId::Name(format!("bot-toast-face-{n}").into());
        let size = FaceSize::of_side(TOAST_AVATAR);
        match face(&bot, id, size, TOAST_AVATAR, waiting, window, cx) {
            Some(face) => face,
            None => avatar(&bot, TOAST_AVATAR, picture.clone(), waiting, window, cx),
        }
    }
}

/// What stands for the bot in a choice: its face, `face` px, at rest whatever the bot does, or its
/// avatar, `side` px, when its look is none.
pub fn still(
    bot: &Bot,
    face: f32,
    side: f32,
    picture: Option<Arc<gpui_kit::Image>>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    match &bot.look {
        BotLook::Face {
            head,
            colour,
            mouth,
            style,
        } => {
            let id = ElementId::Name(format!("bot-choice-face-{}", bot.id).into());
            Face::new(id, face_head(head), face_shade(colour), Expression::Awake)
                .mouth(*mouth)
                .style(*style)
                .side(face)
                .still()
                .view(window, cx)
        }
        _ => avatar(bot, side, picture, false, window, cx),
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
pub(super) const MARK: f32 = 16.;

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
                    .child(crate::tree::unread_dot(crate::design::list::DOT, cx))
                    .test_support(),
            )
        })
        .into_any_element()
}
