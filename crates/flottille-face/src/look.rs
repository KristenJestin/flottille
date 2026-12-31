//! What tells one bot from another: its head, its colour, its eyes, what is on its head, its mark
//! and its temper. Who it is, never what it does.
//!
//! Each family's values have a name in lower case, which a bot's look keeps: a name never changes.
//! "Surprise me" ([`Surprise`]) and the hat of a role ([`hat_of`]) are here, so that the window and
//! the phone draw and suggest the same. Their rules and numbers are the prototype's.

use std::collections::HashSet;

use super::model::Rng;
use super::{Head, PALETTE};

/// A family: its values, each with its name and what the user reads for it. Those of `own` belong
/// to a whole look ([`Sailor`]): the family does not list them, and their names are none of its own,
/// so that no bot's look has one. Those of `new` are the new faces' alone ([`super::NEW_PIECES`]):
/// the phone, which draws today's until #2717, lists none of them and knows none by its name.
macro_rules! family {
    ($(#[$doc:meta])* $family:ident {
        $($(#[$about:meta])* $value:ident $name:literal $label:literal,)*
    }
        $(new { $($new:ident $called:literal,)* })?
        $(own { $($mine:ident $said:literal,)* })?) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
        pub enum $family {
            #[default]
            $($(#[$about])* $value,)*
            $($($new,)*)?
            $($($mine,)*)?
        }

        impl $family {
            pub const ALL: &'static [Self] = &[$(Self::$value,)*];

            /// Its name, in lower case, as a bot's look keeps it.
            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$value => $name,)*
                    $($(Self::$new => $called,)*)?
                    $($(Self::$mine => $said,)*)?
                }
            }

            /// What the user reads for it on the phone: the window's words are in its own file.
            pub fn label(self) -> &'static str {
                match self {
                    $(Self::$value => $label,)*
                    // None of these is offered there: none is read.
                    $($(Self::$new => $called,)*)?
                    $($(Self::$mine => $said,)*)?
                }
            }

            /// The one of this name.
            pub fn named(name: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|value| value.name() == name)
            }

            /// The one of this name, a new face's too.
            pub(crate) fn piece(name: &str) -> Option<Self> {
                let new = [$($(Self::$new,)*)?].into_iter().find(|value: &Self| value.name() == name);
                new.or_else(|| Self::named(name))
            }
        }
    };
}

/// A family the new faces alone have, by its pieces' names.
macro_rules! pieces {
    ($(#[$doc:meta])* $family:ident { $($value:ident $name:literal,)* }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
        pub enum $family {
            #[default]
            $($value,)*
        }

        impl $family {
            /// Its name, in lower case, as a bot's look keeps it.
            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$value => $name,)*
                }
            }

            /// The one of this name.
            pub(crate) fn piece(name: &str) -> Option<Self> {
                [$(Self::$value,)*].into_iter().find(|value| value.name() == name)
            }
        }
    };
}

family! {
    /// The eyes, which every expression keeps.
    Eyes {
        Round "round" "Round",
        /// Upright ovals.
        Tall "tall" "Tall",
        /// Two beads.
        Dots "dots" "Small dots",
        /// Large, with a big light in each.
        Glossy "glossy" "Large, glossy",
        /// Side by side in the middle.
        CloseSet "close-set" "Close together",
        /// At the edges, a little low.
        WideSet "wide-set" "Wide apart",
        /// A heavy lid in every expression, which lifts in those that look at you.
        Sleepy "sleepy" "Half-lidded",
        /// Pointed, the outer corner up.
        Almond "almond" "Almond",
        /// Two soft squares.
        Square "square" "Square",
        /// Two lashes at each outer corner.
        Lashes "lashes" "Lashes",
        /// A coloured iris.
        Iris "iris" "Coloured iris",
        /// A small one and a large one.
        Mismatched "mismatched" "A dot and a round",
        /// Narrowed, as one who looks at the horizon: they open to ask.
        FarSighted "far-sighted" "Far-sighted",
    }
    new { Calm "calm", Half "half", }
}

