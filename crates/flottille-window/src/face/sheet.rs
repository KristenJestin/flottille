//! [`Sheet`]: a face alive for another program, with nothing to compute (`flottille bot face
//! --sheet`, #2431): its pictures in the grid of one PNG, and the scenes they play. What it does is the model's (`flottille_face::told`); each picture is drawn as a [`Still`] is.

use flottille_face::{
    Expression, FaceSize, Head, Look, Rgb, Sailor, Scene, Style, TOLD, stays, told,
};
use resvg::tiny_skia::Pixmap;

use super::still::{Still, drawn_at, expression_of, head_in};

/// A face's pictures, none twice, the first at rest, and how to play them.
pub struct Sheet {
    /// The side of a picture, in pixels of the PNG.
    pub cell: u32,
    /// How many pictures a row of the grid holds: the first is at the top left, the next to its
    /// right.
    pub columns: u32,
    /// The bounds of the pause between two scenes, in milliseconds.
    pub pause: [u32; 2],
    /// Whether it goes on, or plays its first scene once and stays at rest.
    pub loops: bool,
    /// What it does, the first as the expression comes: each picture by its place in the grid.
    pub scenes: Vec<Scene>,
    /// The expression it tells, by its name.
    pub expression: &'static str,
    pictures: Vec<Pixmap>,
}

/// How many pixels a point of the size may be, and the largest picture of a sheet.
const SCALES: std::ops::RangeInclusive<u32> = 1..=4;
const LARGEST: u32 = 512;

impl Sheet {
    /// The face of a bot's look, by the names it keeps, telling `expression`: `side` px, tuned for
    /// that size as the window's, each px `scale` pixels of the picture.
    pub fn named(
        head: &str,
        colour: &str,
        expression: &str,
        [side, scale]: [u32; 2],
        mouth: bool,
        style: Style,
    ) -> Result<Self, String> {
        let (head, rgb) = head_in(head, colour)?;
        Self::of(head, rgb, expression, [side, scale], mouth, style)
    }

    /// One of the three sailors, whole, telling `expression`.
    pub fn sailor(sailor: Sailor, expression: &str, size: [u32; 2]) -> Result<Self, String> {
        let Look {
            head,
            colour,
            mouth,
            style,
        } = sailor.look();
        let [_, r, g, b] = colour.to_be_bytes();
        Self::of(
            head,
            [r, g, b].map(f64::from),
            expression,
            size,
            mouth,
            style,
        )
    }

    fn of(
        head: Head,
        rgb: Rgb,
        expression: &str,
        [side, scale]: [u32; 2],
        mouth: bool,
        style: Style,
    ) -> Result<Self, String> {
        let expression = expression_of(expression)?;
        drawn_at(side)?;
        let cell = side.saturating_mul(scale);
        if !SCALES.contains(&scale) || cell > LARGEST {
            return Err(format!(
                "a sheet's scale is {} to {}, and its pictures {LARGEST} px at most, not {side} px \
                 at {scale}",
                SCALES.start(),
                SCALES.end()
            ));
        }
        let size = FaceSize::of_side(side as f32);
        let told =
            told(head, rgb, mouth, style, expression, size).ok_or_else(|| no_sheet(expression))?;
        // Two frames may differ by less than a pixel shows: they are one picture.
        let mut pictures: Vec<Pixmap> = Vec::new();
        let mut images = Vec::new();
        for frame in &told.frames {
            let picture = Still::of_drawing(frame, cell).pixels()?;
            let known = pictures.iter().position(|p| p.data() == picture.data());
            images.push(known.unwrap_or(pictures.len()));
            if known.is_none() {
                pictures.push(picture);
            }
        }
        let mut scenes = told.scenes;
        for scene in &mut scenes {
            let mut play = Vec::new();
            for &(frame, ms) in &scene.play {
                stays(&mut play, images[frame], ms);
            }
            scene.play = play;
        }
        Ok(Self {
            cell,
            columns: (pictures.len() as f64).sqrt().ceil() as u32,
            pause: told.pause,
            loops: told.loops,
            scenes,
            expression: expression.name(),
            pictures,
        })
    }

    /// Why `expression` has no sheet, when it is one that has none: its face stays still. One nobody
    /// knows is not told of here.
    pub fn none_for(expression: &str) -> Option<String> {
        let expression = expression_of(expression).ok()?;
        (!TOLD.contains(&expression)).then(|| no_sheet(expression))
    }

