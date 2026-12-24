//! What tells one bot from another: its head, its colour, its eyes, what is on its head, its mark
//! and its temper. Who it is, never what it does.
//!
//! Each family's values have a name in lower case, which a bot's look keeps: a name never changes.
//! "Surprise me" ([`Surprise`]) and the hat of a role ([`hat_of`]) are here, so that the window and
//! the phone draw and suggest the same. Their rules and numbers are the prototype's.

use std::collections::HashSet;

use super::model::Rng;
use super::{Head, PALETTE};

/// A family: its values, each with its name.
macro_rules! family {
    ($(#[$doc:meta])* $family:ident { $($(#[$about:meta])* $value:ident $name:literal,)* }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
        pub enum $family {
            #[default]
            $($(#[$about])* $value,)*
        }

        impl $family {
            pub const ALL: &'static [Self] = &[$(Self::$value,)*];

            /// Its name, in lower case, as a bot's look keeps it.
            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$value => $name,)*
                }
            }

            /// The one of this name.
            pub fn named(name: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|value| value.name() == name)
            }
        }
    };
}

family! {
    /// The eyes, which every expression keeps.
    Eyes {
        Round "round",
        /// Upright ovals.
        Tall "tall",
        /// Two beads.
        Dots "dots",
        /// Large, with a big light in each.
        Glossy "glossy",
        /// Side by side in the middle.
        Close "close",
        /// At the edges, a little low.
        Apart "apart",
        /// A heavy lid in every expression, which lifts in those that look at you.
        Sleepy "sleepy",
        /// Pointed, the outer corner up.
        Almond "almond",
        /// Two soft squares.
        Square "square",
        /// Two lashes at each outer corner.
        Lashes "lashes",
        /// A coloured iris.
        Iris "iris",
        /// A small one and a large one.
        Odd "odd",
    }
}

family! {
    /// What is on the head: one thing, of its own or a hat.
    Top {
        /// Nothing.
        None "none",
        Cat "cat",
        Bear "bear",
        Rabbit "rabbit",
        Floppy "floppy",
        Antenna "antenna",
        Sprout "sprout",
        /// A crown of leaves.
        Leaves "leaves",
        Flower "flower",
        Fringe "fringe",
        Mohawk "mohawk",
        Bun "bun",
        /// A beanie.
        Cap "cap",
        Mushroom "mushroom",
        // Hats: they make one think of someone.
        Musician "musician",
        Builder "builder",
        Cook "cook",
        Painter "painter",
        Gardener "gardener",
        Scientist "scientist",
        Student "student",
        Detective "detective",
        Captain "captain",
        Pilot "pilot",
        Astronaut "astronaut",
        Doctor "doctor",
        Athlete "athlete",
        Banker "banker",
        Shopkeeper "shopkeeper",
        Reporter "reporter",
        Knight "knight",
        Wizard "wizard",
        Jester "jester",
        Pirate "pirate",
        /// A crown.
        Royal "royal",
    }
}

family! {
    /// What the face is marked with, under its eyes and its mouth.
    Mark {
        /// Nothing.
        None "none",
        /// A pale patch around one eye.
        Patch "patch",
        /// A pale band behind the eyes.
        Mask "mask",
        Chin "chin",
        /// One side pale.
        Half "half",
        Muzzle "muzzle",
        /// Round glasses.
        Glasses "glasses",
        /// Square glasses.
        Square "square",
        Cheeks "cheeks",
        Freckles "freckles",
        /// A dab of paint.
        Paint "paint",
        Stripes "stripes",
        Spot "spot",
        Brows "brows",
        Moustache "moustache",
        Whiskers "whiskers",
    }
}

family! {
    /// Its habits at rest and at work: its acts, their pace, its posture.
    Temper {
        Calm "calm",
        Lively "lively",
        Dreamy "dreamy",
        Shy "shy",
        Proud "proud",
        Grumpy "grumpy",
    }
}