family! {
    /// What is on the head: one thing, of its own or a hat.
    Top {
        /// Nothing.
        None "none" "Nothing",
        Cat "cat" "Cat ears",
        Bear "bear" "Bear ears",
        Rabbit "rabbit" "Rabbit ears",
        Floppy "floppy" "Floppy ears",
        Antenna "antenna" "Antenna",
        Sprout "sprout" "Sprout",
        /// A crown of leaves.
        Leaves "leaves" "Crown of leaves",
        Flower "flower" "Flower",
        Fringe "fringe" "Fringe",
        Mohawk "mohawk" "Mohawk",
        Bun "bun" "Bun",
        Beanie "beanie" "Beanie",
        Mushroom "mushroom" "Mushroom cap",
        // Hats: they make one think of someone.
        Musician "musician" "Musician",
        Builder "builder" "Builder",
        Cook "cook" "Cook",
        Painter "painter" "Painter",
        Gardener "gardener" "Gardener",
        Scientist "scientist" "Scientist",
        Student "student" "Student",
        Detective "detective" "Detective",
        Captain "captain" "Captain",
        Pilot "pilot" "Pilot",
        Astronaut "astronaut" "Astronaut",
        Doctor "doctor" "Doctor",
        Athlete "athlete" "Athlete",
        Banker "banker" "Banker",
        Shopkeeper "shopkeeper" "Shopkeeper",
        Reporter "reporter" "Reporter",
        Knight "knight" "Knight",
        Wizard "wizard" "Wizard",
        Jester "jester" "Jester",
        Pirate "pirate" "Pirate",
        Crown "crown" "King or queen",
        /// A white cap with a red pompom.
        Sailor "sailor" "Sailor's cap",
        /// Round, worn tilted.
        WhiteCap "white-cap" "White cap",
        /// The yellow hat of one who fishes.
        Oilskin "oilskin" "Oilskin hat",
    }
    new { OilskinHood "oilskin-hood", Cap "cap", }
    own { Deckhand "deckhand", SeaDog "sea-dog", Dandy "dandy", }
}

family! {
    /// What the face is marked with, under its eyes and its mouth.
    Mark {
        /// Nothing.
        None "none" "Nothing",
        /// A pale patch around one eye.
        Patch "patch" "Eye patch of colour",
        /// A pale band behind the eyes.
        Mask "mask" "Mask",
        Chin "chin" "Light chin",
        /// One side pale.
        Half "half" "Two halves",
        Muzzle "muzzle" "Muzzle",
        RoundGlasses "round-glasses" "Round glasses",
        SquareGlasses "square-glasses" "Square glasses",
        Cheeks "cheeks" "Cheeks",
        Freckles "freckles" "Freckles",
        /// A dab of paint.
        Paint "paint" "Dab of paint",
        Stripes "stripes" "Stripes",
        Spot "spot" "Spot",
        Brows "brows" "Brows",
        Moustache "moustache" "Moustache",
        Whiskers "whiskers" "Whiskers",
        /// Round the jaw, the mouth left free.
        SeaBeard "sea-beard" "Sea dog's beard",
        Stubble "stubble" "Stubble",
        /// The cheeks and the nose.
        Sunburn "sunburn" "Sunburn",
        /// Striped, pulled up to the chin.
        Jersey "jersey" "Striped jersey",
        /// Knotted on the side.
        Neckerchief "neckerchief" "Neckerchief",
    }
    own { SeaDogBeard "sea-dog", Silk "dandy", }
}

family! {
    /// Its habits at rest and at work: its acts, their pace, its posture.
    Temper {
        Calm "calm" "Calm",
        Lively "lively" "Lively",
        Dreamy "dreamy" "Dreamy",
        Shy "shy" "Shy",
        Proud "proud" "Proud",
        Grumpy "grumpy" "Grumpy",
    }
    new { Gloomy "gloomy", }
    own { Deckhand "deckhand", SeaDog "sea-dog", Dandy "dandy", }
}

pieces! {
    /// How far apart the eyes are.
    Spacing { Normal "normal", Close "close", Wide "wide", }
}

