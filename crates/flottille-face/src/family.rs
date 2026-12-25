//! The families a bot's face is chosen from, as the window and the phone both offer them: their order,
//! their words, their options, and what "Surprise me" keeps.

use super::look::{Eyes, Locked, Look, Mark, Temper, Top};
use super::{Head, PALETTE};

/// What the user reads for each colour of [`PALETTE`], in its order.
pub const COLOUR_LABELS: [&str; 8] = [
    "Grey", "Red", "Orange", "Yellow", "Green", "Teal", "Blue", "Purple",
];

/// What tells one bot from another, chosen in a grid each; the mouth is a switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Top,
    Head,
    Colour,
    Eyes,
    Mark,
    Temper,
}

impl Family {
    /// In the order of the form.
    pub const ALL: [Self; 6] = [
        Self::Top,
        Self::Head,
        Self::Colour,
        Self::Eyes,
        Self::Mark,
        Self::Temper,
    ];

    /// Its key in a look, and in the ids of the form.
    pub fn key(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Head => "head",
            Self::Colour => "colour",
            Self::Eyes => "eyes",
            Self::Mark => "mark",
            Self::Temper => "temper",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Top => "On the head",
            Self::Head => "Head",
            Self::Colour => "Colour",
            Self::Eyes => "Eyes",
            Self::Mark => "Mark",
            Self::Temper => "Temper",
        }
    }

    /// Its options, each by the name a look keeps and what the user reads.
    pub fn options(self) -> Vec<(&'static str, &'static str)> {
        match self {
            Self::Top => Top::ALL.iter().map(|v| (v.name(), v.label())).collect(),
            Self::Head => Head::ALL.iter().map(|v| (v.name(), v.label())).collect(),
            Self::Colour => {
                let labels = PALETTE.iter().zip(COLOUR_LABELS);
                labels.map(|((name, _), label)| (*name, label)).collect()
            }
            Self::Eyes => Eyes::ALL.iter().map(|v| (v.name(), v.label())).collect(),
            Self::Mark => Mark::ALL.iter().map(|v| (v.name(), v.label())).collect(),
            Self::Temper => Temper::ALL.iter().map(|v| (v.name(), v.label())).collect(),
        }
    }

    /// `look` with the option `at` of it.
    pub fn given(self, mut look: Look, at: usize) -> Look {
        match self {
            Self::Top => look.style.top = Top::ALL[at],
            Self::Head => look.head = Head::ALL[at],
            Self::Colour => look.colour = PALETTE[at].1,
            Self::Eyes => look.style.eyes = Eyes::ALL[at],
            Self::Mark => look.style.mark = Mark::ALL[at],
            Self::Temper => look.style.temper = Some(Temper::ALL[at]),
        }
        look
    }

    /// The option `look` has; none for a free colour, and for a face with no temper.
    pub fn chosen(self, look: &Look) -> Option<usize> {
        (0..self.options().len()).find(|at| self.given(*look, *at) == *look)
    }

    /// What its options are drawn on: the bot's face, without what the other grids put on it but
    /// for the head and the colour, which are seen under it.
    pub fn ground(self, mut look: Look) -> Look {
        look.style.temper = None;
        if !matches!(self, Self::Head | Self::Colour) {
            look.style.top = Top::None;
            look.style.mark = Mark::None;
        }
        // Its own is each option's: a choice in it draws none of them again.
        self.given(look, 0)
    }

    /// Its options in the order they are drawn: the hat suggested first.
    pub fn order(self, hat: Option<Top>) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.options().len()).collect();
        let first = hat.and_then(|hat| Top::ALL.iter().position(|top| *top == hat));
        if let Some(first) = first {
            order.remove(first);
            order.insert(0, first);
        }
        order
    }

    /// Whether it is locked, in `locked`.
    pub fn lock(self, locked: &mut Locked) -> &mut bool {
        match self {
            Self::Top => &mut locked.top,
            Self::Head => &mut locked.head,
            Self::Colour => &mut locked.colour,
            Self::Eyes => &mut locked.eyes,
            Self::Mark => &mut locked.mark,
            Self::Temper => &mut locked.temper,
        }
    }
}

/// What the maker says under "Surprise me".
pub fn kept_said(mut locked: Locked) -> String {
    let kept: Vec<String> = Family::ALL
        .into_iter()
        .filter(|family| *family.lock(&mut locked))
        .map(|family| family.title().to_lowercase())
        .collect();
    match kept.is_empty() {
        true => "Nothing is locked: everything changes.".to_owned(),
        false => format!("Keeps what is locked: {}.", kept.join(", ")),
    }
}

/// What it says when a surprise has nothing new to give.
pub const NOTHING_LEFT: &str = "Nothing new is left with what is locked. Open a padlock.";