/// What a face has beside its head, its colour and its mouth. The default has none of it: round
/// eyes, nothing worn, no temper.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Style {
    pub eyes: Eyes,
    pub top: Top,
    pub mark: Mark,
    pub temper: Option<Temper>,
}

impl Style {
    /// The one of these names, as a bot's look keeps them: a name that is missing, or of a later
    /// version, draws nothing in its place.
    pub fn named(
        eyes: Option<&str>,
        top: Option<&str>,
        mark: Option<&str>,
        temper: Option<&str>,
    ) -> Self {
        Self {
            eyes: eyes.and_then(Eyes::named).unwrap_or_default(),
            top: top.and_then(Top::named).unwrap_or_default(),
            mark: mark.and_then(Mark::named).unwrap_or_default(),
            temper: temper.and_then(Temper::named),
        }
    }
}

impl Top {
    /// Whether it is a hat, which a role may suggest.
    pub fn is_hat(self) -> bool {
        !words(self).is_empty()
    }

    /// Two things of one family look alike from afar.
    fn family(self) -> u8 {
        match self {
            // Two plants, two heads of hair, two soft hats.
            Self::Sprout | Self::Leaves => 0,
            Self::Fringe | Self::Bun => 1,
            Self::Cap | Self::Mushroom => 2,
            other => 3 + other as u8,
        }
    }
}

impl Mark {
    /// Two marks of one family look alike from afar.
    fn family(self) -> u8 {
        match self {
            Self::Patch | Self::Mask => 0,
            Self::Chin | Self::Muzzle => 1,
            Self::Glasses | Self::Square => 2,
            Self::Cheeks | Self::Freckles => 3,
            other => 4 + other as u8,
        }
    }
}

// ── The hat of a role ──────────────────────────────────────────────────────────────────────────

/// What a role is searched for, for each hat, in English and in French, with no accent: the start
/// of a word is enough, but for one of three letters or less, which is whole.
fn words(top: Top) -> &'static str {
    match top {
        Top::Musician => {
            "music piano song audio sound podcast guitar playlist radio concert musi son chanson \
             partition"
        }
        Top::Builder => {
            "build site construction works repair house home renovation plumb electric chantier \
             travaux maison batiment brico"
        }
        Top::Cook => "recipe cook food kitchen menu meal restaurant bak recette cuisine repas plat",
        Top::Painter => {
            "paint draw design art photo picture image colour color icon logo galler dessin peint \
             illustr"
        }
        Top::Gardener => {
            "garden plant flower seed farm weather tree vegetable harvest jardin fleur potager \
             meteo ferme"
        }
        Top::Scientist => {
            "data science research lab experiment statistic analys measure model chart donnee \
             recherche mesure"
        }
        Top::Student => {
            "school course lesson student exam learn teach class university quiz ecole cours \
             eleve etudi devoir"
        }
        Top::Detective => {
            "bug search find trace debug audit investigat log issue cherche enquete recherch"
        }
        Top::Captain => {
            "fleet server deploy boat ship sea release harbour infrastructure cluster flotte \
             serveur bateau mer"
        }
        Top::Pilot => {
            "travel trip flight map journey plane itinerar holiday tour hotel voyage carte vol \
             vacance trajet"
        }
        Top::Astronaut => {
            "space rocket launch star planet moon satellite orbit espace fusee etoile lune"
        }
        Top::Doctor => "health medic doctor care patient hospital sleep pharma sante soin medec",
        Top::Athlete => {
            "sport run train fitness match team race bike football gym workout marathon jog pied \
             courir velo entrain"
        }
        Top::Banker => {
            "budget money bank invoice account tax expense price finance payment argent banque \
             facture compta impot depense"
        }
        Top::Shopkeeper => {
            "shop store order stock cart product sell customer market delivery boutique commande \
             vente magasin client"
        }
        Top::Reporter => {
            "writ blog news article journal book text newsletter document story ecri livre redact"
        }
        Top::Knight => {
            "secur password vault guard protect backup firewall access key secret sauvegarde \
             protec"
        }
        Top::Wizard => "automat script magic tool workflow assistant bot generat macro outil magi",
        Top::Jester => "game play puzzle joke fun quiz card toy level jeu jouer blague",
        Top::Pirate => "pirate treasure adventure island download torrent tresor aventure ile",
        Top::Royal => {
            "lead manage chief coordinat orchestrat supervis boss dirige chef pilote coordonn"
        }
        _ => "",
    }
}

