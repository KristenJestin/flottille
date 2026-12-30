//! [`Still`]: a face's resting frame for another program (`flottille bot face`, #2060), an SVG or a
//! PNG. It is the frame the window draws with reduced motion, built by the same [`Life`] and
//! painted as [`super::paint`] paints it (its layers, back to front, filled even-odd as GPUI fills
//! a path): no second drawing of the face.

use std::fmt::Write as _;

use flottille_face::{
    Drawing, Expression, FaceSize, Head, Life, Look, NEW_PIECES, P, Rgb, Sailor, Style, VIEW,
    free_shade, seed_of,
};

/// A face at rest: its outlines where they are drawn, in the units of the face's square
/// ([`VIEW`]), with their colours.
pub struct Still {
    /// The side it is drawn at, in pixels.
    pub side: u32,
    pub head: Vec<P>,
    pub eyes: [Vec<P>; 2],
    /// Empty without a mouth.
    pub mouth: Vec<P>,
    /// Everything it fills, back to front.
    layers: Vec<Filled>,
    /// Its opacity, and whether it is the whole face's, once its layers are laid, or each one's.
    alpha: f64,
    whole: bool,
}

/// A layer of a face: what it is, its outlines, filled even-odd, its colour and its opacity.
struct Filled {
    id: String,
    outlines: Vec<Vec<P>>,
    rgb: [u8; 3],
    alpha: f64,
}

/// The sides a face is drawn at, in pixels.
pub const SIDES: std::ops::RangeInclusive<u32> = 8..=1024;

impl Still {
    /// The face of `head` in `rgb` showing `expression`, `side` px, with a mouth or not: tuned
    /// for its size as the window's avatar of that size is.
    pub fn new(head: Head, rgb: [u8; 3], expression: Expression, side: u32, mouth: bool) -> Self {
        Self::dressed(head, rgb, expression, side, mouth, Style::default())
    }

    /// The same, with the eyes, the things worn and the temper of `style`.
    pub fn dressed(
        head: Head,
        rgb: [u8; 3],
        expression: Expression,
        side: u32,
        mouth: bool,
        style: Style,
    ) -> Self {
        Self::of_rgb(head, rgb.map(f64::from), expression, side, mouth, style)
    }

    fn of_rgb(
        head: Head,
        rgb: Rgb,
        expression: Expression,
        side: u32,
        mouth: bool,
        style: Style,
    ) -> Self {
        let size = FaceSize::of_side(side as f32);
        let mut life = Life::new(seed_of("still"), expression, head, rgb, size);
        life.set_mouth(mouth, 0.0, true);
        life.set_style(style, 0.0, true);
        let sketch = life.sketch(0.0, true);
        Self::of_drawing(&life.build(&sketch), side)
    }

    /// The face as `d` has it at one time, `side` px.
    pub(super) fn of_drawing(d: &Drawing, side: u32) -> Self {
        let placed = |points: &[P]| points.iter().map(|&p| d.place(p)).collect::<Vec<_>>();
        // Several layers may be of one part: `eye-0`, `eye-1`; the head and the mouth are one.
        let mut counts = std::collections::HashMap::new();
        let layers = d.layers().into_iter().map(|layer| {
            let nth = counts.entry(layer.part).or_insert(0);
            let id = match layer.part {
                "head" | "mouth" => layer.part.to_owned(),
                part => format!("{part}-{nth}"),
            };
            *nth += 1;
            Filled {
                id,
                outlines: layer.outlines.iter().map(|o| placed(o)).collect(),
                // The head's as it is drawn: greyed while it is off.
                rgb: layer.rgb.map(|v| v.round() as u8),
                alpha: layer.alpha,
            }
        });
        Self {
            side,
            layers: layers.collect(),
            head: placed(&d.head),
            eyes: [placed(&d.eyes[0]), placed(&d.eyes[1])],
            mouth: placed(&d.mouth),
            alpha: d.alpha,
            whole: d.dims_whole(),
        }
    }

    /// The face of a bot's look, by the names it keeps (`head`, `colour` of the palette or any
    /// `#rrggbb`, drawn in the rule's shade, `expression`): what is not one of them is refused,
    /// with the names it takes.
    pub fn named(
        head: &str,
        colour: &str,
        expression: &str,
        side: u32,
        mouth: bool,
    ) -> Result<Self, String> {
        Self::named_dressed(head, colour, expression, side, mouth, Style::default())
    }

