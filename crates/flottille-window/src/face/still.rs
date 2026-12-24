//! [`Still`]: a face's resting frame for another program (`flottille bot face`, #2060), an SVG or a
//! PNG. It is the frame the window draws with reduced motion, built by the same [`Life`] and
//! painted as [`super::paint`] paints it (the head, the eyes, the glints, the mouth,
//! filled even-odd as GPUI fills a path): no second drawing of the face.

use std::fmt::Write as _;

use super::life::{Life, seed_of};
use super::model::{self, EYE_INK, P};
use super::{Expression, FaceSize, Head};

/// A face at rest: its outlines where they are drawn, in the units of the face's square
/// ([`model::VIEW`]), with their colours.
pub struct Still {
    /// The side it is drawn at, in pixels.
    pub side: u32,
    pub head: Vec<P>,
    /// What is cut out of the head: the eyes and the mouth of a face that lets what is behind it
    /// show (`Drawing::ground`).
    cut: Vec<Vec<P>>,
    pub eyes: [Vec<P>; 2],
    /// Each glint, and the share of its white shown.
    pub glints: Vec<(Vec<P>, f64)>,
    /// Empty without a mouth.
    pub mouth: Vec<P>,
    mouth_ink: [u8; 3],
    mouth_alpha: f64,
    rgb: [u8; 3],
    alpha: f64,
}

/// The sides a face is drawn at, in pixels.
pub const SIDES: std::ops::RangeInclusive<u32> = 8..=1024;

impl Still {
    /// The face of `head` in `rgb` showing `expression`, `side` px, with a mouth or not: tuned
    /// for its size as the window's avatar of that size is.
    pub fn new(head: Head, rgb: [u8; 3], expression: Expression, side: u32, mouth: bool) -> Self {
        Self::of_rgb(head, rgb.map(f64::from), expression, side, mouth)
    }

    fn of_rgb(head: Head, rgb: [f64; 3], expression: Expression, side: u32, mouth: bool) -> Self {
        let size = FaceSize::of_side(side as f32);
        let mut life = Life::new(seed_of("still"), expression, head, rgb, size);
        life.set_mouth(mouth, 0.0, true);
        let sketch = life.sketch(0.0, true);
        let d = life.build(&sketch);
        let placed = |points: &[P]| points.iter().map(|&p| d.place(p)).collect::<Vec<_>>();
        let (mouth_ink, mouth_alpha) = d.mouth_ink();
        Self {
            side,
            head: placed(&d.head),
            cut: d.ground()[1..].iter().map(|cut| placed(cut)).collect(),
            eyes: [placed(&d.eyes[0]), placed(&d.eyes[1])],
            glints: d
                .glints
                .iter()
                .map(|(points, share, _)| (placed(points), *share))
                .collect(),
            mouth: placed(&d.mouth),
            mouth_ink: mouth_ink.map(|v| v.round() as u8),
            mouth_alpha,
            // The head's as it is drawn: greyed while it is off.
            rgb: d.rgb.map(|v| v.round() as u8),
            alpha: d.alpha,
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
        let list = |names: &[&str]| names.join(", ");
        let head = Head::ALL
            .into_iter()
            .find(|h| h.name() == head)
            .ok_or_else(|| format!("no head {head}: {}", list(&Head::ALL.map(Head::name))))?;
        let expression = Expression::named(expression).ok_or_else(|| {
            format!(
                "no expression {expression}: {}",
                list(&Expression::ALL.map(Expression::name))
            )
        })?;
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
        if !SIDES.contains(&side) {
            return Err(format!(
                "a face is {} to {} px, not {side}",
                SIDES.start(),
                SIDES.end()
            ));
        }
        let [_, r, g, b] = hex.to_be_bytes();
        let rgb = [r, g, b].map(f64::from);
        let rgb = if free.is_some() {
            model::free_shade(rgb)
        } else {
            rgb
        };
        Ok(Self::of_rgb(head, rgb, expression, side, mouth))
    }

    /// The face as an SVG, `side` px square.
    pub fn svg(&self) -> String {
        let [left, top, view] = model::VIEW;
        let mut out = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{side}\" height=\"{side}\" \
             viewBox=\"{left} {top} {view} {view}\" fill-rule=\"evenodd\">\n",
            side = self.side
        );
        if self.alpha > 0.0 {
            let ink = EYE_INK.map(|v| v as u8);
            let white = [255; 3];
            let mut head = vec![&self.head];
            head.extend(&self.cut);
            path(&mut out, "head", &head, self.rgb, self.alpha);
            for (i, eye) in self.eyes.iter().enumerate() {
                path(&mut out, &format!("eye-{i}"), &[eye], ink, self.alpha);
            }
            for (i, (glint, share)) in self.glints.iter().enumerate() {
                path(
                    &mut out,
                    &format!("glint-{i}"),
                    &[glint],
                    white,
                    share * self.alpha,
                );
            }
            if !self.mouth.is_empty() {
                path(
                    &mut out,
                    "mouth",
                    &[&self.mouth],
                    self.mouth_ink,
                    self.mouth_alpha * self.alpha,
                );
            }
        }
        out.push_str("</svg>\n");
        out
    }

    /// The face as a PNG, `side` px square, transparent around it: its SVG, drawn.
    pub fn png(&self) -> Result<Vec<u8>, String> {
        use resvg::{tiny_skia, usvg};
        let tree = usvg::Tree::from_str(&self.svg(), &usvg::Options::default())
            .map_err(|error| format!("the face's SVG: {error}"))?;
        let mut pixmap = tiny_skia::Pixmap::new(self.side, self.side)
            .ok_or_else(|| format!("no picture of {} px", self.side))?;
        resvg::render(&tree, tiny_skia::Transform::default(), &mut pixmap.as_mut());
        pixmap
            .encode_png()
            .map_err(|error| format!("the face's PNG: {error}"))
    }
}

/// A filled outline: `<path id d fill fill-opacity/>`, its points to a ten-thousandth of a unit.
fn path(out: &mut String, id: &str, outlines: &[&Vec<P>], rgb: [u8; 3], opacity: f64) {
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

    #[test]
    fn an_offline_still_is_grey_and_dim_with_its_features_cut_out_of_it() {
        let off = Still::named("dome", "teal", "offline", 40, true).unwrap();
        let [r, g, b] = off.rgb.map(i32::from);
        assert!((r - g).abs() < 30 && (g - b).abs() < 30, "{:?}", off.rgb);
        assert_eq!(off.cut.len(), 3, "the eyes and the mouth");
        let svg = off.svg();
        let head = svg
            .lines()
            .find(|line| line.contains("id=\"head\""))
            .unwrap();
        assert_eq!(head.matches('M').count(), 4, "{head}");
        assert!(head.contains("fill-opacity=\"0.5000\""), "{head}");
        let awake = Still::named("dome", "teal", "awake", 40, true).unwrap();
        assert!(awake.cut.is_empty());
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
            free.rgb,
            model::free_shade([26.0, 26.0, 46.0]).map(|v| v.round() as u8)
        );
        assert!(Still::named("egg", "#1a1a2", "awake", 40, false).is_err());
        let teal = Still::named("egg", "teal", "awake", 40, false).unwrap();
        assert_eq!(teal.rgb, [57, 197, 187], "a name keeps its shade");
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