pieces! {
    /// Under a hat, only what comes out of it is left.
    Hair {
        None "none", Shaved "shaved", Short "short", Fringe "fringe", TiedBack "tied-back",
        Curls "curls",
    }
}

pieces! {
    /// Of the hair, the beard and the brows.
    HairColour { Brown "brown", Black "black", Red "red", Blond "blond", Grey "grey", }
}

pieces! {
    Glasses { None "none", Round "round", Square "square", }
}

pieces! {
    Beard { None "none", Stubble "stubble", Short "short", }
}

pieces! {
    /// What it wears at the foot of its head.
    Outfit {
        None "none", Jersey "jersey", ShirtAndTie "shirt-and-tie", RollNeck "roll-neck",
        Neckerchief "neckerchief", WatchJacket "watch-jacket", Apron "apron",
        SailorJumper "sailor-jumper",
    }
}

/// What a face has beside its head, its colour and its mouth. The default has none of it: round
/// eyes, nothing worn, no temper.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Style {
    pub eyes: Eyes,
    pub top: Top,
    pub mark: Mark,
    // The new faces' alone: today's drawing shows none of them.
    pub spacing: Spacing,
    pub lashes: bool,
    pub brows: bool,
    pub hair: Hair,
    pub hair_colour: HairColour,
    pub glasses: Glasses,
    pub beard: Beard,
    pub outfit: Outfit,
    /// Every look that is chosen has one, [`Temper::Calm`] when nothing else is. `None` is a face
    /// nobody gave one, as all are today: it lives as it always did.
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
            ..Self::default()
        }
    }

    /// The one a new face has of what a bot's look says of each family (`said`): a piece of before is
    /// the new one nearest to it ([`super::MOVED`]), a name of a later version draws nothing in its
    /// place.
    pub fn redrawn<'a>(said: impl Fn(&str) -> Option<&'a str>) -> Self {
        let mut style = Self::default();
        for (family, piece) in super::pieces::redrawn(said) {
            style.wear(family, piece);
        }
        style
    }

    /// Takes `piece` of `family`, a key of [`super::NEW_PIECES`]; its head and its colour are none of
    /// it.
    pub fn wear(&mut self, family: &str, piece: &str) {
        match family {
            "eyes" => self.eyes = Eyes::piece(piece).unwrap_or_default(),
            "spacing" => self.spacing = Spacing::piece(piece).unwrap_or_default(),
            "lashes" => self.lashes = piece == "lashes",
            "brows" => self.brows = piece == "brows",
            "hair" => self.hair = Hair::piece(piece).unwrap_or_default(),
            "hair_colour" => self.hair_colour = HairColour::piece(piece).unwrap_or_default(),
            "top" => self.top = Top::piece(piece).unwrap_or_default(),
            "mark" => self.mark = Mark::piece(piece).unwrap_or_default(),
            "glasses" => self.glasses = Glasses::piece(piece).unwrap_or_default(),
            "beard" => self.beard = Beard::piece(piece).unwrap_or_default(),
            "outfit" => self.outfit = Outfit::piece(piece).unwrap_or_default(),
            "temper" => self.temper = Temper::piece(piece),
            _ => {}
        }
    }

    /// The name of what it has of `family`; none for a temper it has not, and for a family it does
    /// not hold.
    pub fn worn(&self, family: &str) -> Option<&'static str> {
        let on = |on: bool, name: &'static str| if on { name } else { "none" };
        Some(match family {
            "eyes" => self.eyes.name(),
            "spacing" => self.spacing.name(),
            "lashes" => on(self.lashes, "lashes"),
            "brows" => on(self.brows, "brows"),
            "hair" => self.hair.name(),
            "hair_colour" => self.hair_colour.name(),
            "top" => self.top.name(),
            "mark" => self.mark.name(),
            "glasses" => self.glasses.name(),
            "beard" => self.beard.name(),
            "outfit" => self.outfit.name(),
            "temper" => return self.temper.map(Temper::name),
            _ => return None,
        })
    }
}

// ── The three sailors ──────────────────────────────────────────────────────────────────────────

