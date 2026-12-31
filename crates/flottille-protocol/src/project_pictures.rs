//! The picture of a project (`docs/projects.md`, "Its picture"): one shape over a ground, two flat
//! colours, made from the project's name alone. Nothing is stored nor sent: every machine and every
//! client makes the same one, which is why the rule is here.

/// The side of the box the shapes are drawn in.
pub const BOX: f32 = 24.;

/// How round the picture's corners are, in that box.
pub const CORNER: f32 = 5.8;

/// A shape, laid over the ground.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    Halves,
    Slant,
    Square,
    Wedge,
    Quarters,
    Saltire,
    Frame,
}

impl Shape {
    pub const ALL: [Shape; 7] = [
        Shape::Halves,
        Shape::Slant,
        Shape::Square,
        Shape::Wedge,
        Shape::Quarters,
        Shape::Saltire,
        Shape::Frame,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Shape::Halves => "halves",
            Shape::Slant => "slant",
            Shape::Square => "square",
            Shape::Wedge => "wedge",
            Shape::Quarters => "quarters",
            Shape::Saltire => "saltire",
            Shape::Frame => "frame",
        }
    }

    /// Its outline as the path of an SVG in the [`BOX`], filled by the non-zero rule.
    pub fn path(self) -> &'static str {
        match self {
            Shape::Halves => "M0 0h12v24H0z",
            Shape::Slant => "M0 0h24L0 24z",
            Shape::Square => "M7 7h10v10H7z",
            Shape::Wedge => "M0 0l14 12L0 24z",
            Shape::Quarters => "M0 0h12v12H0zM12 12h12v12H12z",
            Shape::Saltire => {
                "M0 0h5.5L12 6.5 18.5 0H24v5.5L17.5 12 24 18.5V24h-5.5L12 17.5 5.5 24H0v-5.5L6.5 12 0 5.5z"
            }
            Shape::Frame => "M0 0h24v24H0zM6 6v12h12V6z",
        }
    }
}

/// `drawn` in the [`BOX`], as an SVG file: in black, for a client that gives it its colour.
fn file(drawn: &str) -> String {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {BOX} {BOX}">{drawn}</svg>"#)
}

/// The shape as an SVG file, cut by the picture's round corners.
pub fn shape_file(shape: Shape) -> String {
    let path = shape.path();
    file(&format!(
        r##"<clipPath id="c"><rect width="{BOX}" height="{BOX}" rx="{CORNER}"/></clipPath><path clip-path="url(#c)" d="{path}" fill="#000"/>"##
    ))
}

/// The thin edge of a picture as an SVG file, so that a client shows it on any ground.
pub fn edge_file() -> String {
    let (at, side) = (EDGE / 2., BOX - EDGE);
    file(&format!(
        r##"<rect x="{at}" y="{at}" width="{side}" height="{side}" rx="{}" fill="none" stroke="#000" stroke-width="{EDGE}"/>"##,
        CORNER - at
    ))
}

/// How thick that edge is, in the [`BOX`].
const EDGE: f32 = 0.8;

/// The colours a shape takes, as `0xrrggbb`.
pub const HUES: [u32; 8] = [
    RED, YELLOW, GREEN, 0x2fa79b, BLUE, 0x8e63e6, 0xd95fa8, 0x7d8894,
];
const RED: u32 = 0xe5534b;
const YELLOW: u32 = 0xe8b931;
const GREEN: u32 = 0x4fae63;
const BLUE: u32 = 0x4a86ea;

/// The two grounds.
pub const LIGHT: u32 = 0xf3eee8;
pub const DARK: u32 = 0x1f2a44;

/// What a project shows: its shape, the shape's colour and the ground's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Picture {
    pub shape: Shape,
    pub over: u32,
    pub under: u32,
}

impl Picture {
    /// Whether one could take it for the flag of a country: two halves of Malta or Algeria,
    /// the quarters of Panama, the saltires of Scotland, of Ireland and of Jamaica, the triangle
    /// at the hoist that several have. Crosses, discs and bands are no shape at all for this.
    pub fn is_like_a_flag(self) -> bool {
        match self.shape {
            Shape::Halves => self.under == LIGHT && [RED, GREEN, BLUE].contains(&self.over),
            Shape::Quarters => self.under == LIGHT && [RED, BLUE].contains(&self.over),
            Shape::Saltire => {
                (self.under == LIGHT && [RED, BLUE].contains(&self.over)) || self.over == YELLOW
            }
            Shape::Wedge => self.under == LIGHT && [RED, BLUE, GREEN].contains(&self.over),
            Shape::Slant | Shape::Square | Shape::Frame => false,
        }
    }
}

/// The picture of the project named `name`, whatever the case it is written in.
pub fn of(name: &str) -> Picture {
    let mut hash = name
        .trim()
        .to_lowercase()
        .bytes()
        .fold(0x811c_9dc5_u32, |hash, byte| {
            (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
        });
    // One letter apart is another picture: the last bits alone would hardly change the first.
    hash ^= hash >> 16;
    hash = hash.wrapping_mul(0x85eb_ca6b);
    hash ^= hash >> 13;
    let of = |at: u32, most: usize| (hash >> at) as usize % most;
    let shape = Shape::ALL[of(0, Shape::ALL.len())];
    let under = if of(24, 3) == 0 { DARK } else { LIGHT };
    let first = of(12, HUES.len());
    (0..HUES.len())
        .map(|next| Picture {
            shape,
            over: HUES[(first + next) % HUES.len()],
            under,
        })
        .find(|picture| !picture.is_like_a_flag())
        .expect("a shape has a colour that makes no flag")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn a_project_has_the_same_picture_on_every_machine_and_on_the_phone() {
        // Written out: a change of the rule would give every project another picture.
        let said = |name: &str| {
            let picture = of(name);
            format!(
                "{} {:06x} {:06x}",
                picture.shape.name(),
                picture.over,
                picture.under
            )
        };
        assert_eq!(said("atlas"), "slant 8e63e6 f3eee8");
        assert_eq!(said("pantry"), "frame 4fae63 f3eee8");
        assert_eq!(said("tidepool"), "saltire 4fae63 f3eee8");
        assert_eq!(said("Été 2026"), "halves 2fa79b f3eee8");
        assert_eq!(of(" Atlas "), of("atlas"));
    }

    #[test]
    fn no_picture_is_one_of_a_country_s_flag() {
        for at in 0..20_000 {
            let picture = of(&format!("project-{at}"));
            assert!(!picture.is_like_a_flag(), "project-{at}: {picture:?}");
        }
    }

    #[test]
    fn the_projects_of_one_person_rarely_look_alike() {
        let mut seen: HashMap<Picture, usize> = HashMap::new();
        for at in 0..1_000 {
            *seen.entry(of(&format!("project-{at}"))).or_default() += 1;
        }
        // Every shape and every colour is given, none much more than another.
        assert!(seen.len() >= 85, "{} pictures", seen.len());
        assert!(seen.values().all(|count| *count <= 60), "{seen:?}");
        for shape in Shape::ALL {
            let of_it: usize = (seen.iter())
                .filter(|(picture, _)| picture.shape == shape)
                .map(|(_, count)| count)
                .sum();
            assert!((90..=200).contains(&of_it), "{shape:?}: {of_it}");
        }
    }
}