/// A letter without its accent, for those that English and its neighbours write.
fn bare(c: char) -> Option<char> {
    Some(match c {
        'a'..='z' | '0'..='9' => c,
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ñ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'ý' | 'ÿ' => 'y',
        _ => return None,
    })
}

/// The hat a role suggests: the one with the most of its words found in it, the longest first; none
/// when nothing is found. No model is asked.
pub fn hat_of(role: &str) -> Option<Top> {
    // An accent may be a character of its own, after its letter.
    let role: String = role
        .to_lowercase()
        .chars()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(|c| bare(c).unwrap_or(' '))
        .collect();
    let mut best = (None, 0.0);
    for &top in Top::ALL {
        let mut score = 0.0;
        for said in role.split_whitespace() {
            let found = words(top)
                .split(' ')
                .filter(|word| !word.is_empty())
                .filter(|word| match said.strip_prefix(word) {
                    Some(rest) => word.len() >= 4 || rest.is_empty() || rest == "s",
                    None => false,
                })
                .map(str::len)
                .max();
            score += found.map_or(0.0, |len| 1.0 + len as f64 / 20.0);
        }
        if score > best.1 {
            best = (Some(top), score);
        }
    }
    best.0
}

// ── Surprise me ────────────────────────────────────────────────────────────────────────────────

/// The whole look of a face. Its colour is the shade it is drawn in (`0xrrggbb`): one of
/// [`PALETTE`]'s, or a free colour's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Look {
    pub head: Head,
    pub colour: u32,
    pub mouth: bool,
    pub style: Style,
}

/// The families "Surprise me" leaves as they are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Locked {
    pub head: bool,
    pub colour: bool,
    pub eyes: bool,
    pub top: bool,
    pub mark: bool,
    pub temper: bool,
}

/// A thing on the head and the mark that goes with it: the first is seen first, the mark stays
/// small beside it.
const PAIRS: [(Top, Mark); 21] = [
    (Top::Cat, Mark::Whiskers),
    (Top::Cat, Mark::Stripes),
    (Top::Bear, Mark::Muzzle),
    (Top::Bear, Mark::Glasses),
    (Top::Rabbit, Mark::Cheeks),
    (Top::Rabbit, Mark::Spot),
    (Top::Floppy, Mark::Patch),
    (Top::Floppy, Mark::Muzzle),
    (Top::Antenna, Mark::Square),
    (Top::Antenna, Mark::Half),
    (Top::Sprout, Mark::Freckles),
    (Top::Leaves, Mark::Freckles),
    (Top::Flower, Mark::Freckles),
    (Top::Flower, Mark::Cheeks),
    (Top::Fringe, Mark::Cheeks),
    (Top::Fringe, Mark::Square),
    (Top::Mohawk, Mark::Brows),
    (Top::Mohawk, Mark::Square),
    (Top::Bun, Mark::Glasses),
    (Top::Cap, Mark::Freckles),
    (Top::Mushroom, Mark::Cheeks),
];

/// The marks that stay readable under a hat.
const SMALL_MARKS: [Mark; 8] = [
    Mark::Glasses,
    Mark::Square,
    Mark::Cheeks,
    Mark::Freckles,
    Mark::Paint,
    Mark::Brows,
    Mark::Moustache,
    Mark::Chin,
];