/// A whole look, with a head, a hat, a mark and habits of its own: drawn as it is, never one of a
/// bot's choices nor of a surprise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sailor {
    Deckhand,
    /// The old one.
    SeaDog,
    /// The elegant one.
    Dandy,
}

impl Sailor {
    pub const ALL: [Self; 3] = [Self::Deckhand, Self::SeaDog, Self::Dandy];

    /// Its name, in lower case.
    pub fn name(self) -> &'static str {
        match self {
            Self::Deckhand => "deckhand",
            Self::SeaDog => "sea-dog",
            Self::Dandy => "dandy",
        }
    }

    /// The one of this name.
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|sailor| sailor.name() == name)
    }

    pub fn look(self) -> Look {
        let (head, colour, eyes, top, mark, temper) = match self {
            Self::Deckhand => (
                Head::Deckhand,
                "orange",
                Eyes::Round,
                Top::Deckhand,
                Mark::Jersey,
                Temper::Deckhand,
            ),
            Self::SeaDog => (
                Head::SeaDog,
                "red",
                Eyes::FarSighted,
                Top::SeaDog,
                Mark::SeaDogBeard,
                Temper::SeaDog,
            ),
            Self::Dandy => (
                Head::Dandy,
                "teal",
                Eyes::FarSighted,
                Top::Dandy,
                Mark::Silk,
                Temper::Dandy,
            ),
        };
        let shade = PALETTE.iter().find(|(name, _)| *name == colour);
        Look {
            head,
            colour: shade.expect("a colour of the palette").1,
            mouth: true,
            style: Style {
                eyes,
                top,
                mark,
                temper: Some(temper),
                ..Style::default()
            },
        }
    }
}

impl Top {
    /// Whether it is one of a sailor's hats, drawn in `worn/sailor.rs`.
    pub(crate) fn is_sailors(self) -> bool {
        matches!(
            self,
            Self::Sailor
                | Self::WhiteCap
                | Self::Oilskin
                | Self::Deckhand
                | Self::SeaDog
                | Self::Dandy
        )
    }

    /// Whether it is a hat, which a role may suggest.
    pub fn is_hat(self) -> bool {
        !words(self).is_empty()
    }

    /// Whether it is a hat of the new faces, whose beanie is one.
    pub fn is_new_hat(self) -> bool {
        let own = [
            Self::None,
            Self::Cat,
            Self::Bear,
            Self::Antenna,
            Self::Sprout,
        ];
        !own.contains(&self)
    }

    /// Two things of one family look alike from afar.
    fn family(self) -> u8 {
        match self {
            // Two plants, two heads of hair, two soft hats.
            Self::Sprout | Self::Leaves => 0,
            Self::Fringe | Self::Bun => 1,
            Self::Beanie | Self::Mushroom => 2,
            other => 3 + other as u8,
        }
    }
}

impl Mark {
    /// Whether it is one of a sailor's marks, drawn in `worn/sailor.rs`.
    pub(crate) fn is_sailors(self) -> bool {
        matches!(
            self,
            Self::SeaBeard
                | Self::Stubble
                | Self::Sunburn
                | Self::Jersey
                | Self::Neckerchief
                | Self::SeaDogBeard
                | Self::Silk
        )
    }

    /// Whether it follows the mouth as it is drawn, so that it needs one even on a face that shows
    /// none.
    pub(crate) fn follows_the_mouth(self) -> bool {
        self == Self::Moustache || (self.is_sailors() && self != Self::Sunburn)
    }

    /// Two marks of one family look alike from afar.
    fn family(self) -> u8 {
        match self {
            Self::Patch | Self::Mask => 0,
            Self::Chin | Self::Muzzle => 1,
            Self::RoundGlasses | Self::SquareGlasses => 2,
            Self::Cheeks | Self::Freckles | Self::Sunburn => 3,
            Self::SeaBeard | Self::Stubble => 4,
            Self::Jersey | Self::Neckerchief => 5,
            other => 6 + other as u8,
        }
    }
}

// ── The hat of a role ──────────────────────────────────────────────────────────────────────────

