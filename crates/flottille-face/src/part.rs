//! What a new face is chosen from, a part at a time, as the window offers it, and "Surprise me" over
//! those parts. The phone chooses from today's families (`family.rs`) until #2717.

use std::collections::HashSet;

use super::look::{Eyes, Glasses, Hair, Look, Outfit, Style, Top, any, hat_of, without_mouth};
use super::model::Rng;
use super::pieces::NEW_PIECES;
use super::{Head, PALETTE};

/// A part of a face, chosen on its own; the mouth is a switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Top,
    Head,
    Colour,
    Eyes,
    Spacing,
    Lashes,
    Brows,
    Hair,
    HairColour,
    Mark,
    Glasses,
    Beard,
    Outfit,
    Temper,
}

impl Part {
    /// In the order of the form.
    pub const ALL: [Self; 14] = [
        Self::Top,
        Self::Head,
        Self::Colour,
        Self::Eyes,
        Self::Spacing,
        Self::Lashes,
        Self::Brows,
        Self::Hair,
        Self::HairColour,
        Self::Mark,
        Self::Glasses,
        Self::Beard,
        Self::Outfit,
        Self::Temper,
    ];

    /// Its key in a look, and in the ids of the form.
    pub fn key(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Head => "head",
            Self::Colour => "colour",
            Self::Eyes => "eyes",
            Self::Spacing => "spacing",
            Self::Lashes => "lashes",
            Self::Brows => "brows",
            Self::Hair => "hair",
            Self::HairColour => "hair_colour",
            Self::Mark => "mark",
            Self::Glasses => "glasses",
            Self::Beard => "beard",
            Self::Outfit => "outfit",
            Self::Temper => "temper",
        }
    }

    /// The part a look keeps under `key`.
    pub fn of(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|part| part.key() == key)
    }

    /// Its pieces, by the names a look keeps.
    pub fn pieces(self) -> Vec<&'static str> {
        let known = NEW_PIECES.iter().find(|(key, _)| *key == self.key());
        match known {
            Some((_, pieces)) => pieces.to_vec(),
            None => PALETTE.map(|(name, _)| name).to_vec(),
        }
    }

    /// `look` with the piece `at` of it.
    pub fn given(self, mut look: Look, at: usize) -> Look {
        match self {
            Self::Head => look.head = Head::REDRAWN[at],
            Self::Colour => look.colour = PALETTE[at].1,
            _ => look.style.wear(self.key(), self.pieces()[at]),
        }
        look
    }

    /// The piece `look` has; none for a free colour, and for a face with no temper.
    pub fn chosen(self, look: &Look) -> Option<usize> {
        (0..self.pieces().len()).find(|at| self.given(*look, *at) == *look)
    }

    /// `look` with this part as `from` has it.
    fn taken(self, mut look: Look, from: &Look) -> Look {
        match self {
            Self::Head => look.head = from.head,
            Self::Colour => look.colour = from.colour,
            Self::Temper => look.style.temper = from.style.temper,
            _ => {
                if let Some(piece) = from.style.worn(self.key()) {
                    look.style.wear(self.key(), piece);
                }
            }
        }
        look
    }

    /// What its pieces are drawn on: the whole bot, but for what would hide them, the hat over its hair
    /// and the glasses over its eyes.
    pub fn ground(self, mut look: Look) -> Look {
        match self {
            Self::Hair => look.style.top = Top::None,
            Self::Eyes | Self::Spacing | Self::Lashes | Self::Brows => {
                look.style.glasses = Glasses::None;
            }
            _ => {}
        }
        // Its own is each piece's: a choice in it draws none of them again.
        self.given(look, 0)
    }

    /// Its pieces in the order they are drawn: the hat suggested first.
    pub fn order(self, hat: Option<Top>) -> Vec<usize> {
        let pieces = self.pieces();
        let mut order: Vec<usize> = (0..pieces.len()).collect();
        let first = hat.and_then(|hat| pieces.iter().position(|piece| *piece == hat.name()));
        if let Some(first) = first.filter(|_| self == Self::Top) {
            order.remove(first);
            order.insert(0, first);
        }
        order
    }
}

/// The parts "Surprise me" leaves as they are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kept([bool; Part::ALL.len()]);

impl Kept {
    pub fn these(parts: impl IntoIterator<Item = Part>) -> Self {
        let mut kept = Self::default();
        parts.into_iter().for_each(|part| kept.keep(part));
        kept
    }

