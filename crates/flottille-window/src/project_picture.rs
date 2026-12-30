//! The picture of a project, drawn from the rule every client shares
//! ([`flottille_protocol::project_pictures`]): its ground, its shape over it, a thin edge so that it
//! is seen on any theme. The shapes are assets, drawn by GPUI at the size asked on any screen.

use std::borrow::Cow;

use flottille_protocol::project_pictures::{self, BOX, CORNER, Shape};
use gpui_design_system::palette;
use gpui_kit::{App, IntoElement, ParentElement, Pixels, Styled, div, rgb, svg};

/// What the paths of the shapes start with; the edge is the one named [`EDGE`].
pub(crate) const FOLDER: &str = "project-pictures/";
const EDGE: &str = "edge";

/// How much of the text's ink the edge takes.
const EDGE_INK: f32 = 0.16;

fn path(name: &str) -> String {
    format!("{FOLDER}{name}.svg")
}

/// The file of the asset `path`, one of [`FOLDER`]: a shape cut by the picture's round corners, or
/// its edge.
pub(crate) fn asset(path: &str) -> Option<Cow<'static, [u8]>> {
    let name = path.strip_prefix(FOLDER)?.strip_suffix(".svg")?;
    let drawn = match name {
        EDGE => format!(
            r##"<rect x=".4" y=".4" width="23.2" height="23.2" rx="{}" fill="none" stroke="#000" stroke-width=".8"/>"##,
            CORNER - 0.4
        ),
        name => {
            let shape = Shape::ALL.into_iter().find(|shape| shape.name() == name)?;
            format!(
                r##"<clipPath id="c"><rect width="{BOX}" height="{BOX}" rx="{CORNER}"/></clipPath><path clip-path="url(#c)" d="{}" fill="#000"/>"##,
                shape.path()
            )
        }
    };
    let file = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {BOX} {BOX}">{drawn}</svg>"#
    );
    Some(Cow::Owned(file.into_bytes()))
}

/// Every asset of the pictures.
pub(crate) fn assets() -> impl Iterator<Item = String> {
    let shapes = Shape::ALL.into_iter().map(Shape::name);
    shapes.chain([EDGE]).map(path)
}

/// The picture of the project `name`, `side` wide. What it is beside says the name.
pub fn drawn(name: &str, side: Pixels, cx: &App) -> impl IntoElement {
    let picture = project_pictures::of(name);
    let layer = |name: &str| svg().path(path(name)).absolute().inset_0().size(side);
    div()
        .relative()
        .flex_none()
        .size(side)
        .rounded(side * (CORNER / BOX))
        .bg(rgb(picture.under))
        .child(layer(picture.shape.name()).text_color(rgb(picture.over)))
        .child(layer(EDGE).text_color(palette(cx).text.opacity(EDGE_INK)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shape_has_its_file_and_nothing_else_does() {
        for path in assets() {
            let file = asset(&path).unwrap_or_else(|| panic!("{path}"));
            assert!(file.starts_with(b"<svg"), "{path}");
        }
        assert_eq!(assets().count(), Shape::ALL.len() + 1);
        assert!(asset("project-pictures/cross.svg").is_none());
        assert!(asset("icons/edge.svg").is_none());
    }
}