/// The words of each hat, whole, in English and in French, with no accent; an "s" may follow one. A
/// word that is as common for something else is left out (`son` is a sound and his, `cours` a course
/// and under way, `order` a purchase and in order to): a wrong hat is worse than none.
fn words(top: Top) -> &'static [&'static str] {
    match top {
        Top::Musician => &[
            "music", "musical", "piano", "guitar", "playlist", "song", "audio", "podcast", "radio",
            "concert", "musique", "guitare", "chanson",
        ],
        Top::Builder => &[
            "construction",
            "building site",
            "building works",
            "repair",
            "renovation",
            "plumbing",
            "plumber",
            "electrician",
            "carpentry",
            "chantier",
            "travaux",
            "batiment",
            "bricolage",
            "plomberie",
        ],
        Top::Cook => &[
            "recipe",
            "cook",
            "cooking",
            "food",
            "kitchen",
            "meal",
            "restaurant",
            "bakery",
            "baking",
            "recette",
            "cuisine",
            "repas",
            "patisserie",
            "boulangerie",
        ],
        Top::Painter => &[
            "paint",
            "painting",
            "painter",
            "draw",
            "drawing",
            "art",
            "photo",
            "photography",
            "picture",
            "logo",
            "gallery",
            "graphics",
            "illustration",
            "dessin",
            "dessine",
            "peinture",
            "graphisme",
        ],
        Top::Gardener => &[
            "garden",
            "gardening",
            "plant",
            "flower",
            "farm",
            "weather",
            "vegetable",
            "harvest",
            "jardin",
            "jardinage",
            "plante",
            "fleur",
            "potager",
            "legume",
            "meteo",
        ],
        Top::Scientist => &[
            "science",
            "scientific",
            "research",
            "lab",
            "laboratory",
            "experiment",
            "statistics",
            "dataset",
            "recherche",
            "laboratoire",
            "statistiques",
        ],
        Top::Student => &[
            "school",
            "lesson",
            "homework",
            "student",
            "teacher",
            "teaching",
            "exam",
            "university",
            "quiz",
            "ecole",
            "lecon",
            "eleve",
            "etudiant",
            "devoirs",
            "examen",
            "universite",
        ],
        Top::Detective => &[
            "bug",
            "debug",
            "debugging",
            "investigate",
            "investigation",
            "audit",
            "enquete",
            "bogue",
        ],
        Top::Captain => &[
            "server",
            "deploy",
            "deployment",
            "boat",
            "fleet",
            "infrastructure",
            "cluster",
            "serveur",
            "deploiement",
            "flotte",
            "bateau",
        ],
        Top::Pilot => &[
            "travel",
            "trip",
            "flight",
            "journey",
            "itinerary",
            "itineraries",
            "holiday",
            "hotel",
            "voyage",
            "vacances",
            "trajet",
            "itineraire",
        ],
        Top::Astronaut => &[
            "rocket",
            "planet",
            "moon",
            "satellite",
            "orbit",
            "astronomy",
            "fusee",
            "planete",
            "lune",
            "astronomie",
        ],
        Top::Doctor => &[
            "health",
            "medical",
            "medicine",
            "medication",
            "doctor",
            "patients",
            "hospital",
            "pharmacy",
            "sante",
            "medecin",
            "medecine",
            "medicament",
            "hopital",
            "pharmacie",
        ],
        Top::Athlete => &[
            "sport",
            "fitness",
            "football",
            "gym",
            "workout",
            "marathon",
            "jogging",
            "cycling",
            "bike",
            "velo",
            "entrainement",
        ],
        Top::Banker => &[
            "budget",
            "money",
            "bank",
            "invoice",
            "accounting",
            "tax",
            "taxes",
            "expense",
            "price",
            "finance",
            "payment",
            "argent",
            "banque",
            "facture",
            "comptabilite",
            "comptable",
            "impot",
            "depense",
        ],
        Top::Shopkeeper => &[
            "shop",
            "shopping",
            "online store",
            "customer",
            "e commerce",
            "ecommerce",
            "boutique",
            "magasin",
            "vente",
        ],
        Top::Reporter => &[
            "blog",
            "article",
            "news",
            "newsletter",
            "press",
            "novel",
            "writer",
            "redaction",
            "roman",
        ],
        Top::Knight => &[
            "security",
            "password",
            "backup",
            "vault",
            "firewall",
            "encryption",
            "securite",
            "sauvegarde",
            "mot de passe",
            "mots de passe",
            "chiffrement",
        ],
        Top::Wizard => &[
            "automation",
            "automate",
            "script",
            "macro",
            "magic",
            "automatisation",
            "automatise",
            "magie",
        ],
        Top::Jester => &[
            "game", "puzzle", "joke", "fun", "toy", "jeu", "jeux", "blague", "jouet",
        ],
        Top::Pirate => &[
            "pirate",
            "treasure",
            "adventure",
            "torrent",
            "tresor",
            "aventure",
        ],
        Top::Crown => &[
            "boss",
            "chief",
            "leader",
            "coordinate",
            "coordinator",
            "coordination",
            "orchestrate",
            "orchestrator",
            "orchestration",
            "supervise",
            "supervisor",
            "supervision",
            "coordonne",
            "dirige",
            "superviseur",
        ],
        Top::Sailor => &[
            "sailor", "navy", "sail", "sailing", "coast", "sea", "marin", "voile", "mer",
        ],
        Top::WhiteCap => &["crew", "harbour", "regatta", "equipage"],
        Top::Oilskin => &[
            "fish", "fishing", "tide", "rain", "storm", "peche", "maree", "pluie",
        ],
        _ => &[],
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

/// The hat a role suggests: the one with the most of its words in it, the longest first; none when
/// nothing is found. No model is asked.
pub fn hat_of(role: &str) -> Option<Top> {
    // An accent may be a character of its own, after its letter.
    let role: String = role
        .to_lowercase()
        .chars()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(|c| bare(c).unwrap_or(' '))
        .collect();
    let said: Vec<&str> = role.split(' ').filter(|word| !word.is_empty()).collect();
    // How many times the words of `entry` follow one another in it, the last one plural or not.
    let count = |entry: &str| {
        let entry: Vec<&str> = entry.split(' ').collect();
        let same = |(said, word): (&&str, &&str)| said == word;
        let found = said.windows(entry.len()).filter(|said| {
            let (last, before) = (entry.len() - 1, said.iter().zip(&entry));
            before.take(last).all(same)
                && (said[last] == entry[last] || said[last].strip_suffix('s') == Some(entry[last]))
        });
        found.count()
    };
    let mut best = (None, 0.0);
    for &top in Top::ALL {
        let found = words(top).iter();
        let score: f64 = found
            .map(|entry| count(entry) as f64 * (1.0 + entry.len() as f64 / 20.0))
            .sum();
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
    (Top::Bear, Mark::RoundGlasses),
    (Top::Rabbit, Mark::Cheeks),
    (Top::Rabbit, Mark::Spot),
    (Top::Floppy, Mark::Patch),
    (Top::Floppy, Mark::Muzzle),
    (Top::Antenna, Mark::SquareGlasses),
    (Top::Antenna, Mark::Half),
    (Top::Sprout, Mark::Freckles),
    (Top::Leaves, Mark::Freckles),
    (Top::Flower, Mark::Freckles),
    (Top::Flower, Mark::Cheeks),
    (Top::Fringe, Mark::Cheeks),
    (Top::Fringe, Mark::SquareGlasses),
    (Top::Mohawk, Mark::Brows),
    (Top::Mohawk, Mark::SquareGlasses),
    (Top::Bun, Mark::RoundGlasses),
    (Top::Beanie, Mark::Freckles),
    (Top::Mushroom, Mark::Cheeks),
];

/// The marks that stay readable under a hat.
const SMALL_MARKS: [Mark; 13] = [
    Mark::RoundGlasses,
    Mark::SquareGlasses,
    Mark::Cheeks,
    Mark::Freckles,
    Mark::Paint,
    Mark::Brows,
    Mark::Moustache,
    Mark::Chin,
    Mark::SeaBeard,
    Mark::Stubble,
    Mark::Sunburn,
    Mark::Jersey,
    Mark::Neckerchief,
];

/// Eyes that look alike from afar.
const NEAR_EYES: [&[Eyes]; 6] = [
    &[Eyes::Round, Eyes::Lashes, Eyes::Almond, Eyes::Glossy],
    &[Eyes::Dots, Eyes::WideSet],
    &[Eyes::Tall, Eyes::CloseSet],
    &[Eyes::Glossy, Eyes::Iris],
    &[Eyes::Round, Eyes::Square],
    &[Eyes::Sleepy, Eyes::FarSighted],
];

/// Too much on one face at 22 px: never drawn together while something else is left. By hand,
/// everything is allowed.
fn crowded(look: &Look) -> bool {
    let Style {
        eyes, top, mark, ..
    } = look.style;
    let glasses = matches!(mark, Mark::RoundGlasses | Mark::SquareGlasses);
    match eyes {
        Eyes::Glossy | Eyes::CloseSet | Eyes::WideSet | Eyes::Iris if glasses => true,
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

pub(crate) fn any<T: Copy>(r: &mut Rng, all: &[T]) -> T {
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
        let mut hat = hat_of(role).filter(|_| self.press == self.turn);
        let mut first = self.draw(look, locked, others, hat);
        if first.is_none() && hat.is_some() {
            // With what is locked, that hat gives nothing new: it is worn already, or a twin's.
            hat = None;
            first = self.draw(look, locked, others, hat);
        }
        let first = first?;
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

pub(crate) fn without_mouth(look: &Look) -> Look {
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
            spacing: Spacing::Normal,
            lashes: false,
            brows: false,
            hair: Hair::None,
            hair_colour: HairColour::Brown,
            glasses: Glasses::None,
            beard: Beard::None,
            outfit: Outfit::None,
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
                ..Style::default()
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
                Mark::RoundGlasses,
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
                    .all(|name| name.chars().all(|c| c.is_ascii_lowercase() || c == '-')),
                "{names:?}"
            );
            assert_eq!(names.iter().collect::<HashSet<_>>().len(), count);
            count
        }
        assert_eq!(once(Eyes::ALL.iter().map(|v| v.name()).collect()), 13);
        assert_eq!(once(Top::ALL.iter().map(|v| v.name()).collect()), 1 + 37);
        assert_eq!(once(Mark::ALL.iter().map(|v| v.name()).collect()), 1 + 20);
        assert_eq!(once(Temper::ALL.iter().map(|v| v.name()).collect()), 6);
        assert_eq!(Top::ALL.iter().filter(|top| top.is_hat()).count(), 24);
        assert_eq!(Top::named("cat"), Some(Top::Cat));
        assert_eq!(Top::named("a hat of later"), None);
        assert_eq!(Style::default().top, Top::None);
        assert_eq!(Style::default().mark, Mark::None);
        assert_eq!(Style::default().eyes, Eyes::Round);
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
                ..Style::default()
            }
        );
        assert_eq!(Style::named(None, None, None, None), Style::default());
    }

    #[test]
    fn a_sailors_own_are_no_choice_of_a_bot() {
        for sailor in Sailor::ALL {
            let (name, look) = (sailor.name(), sailor.look());
            assert_eq!(Sailor::named(name), Some(sailor));
            assert!(!Head::ALL.contains(&look.head), "{name}");
            assert!(!Top::ALL.contains(&look.style.top), "{name}");
            assert!(!Temper::ALL.contains(&look.style.temper.unwrap()), "{name}");
            let named = Style::named(Some(name), Some(name), Some(name), Some(name));
            assert_eq!(named, Style::default(), "{name} is a name of a family");
        }
    }

    #[test]
    fn surprise_me_gives_a_sailors_pieces_and_never_the_three() {
        let (mut tops, mut marks, mut eyes) = (HashSet::new(), HashSet::new(), false);
        for seed in 0..40 {
            let (mut surprise, mut look) = (Surprise::new(seed), PLAIN);
            for _ in 0..30 {
                look = surprise.next(&look, Locked::default(), &[], "").unwrap();
                let Style {
                    eyes: seen,
                    top,
                    mark,
                    temper,
                    ..
                } = look.style;
                assert!(Head::ALL.contains(&look.head), "{look:?}");
                assert!(Top::ALL.contains(&top), "{look:?}");
                assert!(Mark::ALL.contains(&mark), "{look:?}");
                assert!(Temper::ALL.contains(&temper.unwrap()), "{look:?}");
                eyes |= seen == Eyes::FarSighted;
                if top.is_sailors() {
                    tops.insert(top);
                }
                if mark.is_sailors() {
                    marks.insert(mark);
                }
            }
        }
        assert_eq!((tops.len(), marks.len(), eyes), (3, 5, true));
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
    fn a_hat_that_is_worn_already_does_not_stop_the_surprises() {
        // Everything is locked but what is on the head, which is the hat of the role.
        let locked = Locked {
            head: true,
            colour: true,
            eyes: true,
            top: false,
            mark: true,
            temper: true,
        };
        let worn = Look {
            style: Style {
                top: Top::Musician,
                ..PLAIN.style
            },
            ..PLAIN
        };
        for seed in 0..30 {
            let mut surprise = Surprise::new(seed);
            let mut look = worn;
            for press in 0..5 {
                look = surprise
                    .next(&look, locked, &[], "Keeps the piano app")
                    .unwrap_or_else(|| panic!("nothing at press {press} of seed {seed}"));
            }
        }
    }

    #[test]
    fn the_hat_of_the_role_is_found_by_its_words() {
        for (role, hat) in [
            ("Keeps the piano app", Some(Top::Musician)),
            ("Plans the building site", Some(Top::Builder)),
            ("Runs the bakery\u{2019}s web page", Some(Top::Cook)),
            ("Watches over the household budget", Some(Top::Banker)),
            ("Checks that backups are done", Some(Top::Knight)),
            ("Fixes bugs", Some(Top::Detective)),
            // A few of the sea find a sailor's.
            ("Follows the tide and the storms", Some(Top::Oilskin)),
            ("Plans the crew of the regatta", Some(Top::WhiteCap)),
            ("Keeps the sailing club\u{2019}s page", Some(Top::Sailor)),
            ("Surveille la mer", Some(Top::Sailor)),
            ("Compte les prises de la p\u{ea}che", Some(Top::Oilskin)),
            ("Watches the fleet of servers", Some(Top::Captain)),
            // French, with its accents, whole or as characters of their own.
            ("Tient mon carnet de recettes", Some(Top::Cook)),
            (
                "Suit les le\u{e7}ons de l\u{2019}\u{e9}cole",
                Some(Top::Student),
            ),
            ("Range l\u{2019}e\u{301}cole", Some(Top::Student)),
            ("Garde les mots de passe", Some(Top::Knight)),
            // The one with the most words wins, whatever comes first.
            ("Writes the articles of a garden blog", Some(Top::Reporter)),
            // A word that says something else, a part of one, or none at all.
            ("G\u{e8}re son agenda", None),
            ("Suit la plateforme", None),
            ("Keeps the platform up", None),
            ("Suit les demandes en cours", None),
            ("Relit avec soin", None),
            ("Sorts mail in order to answer it", None),
            ("Keeps the docs", None),
            ("Is careful with releases", None),
            ("Builds the app and runs its tests", None),
            ("Suit la ligne de commande et le chef de projet", None),
            ("Answers questions", None),
            ("", None),
        ] {
            assert_eq!(hat_of(role), hat, "{role:?}");
        }
    }

    #[test]
    fn a_hats_word_is_no_other_hats() {
        let mut seen = HashSet::new();
        for &top in Top::ALL {
            for word in words(top) {
                assert!(seen.insert(*word), "{word} is said twice");
                let bare = word.chars().all(|c| c == ' ' || bare(c) == Some(c));
                assert!(bare, "{word} is not as a role is read");
            }
        }
    }
}