    pub fn has(&self, part: Part) -> bool {
        self.0[part as usize]
    }

    pub fn keep(&mut self, part: Part) {
        self.0[part as usize] = true;
    }

    /// Keeps it when it did not, and the other way round.
    pub fn turn(&mut self, part: Part) {
        self.0[part as usize] ^= true;
    }
}

/// The hat of a new face a role suggests: the one of [`hat_of`], or its heir when it has one.
pub fn hat_for(role: &str) -> Option<Top> {
    let was = hat_of(role)?.name();
    let top = Style::redrawn(|family| (family == "top").then_some(was)).top;
    top.is_new_hat().then_some(top)
}

/// Under this far apart, two faces are taken for one another.
const ALIKE: f64 = 3.0;

/// How far two faces are told apart: their colour, their head, what they wear.
fn apart(a: &Look, b: &Look) -> f64 {
    let (x, y) = (a.style, b.style);
    [
        (a.head != b.head, 1.5),
        (a.colour != b.colour, 2.0),
        (x.top != y.top, 2.5),
        (x.hair != y.hair, 1.5),
        (x.hair_colour != y.hair_colour, 0.5),
        (x.outfit != y.outfit, 1.5),
        (x.glasses != y.glasses, 1.0),
        (x.beard != y.beard, 1.0),
        (x.mark != y.mark, 1.0),
        (x.eyes != y.eyes, 0.8),
        (x.temper != y.temper, 0.6),
    ]
    .into_iter()
    .map(|(differ, by)| if differ { by } else { 0.0 })
    .sum()
}

/// What a face has that another does too costs, so that a row of bots uses everything before it
/// repeats one.
fn repeats(a: &Look, b: &Look) -> f64 {
    let (x, y) = (a.style, b.style);
    [
        (x.top != Top::None && x.top == y.top, 3.0),
        (x.outfit != Outfit::None && x.outfit == y.outfit, 1.5),
        (x.eyes == y.eyes, 0.6),
        (a.head == b.head, 1.0),
    ]
    .into_iter()
    .map(|(same, by)| if same { by } else { 0.0 })
    .sum()
}

/// "Surprise me", for one bot whose look is being chosen: each press gives another look, which it
/// never gave, unlike the faces that are there. One in three is plain: a head and its eyes.
#[derive(Clone, Debug)]
pub struct Shuffle {
    rand: Rng,
    /// What was shown, the mouth aside: a look without its mouth is the same one.
    seen: HashSet<Look>,
    /// The role the hat was suggested for, how many presses came since, and the one that gives it.
    role: Option<String>,
    press: usize,
    turn: usize,
}

impl Shuffle {
    /// `seed` is the chance of it: the same seed, the same surprises.
    pub fn new(seed: u32) -> Self {
        Self {
            rand: Rng::new(seed),
            seen: HashSet::new(),
            role: None,
            press: 0,
            turn: 0,
        }
    }

    /// Another look than `look`, with what is `kept` left as it is, unlike each of `others`. The hat
    /// that `role` suggests comes at the first, the second or the third press after it is written.
    /// `None` when nothing new is left with what is kept.
    pub fn next(&mut self, look: &Look, kept: Kept, others: &[Look], role: &str) -> Option<Look> {
        self.seen.insert(without_mouth(look));
        if self.role.as_deref() != Some(role) {
            self.role = Some(role.to_owned());
            self.press = 0;
            self.turn = 1 + (self.rand.next() * 3.0) as usize;
        }
        self.press += 1;
        let hat = hat_for(role).filter(|_| self.press == self.turn);
        let plain = self.rand.next() < 1.0 / 3.0 && hat.is_none();
        // With what is kept, that hat or a plain face may give nothing new.
        let ways = [(hat, plain), (None, false)];
        for (hat, plain) in ways {
            // Unlike what is on the screen too: of three, the farthest from it.
            let drawn = (0..3).filter_map(|_| self.draw(look, kept, others, hat, plain));
            let far = drawn.max_by(|a, b| apart(a, look).total_cmp(&apart(b, look)));
            if let Some(next) = far {
                self.seen.insert(without_mouth(&next));
                return Some(next);
            }
        }
        None
    }