    /// The same, with the eyes, the things worn and the temper of `style`.
    pub fn named_dressed(
        head: &str,
        colour: &str,
        expression: &str,
        side: u32,
        mouth: bool,
        style: Style,
    ) -> Result<Self, String> {
        let (head, rgb) = head_in(head, colour)?;
        let expression = expression_of(expression)?;
        drawn_at(side)?;
        Ok(Self::of_rgb(head, rgb, expression, side, mouth, style))
    }

    /// One of the three sailors, whole, showing `expression`.
    pub fn sailor(sailor: Sailor, expression: &str, side: u32) -> Result<Self, String> {
        let expression = expression_of(expression)?;
        drawn_at(side)?;
        let Look {
            head,
            colour,
            mouth,
            style,
        } = sailor.look();
        let [_, r, g, b] = colour.to_be_bytes();
        Ok(Self::dressed(
            head,
            [r, g, b],
            expression,
            side,
            mouth,
            style,
        ))
    }

    /// The face as an SVG, `side` px square.
    pub fn svg(&self) -> String {
        let [left, top, view] = VIEW;
        let mut out = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{side}\" height=\"{side}\" \
             viewBox=\"{left} {top} {view} {view}\" fill-rule=\"evenodd\">\n",
            side = self.side
        );
        if self.alpha > 0.0 {
            let each = if self.whole { 1.0 } else { self.alpha };
            if self.whole {
                writeln!(out, "<g opacity=\"{:.4}\">", self.alpha).unwrap();
            }
            for layer in &self.layers {
                path(&mut out, layer, layer.alpha * each);
            }
            if self.whole {
                out.push_str("</g>\n");
            }
        }
        out.push_str("</svg>\n");
        out
    }

    /// The face as a PNG, `side` px square, transparent around it: its SVG, drawn.
    pub fn png(&self) -> Result<Vec<u8>, String> {
        self.pixels()?
            .encode_png()
            .map_err(|error| format!("the face's PNG: {error}"))
    }

    /// Its pixels, `side` a side.
    pub(super) fn pixels(&self) -> Result<resvg::tiny_skia::Pixmap, String> {
        use resvg::{tiny_skia, usvg};
        let tree = usvg::Tree::from_str(&self.svg(), &usvg::Options::default())
            .map_err(|error| format!("the face's SVG: {error}"))?;
        let mut pixmap = tiny_skia::Pixmap::new(self.side, self.side)
            .ok_or_else(|| format!("no picture of {} px", self.side))?;
        resvg::render(&tree, tiny_skia::Transform::default(), &mut pixmap.as_mut());
        Ok(pixmap)
    }
}

/// The head and the colour of a look, by the names it keeps: what is not one of them is refused,
/// with the names it takes.
pub(super) fn head_in(head: &str, colour: &str) -> Result<(Head, Rgb), String> {
    let list = |names: &[&str]| names.join(", ");
    let head = Head::ALL
        .into_iter()
        .find(|h| h.name() == head)
        // One of the new heads, not drawn yet: as the window's row has it.
        .or_else(|| {
            let (_, heads) = NEW_PIECES.iter().find(|(family, _)| *family == "head")?;
            heads.contains(&head).then_some(Head::Squircle)
        })
        .ok_or_else(|| format!("no head {head}: {}", list(&Head::ALL.map(Head::name))))?;
    let free = flottille_core::bot::is_hex(colour)
        .then(|| u32::from_str_radix(&colour[1..], 16).ok())
        .flatten();
    let hex = crate::machines::COLOURS
        .iter()
        .find(|(key, _, _)| *key == colour)
        .map(|(_, _, hex)| *hex)
        .or(free)
        .ok_or_else(|| {
            format!(
                "no colour {colour}: {} or #rrggbb",
                list(&crate::machines::COLOURS.map(|(key, _, _)| key))
            )
        })?;
    let [_, r, g, b] = hex.to_be_bytes();
    let rgb = [r, g, b].map(f64::from);
    let rgb = if free.is_some() { free_shade(rgb) } else { rgb };
    Ok((head, rgb))
}