/// Eyes that look alike from afar.
const NEAR_EYES: [&[Eyes]; 5] = [
    &[Eyes::Round, Eyes::Lashes, Eyes::Almond, Eyes::Glossy],
    &[Eyes::Dots, Eyes::Apart],
    &[Eyes::Tall, Eyes::Close],
    &[Eyes::Glossy, Eyes::Iris],
    &[Eyes::Round, Eyes::Square],
];

/// Too much on one face at 22 px: never drawn together while something else is left. By hand,
/// everything is allowed.
fn crowded(look: &Look) -> bool {
    let Style {
        eyes, top, mark, ..
    } = look.style;
    let glasses = matches!(mark, Mark::Glasses | Mark::Square);
    match eyes {
        Eyes::Glossy | Eyes::Close | Eyes::Apart | Eyes::Iris if glasses => true,
        Eyes::Lashes if glasses || mark == Mark::Brows => true,
        _ => look.head == Head::Eared && matches!(top, Top::Floppy | Top::Bear),
    }
}

/// Under this far apart, two faces are taken for one another.
const ALIKE: f64 = 3.0;

/// How far two faces are told apart: the colour 2, the head 1.5, what is worn up to 3.5, the eyes
/// 1.5, the temper 1.
fn apart(a: &Look, b: &Look) -> f64 {
    let part = |same: bool, alike: bool, v: f64| match (same, alike) {
        (true, _) => 0.0,
        (_, true) => v * 0.4,
        _ => v,
    };
    let (x, y) = (a.style, b.style);
    let near = |group: &&[Eyes]| group.contains(&x.eyes) && group.contains(&y.eyes);
    let eyes = match x.eyes == y.eyes {
        true => 0.0,
        false if NEAR_EYES.iter().any(near) => 0.8,
        false => 1.5,
    };
    let top = part(x.top == y.top, x.top.family() == y.top.family(), 2.5);
    let mark = part(x.mark == y.mark, x.mark.family() == y.mark.family(), 2.0);
    part(a.head == b.head, false, 1.5)
        + part(a.colour == b.colour, false, 2.0)
        + (top + mark).min(3.5)
        + eyes
        + part(x.temper == y.temper, false, 1.0)
}

/// What a face wears that another does too costs, so that a row of bots uses everything before it
/// repeats one.
fn repeats(a: &Look, b: &Look) -> f64 {
    let (a, b) = (a.style, b.style);
    let cost = |same: bool, v: f64| if same { v } else { 0.0 };
    cost(a.top != Top::None && a.top == b.top, 3.0)
        + cost(a.mark != Mark::None && a.mark == b.mark, 3.0)
        + cost(a.eyes == b.eyes, 1.6)
        + cost(a.temper == b.temper, 0.5)
}

fn any<T: Copy>(r: &mut Rng, all: &[T]) -> T {
    all[(r.next() * all.len() as f64) as usize]
}

/// One of those that go with what is kept, three times in ten.
fn with<T: Copy>(r: &mut Rng, all: &[T], none: T) -> T {
    match r.next() < 0.3 && !all.is_empty() {
        true => any(r, all),
        false => none,
    }
}

/// "Surprise me", for one bot whose look is being chosen: each press gives another look, which it
/// never gave, unlike the faces that are there.
#[derive(Clone, Debug)]
pub struct Surprise {
    rand: Rng,
    /// What was shown, the mouth aside: a look without its mouth is the same one.
    seen: HashSet<Look>,
    /// The role the hat was suggested for, how many presses came since, and the one that gives it.
    role: Option<String>,
    press: usize,
    turn: usize,
}

impl Surprise {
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