    /// The most unlike `others` of two dozen looks.
    fn draw(
        &mut self,
        base: &Look,
        kept: Kept,
        others: &[Look],
        hat: Option<Top>,
        plain: bool,
    ) -> Option<Look> {
        let (mut best, mut good) = (None, 0);
        for _ in 0..400 {
            if good == 24 {
                break;
            }
            let drawn = one(&mut self.rand, hat, plain);
            let free = Part::ALL.into_iter().filter(|part| !kept.has(*part));
            let look = free.fold(*base, |look, part| part.taken(look, &drawn));
            let far = others.iter().map(|other| apart(&look, other));
            let near = far.fold(9.0, f64::min);
            if near < ALIKE || self.seen.contains(&without_mouth(&look)) {
                continue;
            }
            good += 1;
            let again: f64 = others.iter().map(|other| repeats(&look, other)).sum();
            let score = near * 0.4 - again + self.rand.next() * 4.0;
            if best.is_none_or(|(_, top)| score > top) {
                best = Some((look, score));
            }
        }
        best.map(|(look, _)| look)
    }
}

/// A look drawn by chance: with `hat` when there is one, else a hat one time in two; one or two things
/// more, never all of them, so that it is still read at 22 px. A `plain` one wears nothing.
fn one(r: &mut Rng, hat: Option<Top>, plain: bool) -> Look {
    const EYES: [Eyes; 10] = [
        Eyes::Tall,
        Eyes::Tall,
        Eyes::Tall,
        Eyes::Round,
        Eyes::Round,
        Eyes::Round,
        Eyes::Calm,
        Eyes::Calm,
        Eyes::Half,
        Eyes::Sleepy,
    ];
    let mut style = Style {
        eyes: any(r, &EYES),
        lashes: r.next() < 0.25,
        ..Style::default()
    };
    let pieces = |part: Part| -> Vec<&'static str> {
        let mut pieces = part.pieces();
        pieces.retain(|piece| *piece != "none");
        pieces
    };
    let put = |style: &mut Style, r: &mut Rng, part: Part| {
        style.wear(part.key(), any(r, &pieces(part)));
    };
    put(&mut style, r, Part::Temper);
    put(&mut style, r, Part::HairColour);
    let look = |style, r: &mut Rng| Look {
        head: any(r, &Head::REDRAWN),
        colour: any(r, &PALETTE).1,
        mouth: false,
        style,
    };
    if plain {
        return look(style, r);
    }
    let own = [Top::Cat, Top::Bear, Top::Antenna, Top::Sprout];
    style.top = match hat {
        Some(hat) => hat,
        None if r.next() < 0.5 => {
            let hats = pieces(Part::Top).into_iter().filter_map(Top::piece);
            any(r, &hats.filter(|top| top.is_new_hat()).collect::<Vec<_>>())
        }
        None if r.next() < 0.2 => any(r, &own),
        None => Top::None,
    };
    if !own.contains(&style.top) && r.next() < 0.6 {
        match style.top {
            Top::None => put(&mut style, r, Part::Hair),
            _ => style.hair = any(r, &[Hair::Short, Hair::Fringe, Hair::Shaved]),
        }
    }
    let more = [
        Part::Outfit,
        Part::Glasses,
        Part::Beard,
        Part::Mark,
        Part::Brows,
    ];
    let first = any(r, &more);
    let second = any(r, &more);
    let twice = r.next() < 0.4;
    let round_the_mouth = |part| matches!(part, Part::Beard | Part::Mark);
    let both = round_the_mouth(first) && round_the_mouth(second);
    let parts = [Some(first), (twice && !both).then_some(second)];
    for part in parts.into_iter().flatten() {
        match part {
            Part::Beard if style.lashes => {}
            // Whiskers and a muzzle go with ears.
            Part::Mark if !matches!(style.top, Top::Cat | Top::Bear) => {}
            part => put(&mut style, r, part),
        }
    }
    look(style, r)
}

#[cfg(test)]
mod tests {
    use super::super::look::{Beard, HairColour, Mark, Spacing, Temper};
    use super::*;

    const PLAIN: Look = Look {
        head: Head::Squircle,
        colour: 0x39c5bb,
        mouth: true,
        style: Style {
            eyes: Eyes::Round,
            top: Top::None,
            mark: Mark::None,
            spacing: Spacing::Normal,
            lashes: false,
            brows: false,
            hair: Hair::None,
            hair_colour: HairColour::Brown,
            glasses: Glasses::None,
            beard: Beard::None,
            outfit: Outfit::None,
            temper: Some(Temper::Calm),
        },
    };