/// The expression of this name, refused with those there are.
pub(super) fn expression_of(name: &str) -> Result<Expression, String> {
    Expression::named(name).ok_or_else(|| {
        let all = Expression::ALL.map(Expression::name);
        format!("no expression {name}: {}", all.join(", "))
    })
}

/// Refuses a side no face is drawn at.
pub(super) fn drawn_at(side: u32) -> Result<(), String> {
    match SIDES.contains(&side) {
        true => Ok(()),
        false => Err(format!(
            "a face is {} to {} px, not {side}",
            SIDES.start(),
            SIDES.end()
        )),
    }
}

/// A filled outline: `<path id d fill fill-opacity/>`, its points to a ten-thousandth of a unit.
fn path(out: &mut String, layer: &Filled, opacity: f64) {
    let Filled {
        id, outlines, rgb, ..
    } = layer;
    if outlines[0].len() < 3 {
        return;
    }
    let [r, g, b] = rgb;
    write!(out, "<path id=\"{id}\" d=\"").unwrap();
    for (n, points) in outlines.iter().enumerate() {
        for (i, [x, y]) in points.iter().enumerate() {
            let command = match (n, i) {
                (0, 0) => "M",
                (_, 0) => " Z M",
                _ => " L",
            };
            write!(out, "{command}{x:.4} {y:.4}").unwrap();
        }
    }
    writeln!(
        out,
        " Z\" fill=\"#{r:02x}{g:02x}{b:02x}\" fill-opacity=\"{:.4}\"/>",
        opacity.clamp(0.0, 1.0)
    )
    .unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    use flottille_face::{Mark, Top};

    /// The numbers of the path `id`, as pairs.
    fn points_of(svg: &str, id: &str) -> Vec<P> {
        let tag = svg
            .lines()
            .find(|line| line.contains(&format!("id=\"{id}\"")))
            .unwrap_or_else(|| panic!("no {id}: {svg}"));
        let d = tag.split(" d=\"").nth(1).unwrap();
        let d = &d[..d.find('"').unwrap()];
        let numbers: Vec<f64> = d
            .split(|c: char| c.is_ascii_alphabetic() || c == ' ')
            .filter(|w| !w.is_empty())
            .map(|w| w.parse().unwrap())
            .collect();
        numbers.chunks(2).map(|p| [p[0], p[1]]).collect()
    }

    #[test]
    fn the_svg_draws_the_frame_the_window_draws_with_reduced_motion() {
        for (head, expression, side, mouth) in [
            (Head::Dome, Expression::Awake, 22, false),
            (Head::Cloud, Expression::Waiting, 128, true),
            (Head::Bean, Expression::Asking, 40, true),
            (Head::Eared, Expression::Offline, 16, false),
        ] {
            let rgb = [57.0, 197.0, 187.0];
            // As `Face`'s render does it with reduced motion: a still sketch, built.
            let mut life = Life::new(7, expression, head, rgb, FaceSize::of_side(side as f32));
            life.set_mouth(mouth, 0.0, true);
            let sketch = life.sketch(0.0, true);
            let window = life.build(&sketch);
            let svg = Still::new(head, [57, 197, 187], expression, side, mouth).svg();

            let mut outlines = vec![("head".to_owned(), &window.head)];
            outlines.push(("eye-0".into(), &window.eyes[0]));
            outlines.push(("eye-1".into(), &window.eyes[1]));
            for (i, (glint, _, _)) in window.glints.iter().enumerate() {
                outlines.push((format!("glint-{i}"), glint));
            }
            if mouth {
                outlines.push(("mouth".into(), &window.mouth));
            }
            for (id, drawn) in outlines {
                let mut ours = points_of(&svg, &id);
                if id == "head" {
                    // Then what is cut out of it.
                    ours.truncate(drawn.len());
                }
                assert_eq!(ours.len(), drawn.len(), "{head:?} {expression:?}: {id}");
                for (a, p) in ours.iter().zip(drawn) {
                    let b = window.place(*p);
                    assert!(
                        (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4,
                        "{head:?} {expression:?} {id}: {a:?} against {b:?}"
                    );
                }
            }
            assert_eq!(
                svg.matches("id=\"glint-").count(),
                window.glints.len(),
                "{head:?} {expression:?}"
            );
        }
    }

    /// The colour the picture of `face` has at the point `p` of its square.
    fn colour_at(face: &Still, p: P) -> [u8; 4] {
        let picture = image::load_from_memory(&face.png().unwrap())
            .unwrap()
            .to_rgba8();
        let [left, top, view] = VIEW;
        let unit = f64::from(face.side) / view;
        picture
            .get_pixel(((p[0] - left) * unit) as u32, ((p[1] - top) * unit) as u32)
            .0
    }

    #[test]
    fn a_still_wears_what_the_model_gives_and_is_dimmed_as_a_whole() {
        let style = Style {
            top: Top::Cook,
            mark: Mark::Muzzle,
            ..Style::default()
        };
        let still = |expression| {
            Still::dressed(Head::Squircle, [57, 197, 187], expression, 128, true, style)
        };
        let awake = still(Expression::Awake);
        let svg = awake.svg();
        for id in [
            "back-0", "back-1", "head", "over-0", "over-2", "eye-1", "mouth",
        ] {
            assert!(svg.contains(&format!("id=\"{id}\"")), "{id}: {svg}");
        }
        assert!(!svg.contains("<g "));
        // The toque over the head, and the head under it.
        let toque = [16.0, 2.0];
        let [r, g, b, a] = colour_at(&awake, toque);
        assert!(r > 215 && g > 220 && b > 230 && a == 255);
        // Off, each point is as dim, wherever its layers cover one another.
        let off = still(Expression::Offline);
        assert_eq!(off.svg().matches("<g opacity=\"0.5000\">").count(), 1);
        for p in [[16.0, 4.0], [16.0, 8.0], [5.5, 19.0], [16.0, 22.0]] {
            let [.., a] = colour_at(&off, p);
            assert!((126..=129).contains(&a), "{p:?}: {a}");
        }
    }

    #[test]
    fn an_offline_still_is_grey_and_dim_with_its_features_cut_out_of_it() {
        let off = Still::named("dome", "teal", "offline", 40, true).unwrap();
        let head = &off.layers[0];
        let [r, g, b] = head.rgb.map(i32::from);
        assert!((r - g).abs() < 30 && (g - b).abs() < 30, "{:?}", head.rgb);
        assert_eq!(head.outlines.len(), 4, "the eyes and the mouth cut out");
        let svg = off.svg();
        let head = svg
            .lines()
            .find(|line| line.contains("id=\"head\""))
            .unwrap();
        assert_eq!(head.matches('M').count(), 4, "{head}");
        assert!(head.contains("fill-opacity=\"0.5000\""), "{head}");
        let awake = Still::named("dome", "teal", "awake", 40, true).unwrap();
        assert_eq!(awake.layers[0].outlines.len(), 1);
    }

    #[test]
    fn the_png_is_its_side_square() {
        let png = Still::named("pill", "orange", "done", 48, true)
            .unwrap()
            .png()
            .unwrap();
        let picture = image::load_from_memory_with_format(&png, image::ImageFormat::Png).unwrap();
        assert_eq!((picture.width(), picture.height()), (48, 48));
    }

    #[test]
    fn a_free_colour_is_drawn_in_the_rules_shade() {
        let free = Still::named("egg", "#1a1a2e", "awake", 40, false).unwrap();
        assert_eq!(
            free.layers[0].rgb,
            free_shade([26.0, 26.0, 46.0]).map(|v| v.round() as u8)
        );
        assert!(Still::named("egg", "#1a1a2", "awake", 40, false).is_err());
        let teal = Still::named("egg", "teal", "awake", 40, false).unwrap();
        assert_eq!(teal.layers[0].rgb, [57, 197, 187], "a name keeps its shade");
    }

    #[test]
    fn a_name_it_does_not_know_is_refused_with_those_it_does() {
        let said = Still::named("star", "teal", "awake", 22, false)
            .err()
            .unwrap();
        assert!(said.contains("star") && said.contains("cloud"), "{said}");
        let said = Still::named("dome", "pink", "awake", 22, false)
            .err()
            .unwrap();
        assert!(said.contains("pink") && said.contains("teal"), "{said}");
        let said = Still::named("dome", "teal", "awake", 4096, false)
            .err()
            .unwrap();
        assert!(said.contains("4096"), "{said}");
    }
}