    /// Another look than `look`, with what is `locked` kept, unlike each of `others`. The hat that
    /// `role` suggests comes at the first, the second or the third press after it is written. `None`
    /// when nothing new is left with what is locked.
    pub fn next(
        &mut self,
        look: &Look,
        locked: Locked,
        others: &[Look],
        role: &str,
    ) -> Option<Look> {
        self.seen.insert(without_mouth(look));
        if self.role.as_deref() != Some(role) {
            self.role = Some(role.to_owned());
            self.press = 0;
            self.turn = 1 + (self.rand.next() * 3.0) as usize;
        }
        self.press += 1;
        let hat = hat_of(role).filter(|_| self.press == self.turn);
        let first = self.draw(look, locked, others, hat)?;
        // Unlike what is on the screen too: of three, the farthest from it.
        let mut best = (first, apart(&first, look));
        for _ in 0..2 {
            if let Some(next) = self.draw(look, locked, others, hat) {
                let far = apart(&next, look);
                if far > best.1 {
                    best = (next, far);
                }
            }
        }
        self.seen.insert(without_mouth(&best.0));
        Some(best.0)
    }

    /// The most unlike `others` of two dozen looks. One in three wears a hat (`hat`, when there is
    /// one); the others something of their own on the head, or a mark.
    fn draw(
        &mut self,
        base: &Look,
        locked: Locked,
        others: &[Look],
        hat: Option<Top>,
    ) -> Option<Look> {
        let tops = |hats: bool| -> Vec<Top> {
            let worn = Top::ALL.iter().copied().filter(|top| *top != Top::None);
            worn.filter(|top| top.is_hat() == hats).collect()
        };
        let (hats, own) = (tops(true), tops(false));
        let marks = &Mark::ALL[1..];
        let r = &mut self.rand;
        let (mut best, mut good) = (None, 0);
        for i in 0..400 {
            if good == 24 {
                break;
            }
            let mut look = *base;
            let style = &mut look.style;
            if !locked.head {
                look.head = any(r, &Head::ALL);
            }
            if !locked.colour {
                look.colour = any(r, &PALETTE).1;
            }
            if !locked.eyes {
                style.eyes = any(r, Eyes::ALL);
            }
            if !locked.temper {
                style.temper = Some(any(r, Temper::ALL));
            }
            let wears = match (locked.top, hat) {
                (true, _) => None,
                (_, Some(hat)) => Some(hat),
                _ if r.next() < 1.0 / 3.0 => Some(any(r, &hats)),
                _ => None,
            };
            if let Some(hat) = wears {
                style.top = hat;
                if !locked.mark {
                    style.mark = with(r, &SMALL_MARKS, Mark::None);
                }
            } else {
                match (locked.top, locked.mark) {
                    (false, false) if r.next() < 0.55 => {
                        (style.top, style.mark) = (any(r, &own), Mark::None);
                    }
                    (false, false) => (style.top, style.mark) = (Top::None, any(r, marks)),
                    (true, false) if style.top == Top::None => style.mark = any(r, marks),
                    (true, false) => {
                        let fits: Vec<Mark> = match style.top.is_hat() {
                            true => SMALL_MARKS.to_vec(),
                            false => {
                                let fits = PAIRS.iter().filter(|pair| pair.0 == style.top);
                                fits.map(|pair| pair.1).collect()
                            }
                        };
                        style.mark = with(r, &fits, Mark::None);
                    }
                    (false, true) if style.mark == Mark::None => style.top = any(r, &own),
                    (false, true) => {
                        let fits = PAIRS.iter().filter(|pair| pair.1 == style.mark);
                        let fits: Vec<Top> = fits.map(|pair| pair.0).collect();
                        style.top = with(r, &fits, Top::None);
                    }
                    (true, true) => {}
                }
            }
            if self.seen.contains(&without_mouth(&look)) || (crowded(&look) && i < 200) {
                continue;
            }
            let near = others
                .iter()
                .map(|other| apart(&look, other))
                .fold(9.0, f64::min);
            if near < ALIKE {
                continue;
            }
            good += 1;
            let again: f64 = others.iter().map(|other| repeats(&look, other)).sum();
            let score = near - again + r.next() * 1.5;
            if best.is_none_or(|(_, top)| score > top) {
                best = Some((look, score));
            }
        }
        best.map(|(look, _)| look)
    }
}

