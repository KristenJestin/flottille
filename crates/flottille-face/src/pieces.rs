//! The pieces of the bots' new faces, as names: a bot's look keeps them, and the window draws them
//! (`worn/redrawn.rs`). A piece that is one of before drawn again has its name.

/// The families of the new faces, by the key a look keeps each under, with their pieces. The
/// colours are those of today ([`super::PALETTE`]).
pub const NEW_PIECES: [(&str, &[&str]); 13] = [
    (
        "head",
        &[
            "circle",
            "squircle",
            "tv",
            "eared",
            "pill",
            "tall-pill",
            "dome",
            "egg",
            "hexagon",
        ],
    ),
    ("eyes", &["tall", "round", "calm", "half", "sleepy"]),
    // How far apart the eyes are.
    ("spacing", &["close", "normal", "wide"]),
    ("lashes", &["none", "lashes"]),
    ("brows", &["none", "brows"]),
    (
        "hair",
        &["none", "shaved", "short", "fringe", "tied-back", "curls"],
    ),
    // Of the hair, the beard and the brows.
    ("hair_colour", &["black", "brown", "red", "blond", "grey"]),
    (
        "top",
        &[
            "none",
            "white-cap",
            "sailor",
            "captain",
            "oilskin-hood",
            "oilskin",
            "builder",
            "musician",
            "cook",
            "banker",
            "reporter",
            "painter",
            "gardener",
            "shopkeeper",
            "student",
            "scientist",
            "cap",
            "beanie",
            "cat",
            "bear",
            "antenna",
            "sprout",
        ],
    ),
    ("mark", &["none", "whiskers", "muzzle"]),
    ("glasses", &["none", "round", "square"]),
    ("beard", &["none", "stubble", "short"]),
    (
        "outfit",
        &[
            "none",
            "jersey",
            "shirt-and-tie",
            "roll-neck",
            "neckerchief",
            "watch-jacket",
            "apron",
            "sailor-jumper",
        ],
    ),
    (
        "temper",
        &[
            "calm", "lively", "dreamy", "shy", "proud", "grumpy", "gloomy",
        ],
    ),
];

/// A piece of today, by its family and its name, and the new ones nearest to it, each by its family
/// and its name: none when it has no heir.
pub type Moved = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
);

/// What the face of a bot that exists becomes (#2695): the same thing drawn again, else the same
/// idea, else nothing. A family no piece names takes its default: normal spacing, brown hair, none
/// of the rest. The colours and the tempers stay as they are.
pub const MOVED: [Moved; 82] = [
    ("head", "squircle", &[("head", "squircle")]),
    ("head", "dome", &[("head", "dome")]),
    ("head", "pill", &[("head", "pill")]),
    ("head", "circle", &[("head", "circle")]),
    ("head", "hexagon", &[("head", "hexagon")]),
    ("head", "tv", &[("head", "tv")]),
    ("head", "bean", &[("head", "pill")]),
    ("head", "egg", &[("head", "egg")]),
    ("head", "eared", &[("head", "eared")]),
    ("head", "cloud", &[("head", "circle")]),
    ("eyes", "round", &[("eyes", "round")]),
    ("eyes", "tall", &[("eyes", "tall")]),
    ("eyes", "dots", &[("eyes", "round")]),
    ("eyes", "glossy", &[("eyes", "round")]),
    (
        "eyes",
        "close-set",
        &[("eyes", "calm"), ("spacing", "close")],
    ),
    (
        "eyes",
        "wide-set",
        &[("eyes", "round"), ("spacing", "wide")],
    ),
    ("eyes", "sleepy", &[("eyes", "sleepy")]),
    ("eyes", "almond", &[("eyes", "calm")]),
    ("eyes", "square", &[("eyes", "calm")]),
    ("eyes", "lashes", &[("eyes", "round"), ("lashes", "lashes")]),
    ("eyes", "iris", &[("eyes", "round")]),
    ("eyes", "mismatched", &[("eyes", "round")]),
    ("eyes", "far-sighted", &[("eyes", "half")]),
    ("top", "none", &[("top", "none")]),
    ("top", "cat", &[("top", "cat")]),
    ("top", "bear", &[("top", "bear")]),
    ("top", "rabbit", &[("top", "cat")]),
    ("top", "floppy", &[("top", "bear")]),
    ("top", "antenna", &[("top", "antenna")]),
    ("top", "sprout", &[("top", "sprout")]),
    ("top", "leaves", &[("top", "sprout")]),
    ("top", "flower", &[("top", "sprout")]),
    ("top", "fringe", &[("hair", "fringe")]),
    ("top", "mohawk", &[("hair", "short")]),
    ("top", "bun", &[("hair", "tied-back")]),
    ("top", "beanie", &[("top", "beanie")]),
    ("top", "mushroom", &[("top", "beanie")]),
    ("top", "musician", &[("top", "musician")]),
    ("top", "builder", &[("top", "builder")]),
    ("top", "cook", &[("top", "cook")]),
    ("top", "painter", &[("top", "painter")]),
    ("top", "gardener", &[("top", "gardener")]),
    ("top", "scientist", &[("top", "scientist")]),
    ("top", "student", &[("top", "student")]),
    ("top", "detective", &[("top", "reporter")]),
    ("top", "captain", &[("top", "captain")]),
    ("top", "pilot", &[("top", "captain")]),
    ("top", "astronaut", &[]),
    ("top", "doctor", &[]),
    ("top", "athlete", &[("top", "cap")]),
    ("top", "banker", &[("top", "banker")]),
    ("top", "shopkeeper", &[("top", "shopkeeper")]),
    ("top", "reporter", &[("top", "reporter")]),
    ("top", "knight", &[]),
    ("top", "wizard", &[]),
    ("top", "jester", &[("top", "beanie")]),
    ("top", "pirate", &[("top", "captain")]),
    ("top", "crown", &[("top", "captain")]),
    ("top", "sailor", &[("top", "sailor")]),
    ("top", "white-cap", &[("top", "white-cap")]),
    ("top", "oilskin", &[("top", "oilskin")]),
    ("mark", "none", &[("mark", "none")]),
    ("mark", "patch", &[]),
    ("mark", "mask", &[]),
    ("mark", "chin", &[]),
    ("mark", "half", &[]),
    ("mark", "muzzle", &[("mark", "muzzle")]),
    ("mark", "round-glasses", &[("glasses", "round")]),
    ("mark", "square-glasses", &[("glasses", "square")]),
    ("mark", "cheeks", &[]),
    ("mark", "freckles", &[]),
    ("mark", "paint", &[]),
    ("mark", "stripes", &[]),
    ("mark", "spot", &[]),
    ("mark", "brows", &[("brows", "brows")]),
    ("mark", "moustache", &[("beard", "short")]),
    ("mark", "whiskers", &[("mark", "whiskers")]),
    (
        "mark",
        "sea-beard",
        &[("beard", "short"), ("hair_colour", "grey")],
    ),
    ("mark", "stubble", &[("beard", "stubble")]),
    ("mark", "sunburn", &[]),
    ("mark", "jersey", &[("outfit", "jersey")]),
    ("mark", "neckerchief", &[("outfit", "neckerchief")]),
];

