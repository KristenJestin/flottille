//! The bots' face (`docs/bots.md`, "Its face"): one model for the window, the command line and the
//! phone, which each draw what it gives with their own toolkit.
//!
//! The design is the prototype's (`docs/research/face.html`, and `face-worn.js` beside it for what
//! tells one bot from another, `look.rs`), and so are its numbers (`model.rs`).
//! A [`Life`] is what a face is over time, a pure function of its own seconds: whoever draws it
//! says when it is, asks when it moves next ([`Life::moving`], [`Life::next_event`]) and fills the
//! outlines of a [`Drawing`]. No clock, no colour of a theme and no toolkit is known here.

mod acts;
mod composed;
mod family;
mod geometry;
mod life;
mod look;
mod model;
mod part;
#[cfg(test)]
mod phone;
mod pieces;
#[cfg(test)]
mod redrawn_tests;
mod temper;
mod told;
mod worn;
#[cfg(test)]
mod worn_tests;

use std::time::Duration;

pub use family::{COLOUR_LABELS, Family, NOTHING_LEFT, kept_said};
pub use life::{Drawing, Layer, Life, Rgb, Sketch, seed_of};
pub use look::{
    Beard, Eyes, Glasses, Hair, HairColour, Locked, Look, Mark, Outfit, Sailor, Spacing, Style,
    Surprise, Temper, Top, hat_of,
};
pub use model::{EYE_INK, P, VIEW, free_shade};
pub use part::{Kept, Part, Shuffle, hat_for};
pub use pieces::{MOVED, Moved, NEW_PIECES, redrawn};
pub use told::{Scene, TEMPO, Told, stays, told};
pub use worn::Fill;

/// How long a new head or a new colour eases in: the kit's `COVER`, the cross-fade of the window's
/// palette, which a colour that follows the theme moves with (a test of the window holds the two
/// together).
pub const COVER: Duration = Duration::from_millis(420);

/// The kit's ease-out, which they move on.
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// The palette a face takes its colour from, by the names a bot's look keeps, each in its shade
/// (`0xrrggbb`), the same in every theme.
pub const PALETTE: [(&str, u32); 8] = [
    ("grey", 0x8b8f98),
    ("red", 0xe5534b),
    ("orange", 0xf0883e),
    ("yellow", 0xe3b341),
    ("green", 0x57ab5a),
    ("teal", 0x39c5bb),
    ("blue", 0x4f8cf7),
    ("purple", 0xa371f7),
];

/// The shade (`0xrrggbb`) of the colour of hair named `colour`, as a form shows it alone.
pub fn hair_shade(colour: &str) -> u32 {
    let mut style = Style::default();
    style.wear("hair_colour", colour);
    let [r, g, b] = worn::redrawn::hair_ink(style.hair_colour).map(|part| part as u32);
    r << 16 | g << 8 | b
}

/// The shape of a head.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Head {
    Squircle,
    Dome,
    Pill,
    Circle,
    /// A hexagon with soft corners.
    Hexagon,
    /// A rounded trapezoid.
    Tv,
    Bean,
    Egg,
    /// A capsule with ears.
    Eared,
    Cloud,
    /// A tall one, of the new faces alone.
    TallPill,
    // The three sailors' own ([`Sailor`]): no bot is offered them.
    Deckhand,
    SeaDog,
    Dandy,
}

impl Head {
    /// The new faces', in the order of [`NEW_PIECES`].
    pub const REDRAWN: [Self; 9] = [
        Self::Circle,
        Self::Squircle,
        Self::Tv,
        Self::Eared,
        Self::Pill,
        Self::TallPill,
        Self::Dome,
        Self::Egg,
        Self::Hexagon,
    ];

    /// Those of today's drawing, the phone's until #2717.
    pub const ALL: [Self; 10] = [
        Self::Squircle,
        Self::Dome,
        Self::Pill,
        Self::Circle,
        Self::Hexagon,
        Self::Tv,
        Self::Bean,
        Self::Egg,
        Self::Eared,
        Self::Cloud,
    ];