    fn others() -> Vec<Look> {
        let look = |head, colour, top| Look {
            head,
            colour,
            style: Style { top, ..PLAIN.style },
            ..PLAIN
        };
        vec![
            look(Head::Dome, 0xa371f7, Top::Cat),
            look(Head::Pill, 0xf0883e, Top::None),
            look(Head::Tv, 0x4f8cf7, Top::Builder),
        ]
    }

    #[test]
    fn a_surprise_is_made_of_the_new_pieces_never_twice_nor_a_twin() {
        let (mut plain, mut all) = (0, 0);
        for seed in 0..20 {
            let (mut shuffle, mut look) = (Shuffle::new(seed), PLAIN);
            let mut seen = HashSet::from([without_mouth(&look)]);
            for _ in 0..60 {
                look = (shuffle.next(&look, Kept::default(), &others(), "")).unwrap();
                assert!(seen.insert(without_mouth(&look)), "given twice: {look:?}");
                assert!(look.mouth, "the mouth is no part of it");
                for part in Part::ALL {
                    assert!(part.chosen(&look).is_some(), "{part:?}: {look:?}");
                }
                for other in others() {
                    assert!(apart(&look, &other) >= ALIKE, "{look:?} for {other:?}");
                }
                let bare = Style {
                    eyes: look.style.eyes,
                    lashes: look.style.lashes,
                    hair_colour: look.style.hair_colour,
                    temper: look.style.temper,
                    ..Style::default()
                };
                plain += usize::from(look.style == bare);
                all += 1;
            }
        }
        let share = f64::from(plain as u32) / f64::from(all as u32);
        assert!((0.25..0.55).contains(&share), "plain: {share}");
    }

    #[test]
    fn each_piece_is_drawn_on_the_whole_bot_less_what_would_hide_it() {
        let dressed = Look {
            style: Style {
                top: Top::Cook,
                glasses: Glasses::Round,
                outfit: Outfit::Apron,
                temper: Some(Temper::Shy),
                ..PLAIN.style
            },
            ..PLAIN
        };
        for part in Part::ALL {
            let style = part.given(part.ground(dressed), 1).style;
            let hides_hair = part == Part::Hair;
            let over_eyes = [Part::Eyes, Part::Spacing, Part::Lashes, Part::Brows].contains(&part);
            if part != Part::Top {
                assert_eq!(style.top == Top::Cook, !hides_hair, "{part:?}");
            }
            if part != Part::Glasses {
                assert_eq!(style.glasses == Glasses::Round, !over_eyes, "{part:?}");
            }
            if part != Part::Outfit {
                assert_eq!(style.outfit, Outfit::Apron, "{part:?}");
            }
            if part != Part::Temper {
                assert_eq!(style.temper, Some(Temper::Shy), "{part:?}");
            }
        }
    }

    #[test]
    fn a_surprise_keeps_what_is_kept() {
        for part in Part::ALL {
            let (mut shuffle, mut look) = (Shuffle::new(3), PLAIN);
            for _ in 0..30 {
                let next = shuffle.next(&look, Kept::these([part]), &[], "Keeps the recipes");
                look = next.unwrap();
                assert_eq!(part.chosen(&look), part.chosen(&PLAIN), "{part:?}");
            }
        }
        let all = Kept::these(Part::ALL);
        assert_eq!(Shuffle::new(1).next(&PLAIN, all, &[], ""), None);
    }

    #[test]
    fn the_hat_of_the_role_is_one_of_the_new_ones() {
        for (role, hat) in [
            ("Keeps the piano app", Some(Top::Musician)),
            ("Fixes bugs", Some(Top::Reporter)),
            ("Plans my workout", Some(Top::Cap)),
            ("Finds a puzzle a day", Some(Top::Beanie)),
            // Its hat of before has no heir.
            ("Checks that backups are done", None),
            ("Answers questions", None),
        ] {
            assert_eq!(hat_for(role), hat, "{role}");
        }
        for seed in 0..30 {
            let (mut shuffle, mut look) = (Shuffle::new(seed), PLAIN);
            let worn = [0; 3].map(|_| {
                let next = shuffle.next(&look, Kept::default(), &others(), "Keeps the piano app");
                look = next.unwrap();
                look.style.top
            });
            assert!(worn.contains(&Top::Musician), "{worn:?}");
        }
    }
}
