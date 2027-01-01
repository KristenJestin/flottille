//! The picture of what a choice names: the one place that says a bot's (its face, still), a
//! project's, a machine's (its icon in its colour) and a brand's (its logo). A screen gives it to the
//! entry of the choice (`SelectOption::picture`, `MenuItem::picture`…), and the kit draws it, the
//! same on the closed choice and in its list, the names in line: no screen draws one beside a choice
//! (`tests/window_rules.rs`).
//!
//! Each is an element named for what it is of ([`id_of`]), so that a test tells one from another.
//! A screen reader is told the name alone.

use std::sync::Arc;

use gpui_design_system::{Picture, SelectOption, icon, palette};
use gpui_kit::{
    AnyElement, App, ElementId, Image, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, Styled, TestSupportExt as _, Window, div,
};

use crate::model::Bot;

/// The side of a place, and how wide a face, a machine's ground, a project's picture and a logo are
/// in it: a face is a little larger than its place.
const PLACE: f32 = 22.;
const FACE: f32 = 26. / PLACE;
const MARK: f32 = 16. / PLACE;

/// The element of the picture `of` a kind: `bot:scout`, `project:atlas`, `machine:server-teal`,
/// `brand:github`.
pub fn id_of(kind: &str, of: &str) -> ElementId {
    ElementId::Name(format!("{kind}:{of}").into())
}

fn picture(
    kind: &str,
    of: String,
    draw: impl Fn(Pixels, &mut Window, &mut App) -> AnyElement + 'static,
) -> Picture {
    let id = id_of(kind, &of);
    Picture::new(SharedString::from(format!("{kind}:{of}")), {
        move |side, window, cx| {
            div()
                .id(id.clone())
                .flex_none()
                .child(draw(side, window, cx))
                .test_support()
        }
    })
}

/// The bot's face, which does not move whatever the bot does, or what its look is: `image` is its
/// own picture, when it has one.
pub fn bot(bot: &Bot, image: Option<Arc<Image>>) -> Picture {
    let shown = bot.clone();
    picture("bot", bot.id.clone(), move |side, window, cx| {
        let side = f32::from(side);
        crate::bots::still(&shown, side * FACE, side, image.clone(), window, cx)
    })
}

/// The picture of the project `name`.
pub fn project(name: &str) -> Picture {
    let shown = name.to_owned();
    picture("project", name.to_owned(), move |side, _, cx| {
        crate::project_picture::drawn(&shown, side * MARK, cx).into_any_element()
    })
}

/// The machine whose icon and colour the member list says, as words.
pub fn machine(icon: &str, colour: &str) -> Picture {
    let (glyph, shade) = (icon.to_owned(), colour.to_owned());
    picture("machine", format!("{icon}-{colour}"), move |side, _, cx| {
        crate::machines::tile(&glyph, &shade, side, 0., cx).into_any_element()
    })
}

/// The logo of the brand `name` names with one of its words (`github`, `bitbucket-cloud`, the
/// connection `work_jira`), none when Flottille has none.
pub fn brand(name: &str) -> Option<Picture> {
    let glyph = crate::brands::of_service(name)?;
    Some(picture("brand", name.to_owned(), move |side, _, cx| {
        icon(glyph)
            .size(side * MARK)
            .text_color(palette(cx).text)
            .into_any_element()
    }))
}

/// `option` with the logo of what it names, as it is when that has none.
pub fn with_logo(option: SelectOption, name: &str) -> SelectOption {
    match brand(name) {
        Some(logo) => option.picture(logo),
        None => option,
    }
}