    /// The head's name, in lower case, as a bot's look keeps it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Squircle => "squircle",
            Self::Dome => "dome",
            Self::Pill => "pill",
            Self::Circle => "circle",
            Self::Hexagon => "hexagon",
            Self::Tv => "tv",
            Self::Bean => "bean",
            Self::Egg => "egg",
            Self::Eared => "eared",
            Self::Cloud => "cloud",
            Self::TallPill => "tall-pill",
            Self::Deckhand => "deckhand",
            Self::SeaDog => "sea-dog",
            Self::Dandy => "dandy",
        }
    }

    /// The new face's head for one a look names, one of before by the nearest ([`MOVED`]): none for a
    /// name of a later version.
    pub fn redrawn(name: &str) -> Option<Self> {
        let said = |family: &str| (family == "head").then_some(name);
        let (_, name) = pieces::redrawn(said).into_iter().next()?;
        Self::REDRAWN.into_iter().find(|head| head.name() == name)
    }

    /// Whether it is one of the three sailors', drawn as they were ([`Sailor`]).
    pub(crate) fn is_a_sailors(self) -> bool {
        matches!(self, Self::Deckhand | Self::SeaDog | Self::Dandy)
    }

    /// What the user reads for it on the phone: the window's words are in its own file.
    pub fn label(self) -> &'static str {
        match self {
            Self::Squircle => "Squircle",
            Self::Dome => "Dome",
            Self::Pill => "Pill",
            Self::Circle => "Circle",
            Self::Hexagon => "Soft hexagon",
            Self::Tv => "TV",
            Self::Bean => "Bean",
            Self::Egg => "Egg",
            Self::Eared => "Capsule with ears",
            Self::Cloud => "Cloud",
            Self::TallPill => "Tall pill",
            Self::Deckhand => "Deckhand",
            Self::SeaDog => "Sea dog",
            Self::Dandy => "Dandy",
        }
    }
}

/// What a face says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expression {
    /// At rest: lids at ease, the corners of its mouth just lifted.
    Awake,
    /// At rest for a while: the eyes closed, breathing now and then.
    Asleep,
    /// In its turn: it talks to itself.
    Busy,
    /// What it launched works: it watches something go by.
    Waiting,
    /// A message of it was not seen: it cannot keep still, then it is tired.
    Unread,
    /// Something waits for the user: wide eyes, the head tilted.
    Asking,
    /// Something broke: sad eyes, after a shake.
    Error,
    /// Its usage limit is reached: a frown, a huff now and then.
    Blocked,
    /// Getting ready: the eyes at two heights, hopping one after the other.
    Loading,
    /// Asleep, grey and dim, quite still.
    Offline,
    /// Something went well: happy eyes, after a hop. A reaction, never a state.
    Done,
}

impl Expression {
    pub const ALL: [Self; 11] = [
        Self::Awake,
        Self::Asleep,
        Self::Busy,
        Self::Waiting,
        Self::Unread,
        Self::Asking,
        Self::Error,
        Self::Blocked,
        Self::Loading,
        Self::Offline,
        Self::Done,
    ];

    /// The expression's name, in lower case.
    pub fn name(self) -> &'static str {
        match self {
            Self::Awake => "awake",
            Self::Asleep => "asleep",
            Self::Busy => "busy",
            Self::Waiting => "waiting",
            Self::Unread => "unread",
            Self::Asking => "asking",
            Self::Error => "error",
            Self::Blocked => "blocked",
            Self::Loading => "loading",
            Self::Offline => "offline",
            Self::Done => "done",
        }
    }

    /// The expression of this name ([`Expression::name`]). A machine of before 0.7.4 says
    /// `thinking` of a turn that thinks: a turn is busy.
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "thinking" => Some(Self::Busy),
            _ => Self::ALL.into_iter().find(|e| e.name() == name),
        }
    }

    /// What the face says, read aloud.
    pub fn label(self) -> &'static str {
        match self {
            Self::Awake => "Awake",
            Self::Asleep => "Asleep",
            Self::Busy => "Busy",
            Self::Waiting => "Waiting for its sessions",
            Self::Unread => "Has a message for you",
            Self::Asking => "Asking a question",
            Self::Error => "Error",
            Self::Blocked => "Blocked",
            Self::Loading => "Loading",
            Self::Offline => "Offline",
            Self::Done => "Done",
        }
    }
}

/// The sizes of a face, each with its own tuning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaceSize {
    /// 14 px, tuned as 16: an avatar beside a line of text (a bell's group, a session's row).
    Mini,
    /// 16 px: no glint.
    Tiny,
    /// 22 px, the main size: a row of a list.
    Small,
    /// 36 px, a bot's row of the sidebar (#2202): tuned between 22 and 40 px, with one glint.
    Row,
    /// 40 px: a second glint.
    Medium,
    /// 128 px: a page's header.
    Large,
}

impl FaceSize {
    /// The size of a face drawn `side` px: the slot's own (14, 16, 22, 36, 40), else the next
    /// one up.
    pub fn of_side(side: f32) -> Self {
        if side <= 14. {
            Self::Mini
        } else if side <= 16. {
            Self::Tiny
        } else if side <= 22. {
            Self::Small
        } else if side <= 36. {
            Self::Row
        } else if side <= 40. {
            Self::Medium
        } else {
            Self::Large
        }
    }

    /// Its side, in px.
    pub fn side(self) -> f32 {
        match self {
            Self::Mini => 14.,
            Self::Tiny => 16.,
            Self::Small => 22.,
            Self::Row => 36.,
            Self::Medium => 40.,
            Self::Large => 128.,
        }
    }
}