fn without_mouth(look: &Look) -> Look {
    Look {
        mouth: false,
        ..*look
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Look = Look {
        head: Head::Squircle,
        colour: 0x39c5bb,
        mouth: true,
        style: Style {
            eyes: Eyes::Round,
            top: Top::None,
            mark: Mark::None,
            temper: Some(Temper::Calm),
        },
    };

    /// The bots that are there, all unlike one another.
    fn others() -> Vec<Look> {
        let look = |head, colour, eyes, top, mark, temper| Look {
            head,
            colour,
            mouth: true,
            style: Style {
                eyes,
                top,
                mark,
                temper: Some(temper),
            },
        };
        vec![
            look(
                Head::Dome,
                0xa371f7,
                Eyes::Tall,
                Top::Cat,
                Mark::None,
                Temper::Shy,
            ),
            look(
                Head::Pill,
                0xf0883e,
                Eyes::Dots,
                Top::None,
                Mark::Chin,
                Temper::Dreamy,
            ),
            look(
                Head::Egg,
                0x39c5bb,
                Eyes::Round,
                Top::None,
                Mark::Glasses,
                Temper::Calm,
            ),
            look(
                Head::Tv,
                0x4f8cf7,
                Eyes::Square,
                Top::Antenna,
                Mark::None,
                Temper::Lively,
            ),
        ]
    }

    #[test]
    fn each_family_has_its_names() {
        fn once(names: Vec<&str>) -> usize {
            let count = names.len();
            assert!(
                names
                    .iter()
                    .all(|name| name.chars().all(|c| c.is_ascii_lowercase())),
                "{names:?}"
            );
            assert_eq!(names.iter().collect::<HashSet<_>>().len(), count);
            count
        }
        assert_eq!(once(Eyes::ALL.iter().map(|v| v.name()).collect()), 12);
        assert_eq!(once(Top::ALL.iter().map(|v| v.name()).collect()), 1 + 34);
        assert_eq!(once(Mark::ALL.iter().map(|v| v.name()).collect()), 1 + 15);
        assert_eq!(once(Temper::ALL.iter().map(|v| v.name()).collect()), 6);
        assert_eq!(Top::ALL.iter().filter(|top| top.is_hat()).count(), 21);
        assert_eq!(Top::named("cat"), Some(Top::Cat));
        assert_eq!(Top::named("a hat of later"), None);
        assert_eq!(Style::default().top, Top::None);
        assert_eq!(Style::default().mark, Mark::None);
        assert_eq!(Style::default().eyes, Eyes::Round);
    }

    #[test]
    fn the_names_a_look_keeps_are_the_faces() {
        fn names<T: Copy>(all: &[T], name: fn(T) -> &'static str) -> Vec<&'static str> {
            all.iter().map(|value| name(*value)).collect()
        }
        use flottille_core::bot::{FACE_EYES, FACE_MARKS, FACE_TEMPERS, FACE_TOPS};
        assert_eq!(names(Eyes::ALL, Eyes::name), FACE_EYES);
        assert_eq!(names(Top::ALL, Top::name), FACE_TOPS);
        assert_eq!(names(Mark::ALL, Mark::name), FACE_MARKS);
        assert_eq!(names(Temper::ALL, Temper::name), FACE_TEMPERS);
    }

    #[test]
    fn a_name_of_a_later_version_draws_nothing_in_its_place() {
        let style = Style::named(
            Some("iris"),
            Some("halo"),
            Some("freckles"),
            Some("jealous"),
        );
        assert_eq!(
            style,
            Style {
                eyes: Eyes::Iris,
                top: Top::None,
                mark: Mark::Freckles,
                temper: None,
            }
        );
        assert_eq!(Style::named(None, None, None, None), Style::default());
    }

    #[test]
    fn surprise_me_never_gives_the_same_twice_nor_a_twin() {
        let others = others();
        for seed in 0..20 {
            let mut surprise = Surprise::new(seed);
            let mut look = PLAIN;
            let mut seen = HashSet::from([without_mouth(&look)]);
            for press in 0..60 {
                let next = surprise
                    .next(&look, Locked::default(), &others, "")
                    .unwrap_or_else(|| panic!("nothing at press {press} of seed {seed}"));
                assert!(seen.insert(without_mouth(&next)), "given twice: {next:?}");
                for other in &others {
                    assert!(
                        apart(&next, other) >= ALIKE,
                        "{next:?} is taken for {other:?}"
                    );
                }
                assert_eq!(next.mouth, look.mouth);
                look = next;
            }
        }
    }

    #[test]
    fn surprise_me_keeps_what_is_locked() {
        let base = Look {
            style: Style {
                top: Top::Fringe,
                mark: Mark::Cheeks,
                eyes: Eyes::Iris,
                ..PLAIN.style
            },
            ..PLAIN
        };
        // Each family alone, then each pair of them.
        for bits in (0u32..64).filter(|bits| bits.count_ones() <= 2) {
            let on = |family: u32| bits & (1 << family) != 0;
            let locked = Locked {
                head: on(0),
                colour: on(1),
                eyes: on(2),
                top: on(3),
                mark: on(4),
                temper: on(5),
            };
            let mut surprise = Surprise::new(bits);
            let (mut look, mut changed) = (base, [false; 6]);
            for _ in 0..40 {
                look = surprise
                    .next(&look, locked, &others(), "Keeps the recipes")
                    .unwrap_or_else(|| panic!("nothing left: {locked:?}"));
                let (now, was) = (look.style, base.style);
                let differs = [
                    look.head != base.head,
                    look.colour != base.colour,
                    now.eyes != was.eyes,
                    now.top != was.top,
                    now.mark != was.mark,
                    now.temper != was.temper,
                ];
                for (family, differs) in differs.into_iter().enumerate() {
                    assert!(
                        !(differs && on(family as u32)),
                        "family {family} is locked: {look:?}"
                    );
                    changed[family] |= differs;
                }
            }
            for (family, changed) in changed.into_iter().enumerate() {
                assert!(changed || on(family as u32), "family {family} never moved");
            }
        }
        // With everything locked nothing is new.
        let all = Locked {
            head: true,
            colour: true,
            eyes: true,
            top: true,
            mark: true,
            temper: true,
        };
        assert_eq!(Surprise::new(1).next(&base, all, &[], ""), None);
    }

    #[test]
    fn the_hat_of_the_role_comes_within_three_surprises() {
        for seed in 0..30 {
            let mut surprise = Surprise::new(seed);
            let mut look = PLAIN;
            let mut worn = Vec::new();
            for _ in 0..3 {
                look = surprise
                    .next(&look, Locked::default(), &others(), "Keeps the piano app")
                    .unwrap();
                worn.push(look.style.top);
            }
            assert!(worn.contains(&Top::Musician), "{worn:?}");
        }
    }

    #[test]
    fn the_hat_of_the_role_is_found_by_its_words() {
        for (role, hat) in [
            ("Keeps the piano app", Some(Top::Musician)),
            ("Plans the building site", Some(Top::Builder)),
            // French, with its accents, whole or as characters of their own.
            ("Tient mon carnet de recettes", Some(Top::Cook)),
            ("Prépare les leçons de l’école", Some(Top::Student)),
            ("Prépare l’e\u{301}cole", Some(Top::Student)),
            ("Checks that backups are done", Some(Top::Knight)),
            ("Watches over the household budget", Some(Top::Banker)),
            // The one with the most words wins, whatever comes first.
            ("Writes a blog about the garden", Some(Top::Reporter)),
            // A short word is whole: neither "maple" nor "son" of "sonar".
            ("Counts maples by sonar", None),
            ("Draws maps", Some(Top::Painter)),
            ("Answers questions", None),
            ("", None),
        ] {
            assert_eq!(hat_of(role), hat, "{role:?}");
        }
    }
}