    /// How many pictures there are.
    pub fn frames(&self) -> usize {
        self.pictures.len()
    }

    /// The pictures in their grid, transparent around the faces.
    pub fn png(&self) -> Result<Vec<u8>, String> {
        let (cell, columns) = (self.cell as usize, self.columns as usize);
        let rows = self.pictures.len().div_ceil(columns);
        let mut grid = Pixmap::new(self.cell * self.columns, self.cell * rows as u32)
            .ok_or("the sheet is too large")?;
        let line = cell * 4;
        for (i, picture) in self.pictures.iter().enumerate() {
            let left = (i % columns) * line;
            let top = (i / columns) * cell;
            for (y, pixels) in picture.data().chunks(line).enumerate() {
                let at = (top + y) * line * columns + left;
                grid.data_mut()[at..at + line].copy_from_slice(pixels);
            }
        }
        grid.encode_png()
            .map_err(|error| format!("the sheet's PNG: {error}"))
    }
}

fn no_sheet(expression: Expression) -> String {
    format!(
        "{} has no sheet, its face stays still: {} have one",
        expression.name(),
        TOLD.map(Expression::name).join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use flottille_face::{Mark, Temper, Top};

    fn style() -> Style {
        Style {
            top: Top::Cook,
            mark: Mark::RoundGlasses,
            temper: Some(Temper::Lively),
            ..Style::default()
        }
    }

    #[test]
    fn a_sheet_holds_no_frame_twice_and_its_scenes_say_how_long_each_stays() {
        for expression in TOLD.map(Expression::name) {
            let sheet = Sheet::named("dome", "teal", expression, [76, 1], true, style()).unwrap();
            let png = image::load_from_memory(&sheet.png().unwrap())
                .unwrap()
                .to_rgba8();
            let rows = sheet.frames().div_ceil(sheet.columns as usize) as u32;
            assert_eq!(png.dimensions(), (sheet.columns * 76, rows * 76));
            let cell = |i: usize| {
                let (x, y) = (i as u32 % sheet.columns, i as u32 / sheet.columns);
                image::imageops::crop_imm(&png, x * 76, y * 76, 76, 76)
                    .to_image()
                    .into_raw()
            };
            let cells: Vec<_> = (0..sheet.frames()).map(cell).collect();
            for (i, picture) in cells.iter().enumerate() {
                assert!(!cells[..i].contains(picture), "{expression}: {i} twice");
                let mut plays = sheet.scenes.iter().flat_map(|scene| &scene.play);
                assert!(plays.any(|(image, _)| *image == i), "{expression}: {i}");
            }
            assert!(sheet.frames() <= 150, "{expression}");
            // From the resting frame, which `bot face` draws, back to it.
            let rest = Still::named_dressed("dome", "teal", expression, 76, true, style());
            let rest = image::load_from_memory(&rest.unwrap().png().unwrap()).unwrap();
            assert!(cells[0] == rest.to_rgba8().into_raw(), "{expression}");
            for Scene { name, play, .. } in &sheet.scenes {
                assert!(play.iter().all(|(i, ms)| *i < cells.len() && *ms > 0));
                assert!(play.windows(2).all(|two| two[0].0 != two[1].0));
                let ends = [play[0].0, play[play.len() - 1].0];
                assert_eq!(ends, [0, 0], "{expression}: {name}");
            }
        }
    }

    #[test]
    fn the_same_face_gives_the_same_bytes_and_its_scale_more_pixels() {
        let sheet = |size, style| {
            let sheet = Sheet::named("egg", "#1a1a2e", "asking", size, true, style).unwrap();
            (sheet.cell, sheet.png().unwrap(), sheet.scenes)
        };
        let one = sheet([32, 1], style());
        assert!(one == sheet([32, 1], style()));
        assert_eq!(sheet([32, 2], style()).0, 64);
        assert!(one.1 != sheet([32, 1], Style::default()).1);
    }

    #[test]
    fn what_has_no_sheet_is_refused_by_its_name() {
        let refused = |expression, size| {
            Sheet::named("egg", "teal", expression, size, false, Style::default())
                .err()
                .unwrap()
        };
        let said = refused("asleep", [76, 1]);
        assert!(said.contains("asleep") && said.contains("unread"), "{said}");
        assert!(refused("grumpy", [76, 1]).contains("grumpy"));
        assert!(refused("asking", [76, 5]).contains("scale"));
        assert!(refused("asking", [300, 2]).contains("512"));
    }
}