/// What a look `said` of each family, by its name there, as the new faces have it: each family of
/// [`NEW_PIECES`] it says something of, with its piece. One of before is the nearest new one; what is
/// said of a family of the new ones' own comes before what a piece of before gives it. A name of a
/// later version is left out.
pub fn redrawn<'a>(said: impl Fn(&str) -> Option<&'a str>) -> Vec<(&'static str, &'static str)> {
    let mut out: Vec<(&'static str, &'static str)> = Vec::new();
    let mut put = |family: &'static str, piece: &'static str| {
        out.retain(|(had, _)| *had != family);
        out.push((family, piece));
    };
    for family in ["head", "eyes", "top", "mark"] {
        let name = said(family);
        let was = MOVED
            .iter()
            .find(|(of, piece, _)| *of == family && Some(*piece) == name);
        for (family, piece) in was.map_or(&[][..], |(_, _, becomes)| becomes) {
            put(family, piece);
        }
    }
    for (family, pieces) in NEW_PIECES {
        let name = said(family);
        if let Some(piece) = pieces.iter().find(|piece| Some(**piece) == name) {
            put(family, piece);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Eyes, Head, Mark, Temper, Top};

    fn pieces(family: &str) -> &'static [&'static str] {
        let (_, pieces) = NEW_PIECES.iter().find(|(key, _)| *key == family).unwrap();
        pieces
    }

    #[test]
    fn every_new_piece_has_a_name() {
        let count = |family: &str| {
            let names = pieces(family).iter();
            names.filter(|name| **name != "none").count()
        };
        for (family, said) in [
            ("head", 9),
            ("eyes", 5),
            ("spacing", 3),
            ("lashes", 1),
            ("brows", 1),
            ("hair", 5),
            ("hair_colour", 5),
            // Seventeen hats, two pairs of ears, the antenna and the sprout.
            ("top", 21),
            ("mark", 2),
            ("glasses", 2),
            ("beard", 2),
            ("outfit", 7),
            ("temper", 7),
        ] {
            assert_eq!(count(family), said, "{family}");
        }
        for (family, names) in NEW_PIECES {
            for (i, name) in names.iter().enumerate() {
                assert!(!names[..i].contains(name), "{family}: {name} twice");
                let plain = |c: char| c.is_ascii_lowercase() || c == '-';
                assert!(name.chars().all(plain), "{family}: {name}");
            }
        }
    }

    #[test]
    fn no_piece_of_today_is_missing_from_the_table() {
        let today = [
            ("head", Head::ALL.map(Head::name).to_vec()),
            ("eyes", Eyes::ALL.iter().map(|eyes| eyes.name()).collect()),
            ("top", Top::ALL.iter().map(|top| top.name()).collect()),
            ("mark", Mark::ALL.iter().map(|mark| mark.name()).collect()),
        ];
        let all: Vec<_> = (today.iter())
            .flat_map(|(family, names)| names.iter().map(move |name| (*family, *name)))
            .collect();
        assert_eq!(MOVED.map(|(family, name, _)| (family, name)).to_vec(), all);
        for (family, name, becomes) in MOVED {
            for (to, piece) in becomes {
                assert!(pieces(to).contains(piece), "{family} {name}: {to} {piece}");
            }
            // Drawn again, it keeps its name; a head and eyes always have an heir.
            if pieces(family).contains(&name) {
                assert_eq!(becomes, [(family, name)], "{family} {name}");
            }
            if ["head", "eyes"].contains(&family) {
                assert_eq!(becomes[0].0, family, "{name}");
            }
        }
        for temper in Temper::ALL {
            assert!(pieces("temper").contains(&temper.name()), "{temper:?}");
        }
    }
}
