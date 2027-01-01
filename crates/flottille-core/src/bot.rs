//! A bot (`docs/bots.md`): someone the user talks to, its own object and not a session. Its
//! settings are a row of `bots`; its agent process runs as every agent's does, on a record of its
//! own in `agents` that shares its id and is in no project's tree.

use flottille_face::{Eyes, Mark, NEW_PIECES, Temper, Top};
use serde::{Deserialize, Serialize};

use crate::agent::GateMode;

/// The side of the square a bot's picture is kept at, in pixels.
pub const PICTURE_SIDE: u32 = 128;

/// The longest name a bot takes, in characters.
pub const NAME_MAX: usize = 40;

/// The days without movement after which a task wakes its bot, until its settings say otherwise
/// (`docs/bots.md`, "Tasks that do not move").
pub const STALE_DAYS: u32 = 3;
/// The most days a bot's setting takes: a task is blocked a few days at most, never months.
pub const STALE_DAYS_MAX: u32 = 30;

/// The size of its context, in tokens, past which a bot at rest compacts, whatever its window,
/// until its settings say another (`docs/bots.md`, "Its compaction").
pub const CEILING: u64 = 120_000;
/// The smallest ceiling a bot takes: the sessions' smallest maximum size (`docs/design.md` §5.8).
pub const CEILING_MIN: u64 = 20_000;

/// A bot as the store keeps it and the protocol shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bot {
    /// Opaque, given by the daemon; also the id of its agent's record.
    pub id: String,
    pub name: String,
    /// What the user wrote of what it may do alone: empty when it is made.
    pub role: String,
    pub look: Look,
    /// Ask, Auto or Full: what the gate does with its calls.
    pub mode: GateMode,
    /// The models of what it launches.
    pub models: Models,
    /// The projects it covers, its leave (`docs/bots.md`, "Its scope"): all, or one or more, none
    /// forced. It has no project of its own: it runs in a folder of its own.
    pub scope: Scope,
    /// The machine it runs on, by its name; `None` for this one.
    pub machine: Option<String>,
    /// The days an open task goes without movement before it wakes the bot, and again at each
    /// such period while it still does not move.
    #[serde(default = "stale_days")]
    pub stale_days: u32,
    /// Whether its page shows its work (its steps, its own text, what woke it) beside what it
    /// tells the user: off until the user turns it on, remembered per bot.
    #[serde(default)]
    pub show_work: bool,
    /// The size of its context, in tokens, past which it compacts at rest, whatever its window.
    #[serde(default = "ceiling")]
    pub ceiling: u64,
    /// Set apart from the user's other bots (`docs/bots.md`, "Bots between them"): it writes to
    /// none and takes no message of theirs.
    #[serde(default)]
    pub apart: bool,
    /// The account of its provider it runs on, by its name; `None` for the active one, which it
    /// follows (`docs/bots.md`, "Its account").
    #[serde(default)]
    pub account: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
}

/// The heads of before, by the name the store keeps: the phone draws them until #2717, the window the
/// new one nearest to each.
pub const FACE_HEADS: [&str; 10] = [
    "squircle", "dome", "pill", "circle", "hexagon", "tv", "bean", "egg", "eared", "cloud",
];

/// The palette a look takes its colour from, by name: the window's swatches. A face or an icon may
/// also take any colour, `#rrggbb` ([`is_hex`]).
pub const FACE_COLOURS: [&str; 8] = [
    "grey", "red", "orange", "yellow", "green", "teal", "blue", "purple",
];

/// The names of a face's look, by the key it keeps each family's under.
pub type FaceFamilies = Vec<(&'static str, Vec<&'static str>)>;

/// Every family of a face's look with the names it offers: those of `flottille-face`, the one place
/// that names them.
pub fn face_families() -> FaceFamilies {
    let mut families: FaceFamilies = (NEW_PIECES.iter())
        .map(|(family, pieces)| (*family, pieces.to_vec()))
        .collect();
    families.insert(1, ("colour", FACE_COLOURS.to_vec()));
    families
}

/// Those of before, which the phone draws and offers until #2717.
fn names_of_before() -> FaceFamilies {
    fn names<T: Copy>(all: &[T], name: fn(T) -> &'static str) -> Vec<&'static str> {
        all.iter().map(|value| name(*value)).collect()
    }
    vec![
        ("head", FACE_HEADS.to_vec()),
        ("eyes", names(Eyes::ALL, Eyes::name)),
        ("top", names(Top::ALL, Top::name)),
        ("mark", names(Mark::ALL, Mark::name)),
        ("temper", names(Temper::ALL, Temper::name)),
    ]
}

/// Every name a face's look takes: those it offers, and those of before, each drawn as the new one
/// nearest to it (`flottille_face::MOVED`).
pub fn face_names() -> FaceFamilies {
    let mut families = face_families();
    for (family, names) in names_of_before() {
        let known = families.iter_mut().find(|(known, _)| *known == family);
        let (_, taken) = known.expect("a family of before is one of the new");
        for name in names {
            if !taken.contains(&name) {
                taken.push(name);
            }
        }
    }
    families
}

/// What is wrong with the name `said` of `family`, when something is: not one it takes, said with
/// those it offers.
fn name_refusal_of(family: &str, said: &str) -> Option<String> {
    let of = |families: FaceFamilies| {
        let mut families = families.into_iter();
        families.find_map(|(known, names)| (known == family).then_some(names))
    };
    let taken = of(face_names())?;
    if taken.contains(&said) {
        return None;
    }
    let offered = of(face_families()).unwrap_or(taken).join(", ");
    Some(format!("a face's {family} is one of {offered}, not {said}"))
}

/// The expressions a face shows, by the name the window and its clients give them.
pub const FACE_EXPRESSIONS: [&str; 11] = [
    "awake", "asleep", "busy", "waiting", "unread", "asking", "error", "blocked", "loading",
    "offline", "done",
];

/// How long a bot is at rest, with nothing that changes, before its face dozes.
pub const DOZES_AFTER_MS: u64 = 10 * 60_000;

/// What is true of a bot now, which its face shows the first of ([`FaceMoment::expression`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FaceMoment {
    /// Its machine is off, and nothing else: a bot whose process was released is at rest.
    pub off: bool,
    /// Its process starts, or it compacts its context.
    pub starting: bool,
    /// Something of its tree waits for the user: a question, a request held for them, a vault
    /// entry asked.
    pub asks: bool,
    /// Its turn failed, its process died by itself, or its account is signed out, and it did not
    /// work since.
    pub failed: bool,
    /// Its usage limit is reached.
    pub limited: bool,
    /// Its own turn runs.
    pub works: bool,
    /// The user has not seen a message of it.
    pub unread: bool,
    /// A session or an agent it launched works, on any machine.
    pub launched: bool,
    /// Nothing changed for [`DOZES_AFTER_MS`].
    pub dozes: bool,
}

impl FaceMoment {
    /// The expression of a bot's face, of [`FACE_EXPRESSIONS`]: the first that holds. The daemon
    /// says it (`expression` of a bot, `bot.state`), the one answer every client shows. Done is
    /// none: it is a reaction ([`FACE_REACTIONS`]).
    pub fn expression(self) -> &'static str {
        [
            (self.off, "offline"),
            (self.starting, "loading"),
            (self.asks, "asking"),
            (self.failed, "error"),
            (self.limited, "blocked"),
            (self.works, "busy"),
            (self.unread, "unread"),
            (self.launched, "waiting"),
            (self.dozes, "asleep"),
        ]
        .into_iter()
        .find(|(holds, _)| *holds)
        .map_or("awake", |(_, expression)| expression)
    }
}

/// What a bot's face plays once over its state (`bot.reaction`).
pub const FACE_REACTIONS: [&str; 2] = ["done", "error"];

/// How far apart the reactions of one bot are.
pub const REACTIONS_APART_MS: u64 = 30_000;

/// What the face of a bot of a machine of before shows, which says no expression: by its state
/// ([`BotState::as_str`]) and whether the bell counts something of it that waits for the user;
/// loading while its state is not read.
pub fn face_expression(state: &str, waiting: bool) -> &'static str {
    FaceMoment {
        off: state == "offline",
        starting: !["offline", "working", "at_rest"].contains(&state),
        asks: waiting,
        works: state == "working",
        ..FaceMoment::default()
    }
    .expression()
}

/// `expression` as a machine or a client of before 0.7.4 knows it, which has a face for neither a
/// bot that waits for its sessions nor a message not seen.
pub fn face_expression_before(expression: &str) -> &str {
    match expression {
        "waiting" => "busy",
        "unread" => "awake",
        known => known,
    }
}

/// A bot's avatar: a colour, an icon of the kit, the user's picture, kept apart (a 128 px square
/// PNG) and never sent to an agent, or a face Flottille draws.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
// Most bots are a face, and there are few of them: a box would save nothing.
#[allow(clippy::large_enum_variant)]
pub enum Look {
    /// `#rrggbb`.
    Colour(String),
    /// An icon of the kit, by its name, drawn on the bot's colour.
    Icon(Icon),
    /// Its picture, read with `bot.show`.
    Picture(bool),
    /// A face: a head of [`face_names`] in one of [`FACE_COLOURS`] or any `#rrggbb`, whose expression
    /// follows the bot's state, with a mouth or not (none by default, and not written then: a look kept
    /// before the mouth reads as it was).
    Face {
        head: String,
        colour: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        mouth: bool,
        #[serde(flatten)]
        style: FaceStyle,
    },
}

/// What tells a face from another beside its head, its colour and its mouth (`docs/bots.md`, "Its
/// look"): each a name of [`face_names`], or one of a later version, which is kept and draws
/// nothing. A face has the first four, or none when its bot is one of before; it has one of the others
/// once a piece of its family was chosen, `none` included.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FaceStyle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eyes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temper: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hair: Option<String>,
    /// Its beard's and its brows' too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hair_colour: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beard: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glasses: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brows: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lashes: Option<String>,
    /// How far apart its eyes are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spacing: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outfit: Option<String>,
}

impl FaceStyle {
    /// It, with what it does not say as `had` says it. Once anything of it is said, the first four
    /// are, a plain face's for what is left: only a bot of before says none.
    pub fn over(self, had: &FaceStyle) -> FaceStyle {
        let style = self.or(had);
        match style == FaceStyle::default() {
            true => style,
            false => style.or(&FaceStyle::plain()),
        }
    }

    fn or(self, had: &FaceStyle) -> FaceStyle {
        let or = |said: Option<String>, had: &Option<String>| said.or_else(|| had.clone());
        FaceStyle {
            eyes: or(self.eyes, &had.eyes),
            top: or(self.top, &had.top),
            mark: or(self.mark, &had.mark),
            temper: or(self.temper, &had.temper),
            hair: or(self.hair, &had.hair),
            hair_colour: or(self.hair_colour, &had.hair_colour),
            beard: or(self.beard, &had.beard),
            glasses: or(self.glasses, &had.glasses),
            brows: or(self.brows, &had.brows),
            lashes: or(self.lashes, &had.lashes),
            spacing: or(self.spacing, &had.spacing),
            outfit: or(self.outfit, &had.outfit),
        }
    }

    /// A plain face's: the first four said, no new piece.
    pub fn plain() -> FaceStyle {
        FaceStyle {
            eyes: Some(Eyes::default().name().to_owned()),
            top: Some(Top::default().name().to_owned()),
            mark: Some(Mark::default().name().to_owned()),
            temper: Some(Temper::default().name().to_owned()),
            ..FaceStyle::default()
        }
    }

    /// Its new pieces alone, which a build of before drops.
    pub fn new_pieces(&self) -> FaceStyle {
        FaceStyle {
            eyes: None,
            top: None,
            mark: None,
            temper: None,
            ..self.clone()
        }
    }

    /// Each family it has a name of, with that name.
    fn said(&self) -> impl Iterator<Item = (&'static str, &str)> {
        [
            ("eyes", &self.eyes),
            ("top", &self.top),
            ("mark", &self.mark),
            ("temper", &self.temper),
            ("hair", &self.hair),
            ("hair_colour", &self.hair_colour),
            ("beard", &self.beard),
            ("glasses", &self.glasses),
            ("brows", &self.brows),
            ("lashes", &self.lashes),
            ("spacing", &self.spacing),
            ("outfit", &self.outfit),
        ]
        .into_iter()
        .filter_map(|(family, name)| Some((family, name.as_deref()?)))
    }

    /// What is wrong with a name of it that `had` does not hold already, when something is.
    fn refusal(&self, had: &FaceStyle) -> Option<String> {
        self.said()
            .filter(|said| !had.said().any(|had| had == *said))
            .find_map(|(family, name)| name_refusal_of(family, name))
    }
}

/// An icon look: the kit's icon by its name, on one of [`FACE_COLOURS`] or any `#rrggbb`. Said `{"name",
/// "colour"}`; an icon kept before it had a colour is said by its name alone, and has none (its
/// ground is grey).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "IconSaid", into = "IconSaid")]
pub struct Icon {
    pub name: String,
    pub colour: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum IconSaid {
    Named(String),
    Coloured { name: String, colour: String },
}

impl From<IconSaid> for Icon {
    fn from(said: IconSaid) -> Self {
        match said {
            IconSaid::Named(name) => Icon { name, colour: None },
            IconSaid::Coloured { name, colour } => Icon {
                name,
                colour: Some(colour),
            },
        }
    }
}

impl From<Icon> for IconSaid {
    fn from(icon: Icon) -> Self {
        match icon.colour {
            None => IconSaid::Named(icon.name),
            Some(colour) => IconSaid::Coloured {
                name: icon.name,
                colour,
            },
        }
    }
}

/// Whether `colour` is `#rrggbb`.
pub fn is_hex(colour: &str) -> bool {
    colour
        .strip_prefix('#')
        .is_some_and(|hex| hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()))
}

impl Look {
    /// The face it becomes now that the faces are drawn again: each piece of before by the new one
    /// nearest to it (`flottille_face::MOVED`). None when it has none, and for any other look.
    pub fn redrawn(&self) -> Option<Look> {
        let Look::Face {
            head,
            colour,
            mouth,
            style,
        } = self
        else {
            return None;
        };
        let said = |family: &str| match family {
            "head" => Some(head.as_str()),
            _ => style
                .said()
                .find(|(of, _)| *of == family)
                .map(|(_, name)| name),
        };
        let pieces = flottille_face::redrawn(said);
        let piece = |family: &str| {
            let found = pieces.iter().find(|(of, _)| *of == family);
            found.map(|(_, piece)| (*piece).to_owned())
        };
        // A piece with no heir becomes nothing; a name of a later version stays as it is.
        let heir = |family: &str, name: &Option<String>| {
            let said = name.as_deref()?;
            let kept = || match name_refusal_of(family, said) {
                Some(_) => said.to_owned(),
                None => "none".to_owned(),
            };
            Some(piece(family).unwrap_or_else(kept))
        };
        let given = FaceStyle {
            hair: piece("hair"),
            hair_colour: piece("hair_colour"),
            beard: piece("beard"),
            glasses: piece("glasses"),
            brows: piece("brows"),
            lashes: piece("lashes"),
            spacing: piece("spacing"),
            outfit: piece("outfit"),
            ..FaceStyle::default()
        };
        let look = Look::Face {
            head: heir("head", &Some(head.clone())).unwrap_or_default(),
            colour: colour.clone(),
            mouth: *mouth,
            style: FaceStyle {
                eyes: heir("eyes", &style.eyes),
                top: heir("top", &style.top),
                mark: heir("mark", &style.mark),
                ..given.or(style)
            },
        };
        (look != *self).then_some(look)
    }

    /// The look as a client draws it, its kind first and nothing left to a default:
    /// `{"kind": "face", "head", "colour", "mouth", "eyes", "top", "mark", "temper"}` (`temper`
    /// null for a face nobody gave one), with each new piece it has,
    /// `{"kind": "icon", "icon", "colour"}` (no colour for an icon kept
    /// before it had one), `{"kind": "colour", "colour"}`, or `{"kind": "picture"}`.
    pub fn appearance(&self) -> serde_json::Value {
        use serde_json::json;
        match self {
            Look::Colour(colour) => json!({"kind": "colour", "colour": colour}),
            Look::Icon(Icon { name, colour }) => {
                json!({"kind": "icon", "icon": name, "colour": colour})
            }
            Look::Picture(_) => json!({"kind": "picture"}),
            Look::Face {
                head,
                colour,
                mouth,
                style,
            } => {
                // No temper is said as such: that face draws as it did before there was any.
                let temper = &style.temper;
                let new = style.new_pieces();
                let style = style.clone().over(&FaceStyle::plain());
                let mut said = json!({
                    "kind": "face", "head": head, "colour": colour, "mouth": mouth,
                    "eyes": style.eyes, "top": style.top, "mark": style.mark,
                    "temper": temper,
                });
                for (family, name) in new.said() {
                    said[family] = name.into();
                }
                said
            }
        }
    }

    /// What a face has beside its head, its colour and its mouth; nothing for another look.
    pub fn style(&self) -> FaceStyle {
        match self {
            Look::Face { style, .. } => style.clone(),
            _ => FaceStyle::default(),
        }
    }

    /// The look with `style` in the place of what it has, when it is a face.
    pub fn with_style(self, style: FaceStyle) -> Look {
        match self {
            Look::Face {
                head,
                colour,
                mouth,
                ..
            } => Look::Face {
                head,
                colour,
                mouth,
                style,
            },
            look => look,
        }
    }

    /// What is wrong with the look, when something is.
    pub fn refusal(&self) -> Option<String> {
        self.refusal_over(&FaceStyle::default())
    }

    /// What is wrong with the look given to a bot whose face has `had`, when something is: a name of
    /// a later version it has already is no one's mistake.
    pub fn refusal_over(&self, had: &FaceStyle) -> Option<String> {
        match self {
            Look::Colour(colour) => {
                (!is_hex(colour)).then(|| format!("a colour is #rrggbb, not {colour}"))
            }
            Look::Icon(Icon { name, colour }) => {
                if name.trim().is_empty() || name.len() > 64 {
                    Some("an icon is named by the kit's name for it".to_owned())
                } else {
                    colour
                        .as_ref()
                        .filter(|colour| {
                            !FACE_COLOURS.contains(&colour.as_str()) && !is_hex(colour)
                        })
                        .map(|colour| {
                            format!(
                                "an icon's colour is one of {} or #rrggbb, not {colour}",
                                FACE_COLOURS.join(", ")
                            )
                        })
                }
            }
            Look::Picture(_) => None,
            Look::Face {
                head,
                colour,
                style,
                ..
            } => {
                if let Some(why) = name_refusal_of("head", head) {
                    Some(why)
                } else if !FACE_COLOURS.contains(&colour.as_str()) && !is_hex(colour) {
                    Some(format!(
                        "a face's colour is one of {} or #rrggbb, not {colour}",
                        FACE_COLOURS.join(", ")
                    ))
                } else {
                    style.refusal(had)
                }
            }
        }
    }

    /// The face look `face:<head>:<colour>[:mouth]` says, as the command line writes it; why
    /// not, when it is not one.
    pub fn face_of(said: &str) -> Result<Look, String> {
        let mut parts = said.split(':');
        let mouth = |word: Option<&str>| match word.map(|w| w.trim().to_lowercase()) {
            None => Some(false),
            Some(word) if word == "mouth" => Some(true),
            Some(_) => None,
        };
        let look = match (
            parts.next(),
            parts.next(),
            parts.next(),
            mouth(parts.next()),
            parts.next(),
        ) {
            (Some("face"), Some(head), Some(colour), Some(mouth), None) => Look::Face {
                head: head.trim().to_lowercase(),
                colour: colour.trim().to_lowercase(),
                mouth,
                style: FaceStyle::default(),
            },
            _ => {
                return Err(format!(
                    "a look is face:<head>:<colour>[:mouth], not {said}"
                ));
            }
        };
        match look.refusal() {
            Some(why) => Err(why),
            None => Ok(look),
        }
    }
}

/// The projects a bot covers: every one, as they are registered, or a list of them. Inside it the
/// bot acts on every root session with no leave of its own; outside it, it is refused before
/// anything is asked. JSON: `"all"` or `["app", "site"]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    All,
    Projects(Vec<String>),
}

impl Scope {
    /// Whether it covers the project `project`.
    pub fn covers(&self, project: &str) -> bool {
        match self {
            Scope::All => true,
            Scope::Projects(projects) => projects.iter().any(|named| named == project),
        }
    }

    /// The scope with each project once, trimmed, in the order given; `None` for a list that
    /// names none, which no bot has.
    pub fn tidied(self) -> Option<Scope> {
        match self {
            Scope::All => Some(Scope::All),
            Scope::Projects(projects) => {
                let mut kept: Vec<String> = Vec::new();
                for project in projects {
                    let project = project.trim().to_owned();
                    if !project.is_empty() && !kept.contains(&project) {
                        kept.push(project);
                    }
                }
                (!kept.is_empty()).then_some(Scope::Projects(kept))
            }
        }
    }

    /// What the refusals say of it: `all projects`, or the projects, `app, site`.
    pub fn said(&self) -> String {
        match self {
            Scope::All => "all projects".to_owned(),
            Scope::Projects(projects) => projects.join(", "),
        }
    }
}

impl Serialize for Scope {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Scope::All => serializer.serialize_str("all"),
            Scope::Projects(projects) => projects.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for Scope {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Scope, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Given {
            Word(String),
            Projects(Vec<String>),
        }
        match Given::deserialize(deserializer)? {
            Given::Word(word) if word == "all" => Ok(Scope::All),
            Given::Word(word) => Err(serde::de::Error::custom(format!(
                "a scope is \"all\" or a list of projects, not {word:?}"
            ))),
            Given::Projects(projects) => Ok(Scope::Projects(projects)),
        }
    }
}

/// The models of a bot: its own and the defaults of what it launches; `None` is the provider's
/// default. Each names its provider, always said, `null` when it names none: that the key is there
/// tells a client that a provider can be chosen here.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Models {
    /// The model the bot itself runs on.
    #[serde(default)]
    pub bot: Option<String>,
    pub sessions: Option<String>,
    pub helpers: Option<String>,
    /// The provider the bot runs on, or is about to: its agent record's, never a copy of it, so
    /// that writing a bot changes none (`Store::update_bot`).
    #[serde(default)]
    pub bot_provider: Option<String>,
    /// The providers of what it launches, the bot's own when unsaid.
    #[serde(default)]
    pub sessions_provider: Option<String>,
    #[serde(default)]
    pub helpers_provider: Option<String>,
    /// The effort of each, the model's own when unsaid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sessions_effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub helpers_effort: Option<String>,
    /// The models it may use for its sessions, and for its helpers, the usual one first
    /// (`docs/bots.md`, "The models it may use"): empty while the user chose none. The model, the
    /// provider and the effort above are the first line's, which is all a version before knows.
    #[serde(default)]
    pub sessions_models: Vec<ModelLine>,
    #[serde(default)]
    pub helpers_models: Vec<ModelLine>,
    /// Its helpers follow the list of its sessions, whatever it becomes: theirs is empty, and their
    /// former setting is its sessions'.
    #[serde(default)]
    pub helpers_as_sessions: bool,
}

impl Models {
    /// What a file of models says (`new-bot.toml`).
    pub fn parse(text: &str) -> Result<Models, String> {
        toml::from_str(text).map_err(|error| error.message().to_owned())
    }

    pub fn to_toml(&self) -> Result<String, String> {
        toml::to_string_pretty(self).map_err(|error| error.to_string())
    }
}

/// The longest a model's "what it is for" is, in characters.
pub const MODEL_FOR_MAX: usize = 200;

/// A model a bot may use.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelLine {
    /// The bot's own when unsaid.
    #[serde(default)]
    pub provider: Option<String>,
    pub model: String,
    /// The one of a launch that names none; the model's own when unsaid.
    #[serde(default)]
    pub effort: Option<String>,
    /// What it is for: what its provider says of it while the user said nothing, empty when they
    /// took it away.
    #[serde(default, rename = "for")]
    pub what_for: Option<String>,
}

/// The former setting of what a bot launches: a provider, a model and an effort.
type Former<'a> = (
    &'a mut Option<String>,
    &'a mut Option<String>,
    &'a mut Option<String>,
);

impl Models {
    /// Its two lists, that of its sessions first, each with the former setting beside it.
    fn lists(&mut self) -> [(&mut Vec<ModelLine>, Former<'_>); 2] {
        [
            (
                &mut self.sessions_models,
                (
                    &mut self.sessions_provider,
                    &mut self.sessions,
                    &mut self.sessions_effort,
                ),
            ),
            (
                &mut self.helpers_models,
                (
                    &mut self.helpers_provider,
                    &mut self.helpers,
                    &mut self.helpers_effort,
                ),
            ),
        ]
    }

    /// Has the lists follow the former settings, which a version or a client of before changed
    /// alone: the model it says is the usual one, in the place of the one that was unless the list
    /// has it already, and none is no list.
    pub fn follow_former(&mut self) {
        self.mirror_sessions();
        let own = !self.helpers_as_sessions;
        for (lines, (provider, model, effort)) in
            self.lists().into_iter().take(1 + usize::from(own))
        {
            let Some(model) = model.clone() else {
                lines.clear();
                continue;
            };
            let said = ModelLine {
                provider: provider.clone(),
                model,
                effort: effort.clone(),
                what_for: None,
            };
            let same =
                |line: &ModelLine| line.provider == said.provider && line.model == said.model;
            if lines
                .first()
                .is_some_and(|first| same(first) && first.effort == said.effort)
            {
                continue;
            }
            let known = lines
                .iter()
                .position(|line| same(line) && line.effort == said.effort)
                .or_else(|| lines.iter().position(same));
            let what_for = match known {
                Some(at) => lines.remove(at).what_for,
                None => {
                    if !lines.is_empty() {
                        lines.remove(0);
                    }
                    None
                }
            };
            lines.insert(0, ModelLine { what_for, ..said });
        }
    }

    /// Has the former settings say the first line of each list, for a version of before.
    pub fn lead_former(&mut self) {
        let own = !self.helpers_as_sessions;
        for (lines, (provider, model, effort)) in
            self.lists().into_iter().take(1 + usize::from(own))
        {
            match lines.first() {
                Some(first) => {
                    provider.clone_from(&first.provider);
                    *model = Some(first.model.clone());
                    effort.clone_from(&first.effort);
                }
                None => *model = None,
            }
        }
        self.mirror_sessions();
    }

    /// The former setting of its helpers while they follow its sessions: theirs.
    fn mirror_sessions(&mut self) {
        if self.helpers_as_sessions {
            self.helpers_models.clear();
            self.helpers.clone_from(&self.sessions);
            self.helpers_provider.clone_from(&self.sessions_provider);
            self.helpers_effort.clone_from(&self.sessions_effort);
        }
    }

    /// The models it may use for its sessions, or for its helpers.
    pub fn list(&self, session: bool) -> &[ModelLine] {
        match session || self.helpers_as_sessions {
            true => &self.sessions_models,
            false => &self.helpers_models,
        }
    }

    /// Why its lists cannot be kept, when they cannot.
    pub fn lines_refusal(&self) -> Option<String> {
        let own = self.bot_provider.as_ref();
        [&self.sessions_models, &self.helpers_models]
            .into_iter()
            .find_map(|lines| {
                let said = |line: &ModelLine| {
                    let provider = line.provider.as_ref().or(own).cloned();
                    (provider, line.model.clone(), line.effort.clone())
                };
                lines.iter().enumerate().find_map(|(at, line)| {
                    let what_for = line.what_for.as_deref().unwrap_or_default();
                    if line.model.trim().is_empty() {
                        return Some("a line of the models a bot may use names a model".to_owned());
                    }
                    if lines[..at].iter().any(|other| said(other) == said(line)) {
                        return Some(format!("{} is in the list twice", line.model));
                    }
                    if what_for.contains(['\n', '\r']) {
                        return Some(format!("what {} is for is one line", line.model));
                    }
                    (what_for.chars().count() > MODEL_FOR_MAX).then(|| {
                        format!(
                            "what {} is for is {MODEL_FOR_MAX} characters at most",
                            line.model
                        )
                    })
                })
            })
    }
}

/// What a bot is doing, as its row and its page say.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BotState {
    /// A turn runs.
    Working,
    /// Nothing to answer: its process is kept or released.
    AtRest,
    /// Its process failed or its machine is off: it comes back by itself.
    Offline,
}

impl BotState {
    pub fn as_str(self) -> &'static str {
        match self {
            BotState::Working => "working",
            BotState::AtRest => "at_rest",
            BotState::Offline => "offline",
        }
    }
}

fn stale_days() -> u32 {
    STALE_DAYS
}

/// What is wrong with a bot's days without movement, when something is.
pub fn stale_days_refusal(days: u32) -> Option<String> {
    (!(1..=STALE_DAYS_MAX).contains(&days)).then(|| {
        format!("a task counts as not moving after 1 to {STALE_DAYS_MAX} days, not {days}")
    })
}

fn ceiling() -> u64 {
    CEILING
}

/// What is wrong with a bot's ceiling, when something is.
pub fn ceiling_refusal(tokens: u64) -> Option<String> {
    (tokens < CEILING_MIN)
        .then(|| format!("a bot's ceiling is a number of tokens from {CEILING_MIN}, not {tokens}"))
}

/// What is wrong with a bot's name, when something is.
pub fn name_refusal(name: &str) -> Option<String> {
    let name = name.trim();
    if name.is_empty() {
        return Some("a bot has a name".to_owned());
    }
    if name.chars().count() > NAME_MAX {
        return Some(format!("a bot's name is {NAME_MAX} characters at most"));
    }
    name.contains(['\n', '\r'])
        .then(|| "a bot's name is one line".to_owned())
}

/// How long a sentence of a role may be to be offered whole as a first message.
const ROUTINE_MAX: usize = 160;

/// The first sentence of a role that gives the bot a routine: one that says how often (`every Friday`,
/// `chaque matin`, `daily`). Its page offers it as its first message (`docs/bots.md`, "Made, it says
/// hello").
pub fn routine_said(role: &str) -> Option<String> {
    const OFTEN: [&str; 5] = ["hourly", "daily", "nightly", "weekly", "monthly"];
    const EACH: [&str; 5] = ["every", "each", "chaque", "les", "par"];
    const TIMES: [&str; 34] = [
        "hour",
        "day",
        "morning",
        "evening",
        "night",
        "weekday",
        "week",
        "month",
        "monday",
        "tuesday",
        "wednesday",
        "thursday",
        "friday",
        "saturday",
        "sunday",
        "heure",
        "jour",
        "matin",
        "soir",
        "nuit",
        "semaine",
        "mois",
        "lundi",
        "mardi",
        "mercredi",
        "jeudi",
        "vendredi",
        "samedi",
        "dimanche",
        "minute",
        "afternoon",
        "noon",
        "midi",
        "weekend",
    ];
    let says = |sentence: &str| {
        let words = sentence.to_lowercase();
        let words: Vec<&str> = words
            .split(|letter: char| !letter.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .collect();
        let time = |word: &str| {
            TIMES.contains(&word)
                || word
                    .strip_suffix('s')
                    .is_some_and(|one| TIMES.contains(&one))
        };
        words.iter().any(|word| OFTEN.contains(word))
            // `every day`, `every 2 hours`, `tous les lundis`.
            || words.windows(2).any(|two| EACH.contains(&two[0]) && time(two[1]))
            || words.windows(3).any(|three| {
                EACH.contains(&three[0])
                    && three[1].chars().all(|digit| digit.is_ascii_digit())
                    && time(three[2])
            })
    };
    role.split_inclusive(['.', '!', '?', '\n', ';'])
        .map(str::trim)
        .find(|sentence| sentence.chars().count() <= ROUTINE_MAX && says(sentence))
        .map(str::to_owned)
}

/// A bot's task (`docs/bots.md`, "Its tasks"): its own tracking of a piece of work under way, to its
/// end, which the user sees and never manages. It belongs to the bot that made it, alone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotTask {
    /// Given by the store, one count for every bot's.
    pub id: u64,
    pub bot: String,
    pub title: String,
    pub state: TaskState,
    /// The sessions attached to it, by their ids, in the order they were.
    pub sessions: Vec<String>,
    /// Its pull requests and its tickets, as the bot linked them, in the order it did (#2126): each
    /// in at most one open task of its bot.
    pub pulls: Vec<String>,
    pub tickets: Vec<String>,
    /// What proves it done, as it is said: a link, or the name of what `proof_file` keeps.
    pub proof: Option<String>,
    /// The file kept of a proof that is no link (#2224).
    pub proof_file: Option<ProofFile>,
    /// Why it was dropped.
    pub reason: Option<String>,
    /// Its card was posted in the bot's conversation: work on it started.
    pub carded: bool,
    /// When Flottille last woke the bot because the task had not moved; written by the watch
    /// alone, never by a change of the task.
    pub woken_at: Option<u64>,
    /// The last turn seen of each session attached, by its id: what it counts from once no
    /// machine lists it any more. Written by the watch alone.
    pub seen: std::collections::BTreeMap<String, u64>,
    /// The handoff of the last session its bot stopped before its work was done (#2077): what
    /// the next session for it is given. Written by Flottille alone, never by a change of the task.
    pub handoff: Option<TaskHandoff>,
    /// Whom it waits for, other than the user (#2614): kept beside its state, `in_progress` then,
    /// which is what a former build and a former client read.
    pub waits_for: Option<TaskWait>,
    pub created_at: u64,
    pub updated_at: u64,
}

/// Whom a task waits for, what for and since when, as its bot said it: the names and the words are
/// the bot's own, and Flottille keeps the time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskWait {
    pub by: Vec<String>,
    /// What for, in words: `review of #12`.
    pub why: String,
    pub since: u64,
    /// The bot was told that it lasts: once for a wait. Written by the watch alone.
    #[serde(default)]
    pub told: bool,
}

/// What is kept of a task's proof that is no link (`docs/bots.md`, "Its tasks"): the file proved
/// with as it was, a session's report or a run's output, served by `agent.file`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProofFile {
    /// The number of the `bot.task_proof` event that keeps it.
    pub shown: u64,
    /// The name its copy is opened under.
    pub name: String,
}

/// What a session its bot stopped left its task (`docs/bots.md`, "Its tasks"): the short text it
/// wrote in its last turn, or why it wrote none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskHandoff {
    /// The session asked for it, by its id, and its title then.
    pub session: String,
    pub title: String,
    pub state: HandoffState,
    /// The handoff, masked, once written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Why there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// When it was asked, then when it was written or given up.
    pub at: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandoffState {
    /// The session was asked for it, and its last turn runs.
    Asked,
    Written,
    /// It wrote none: killed, failed, or out of time.
    None,
}

/// Where a task stands, as its bot judges it: no copy of its sessions' states.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    ToDo,
    InProgress,
    /// The bot asked the user something the task needs.
    WaitingForYou,
    Done,
    Dropped,
}

impl TaskState {
    pub const ALL: [TaskState; 5] = [
        TaskState::ToDo,
        TaskState::InProgress,
        TaskState::WaitingForYou,
        TaskState::Done,
        TaskState::Dropped,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            TaskState::ToDo => "to_do",
            TaskState::InProgress => "in_progress",
            TaskState::WaitingForYou => "waiting_for_you",
            TaskState::Done => "done",
            TaskState::Dropped => "dropped",
        }
    }

    pub fn parse(text: &str) -> Option<TaskState> {
        TaskState::ALL
            .into_iter()
            .find(|state| state.as_str() == text)
    }

    /// Done and dropped tasks leave the list for the history.
    pub fn is_open(self) -> bool {
        !matches!(self, TaskState::Done | TaskState::Dropped)
    }
}

impl Bot {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self).expect("a bot is always JSON")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_routine_is_the_sentence_of_a_role_that_says_how_often() {
        let said = |role: &str| routine_said(role);
        assert_eq!(
            said("Keeps the recipe site running. Every Friday, say what changed."),
            Some("Every Friday, say what changed.".to_owned())
        );
        for role in [
            "A weekly report of the garden",
            "Looks at the queue every 2 hours",
            "Chaque matin, lis les tickets",
            "Fais le point tous les lundis",
        ] {
            assert_eq!(said(role).as_deref(), Some(role));
        }
        for role in [
            "",
            "Reviews each pull request",
            "Answers every question, and asks me first",
            "Lit les tickets du projet",
        ] {
            assert_eq!(said(role), None, "{role}");
        }
    }

    #[test]
    fn a_face_of_before_becomes_the_nearest_new_one() {
        let face = |said: serde_json::Value| -> Look {
            serde_json::from_value(serde_json::json!({ "face": said })).unwrap()
        };
        let becomes = |said, new| assert_eq!(face(said).redrawn(), Some(face(new)));
        use serde_json::json;
        becomes(
            json!({"head": "cloud", "colour": "teal", "mouth": true, "eyes": "lashes",
                "top": "bun", "mark": "sea-beard", "temper": "shy"}),
            json!({"head": "circle", "colour": "teal", "mouth": true, "eyes": "round",
                "top": "none", "mark": "none", "temper": "shy", "lashes": "lashes",
                "hair": "tied-back", "beard": "short", "hair_colour": "grey"}),
        );
        // What has no heir goes; a name of a later version, and a piece chosen since, stay.
        becomes(
            json!({"head": "star", "colour": "#12ab34", "eyes": "close-set", "top": "wizard",
                "mark": "halo", "temper": "calm", "outfit": "cape", "hair": "curls"}),
            json!({"head": "star", "colour": "#12ab34", "eyes": "calm", "top": "none",
                "mark": "halo", "temper": "calm", "outfit": "cape", "hair": "curls",
                "spacing": "close"}),
        );
        let same = json!({"head": "circle", "colour": "red", "eyes": "tall", "top": "cat",
            "mark": "whiskers", "temper": "proud"});
        assert_eq!(face(same).redrawn(), None);
        assert_eq!(
            face(json!({"head": "egg", "colour": "red"})).redrawn(),
            None
        );
        assert_eq!(Look::Picture(true).redrawn(), None);
    }

    #[test]
    fn the_expression_is_the_first_state_that_holds() {
        type Hold = fn(&mut FaceMoment);
        let lines: [(Hold, &str); 9] = [
            (|now| now.off = true, "offline"),
            (|now| now.starting = true, "loading"),
            (|now| now.asks = true, "asking"),
            (|now| now.failed = true, "error"),
            (|now| now.limited = true, "blocked"),
            (|now| now.works = true, "busy"),
            (|now| now.unread = true, "unread"),
            (|now| now.launched = true, "waiting"),
            (|now| now.dozes = true, "asleep"),
        ];
        assert_eq!(FaceMoment::default().expression(), "awake");
        for (at, (hold, expression)) in lines.iter().enumerate() {
            let mut alone = FaceMoment::default();
            hold(&mut alone);
            assert_eq!(alone.expression(), *expression);
            assert!(FACE_EXPRESSIONS.contains(expression));
            // With its neighbour, and with all that come after it.
            if let Some((next, _)) = lines.get(at + 1) {
                let mut both = alone;
                next(&mut both);
                assert_eq!(both.expression(), *expression, "over its neighbour");
            }
            let mut all = FaceMoment::default();
            lines[at..].iter().for_each(|(hold, _)| hold(&mut all));
            assert_eq!(all.expression(), *expression, "over all that follow");
        }
    }

    #[test]
    fn a_bot_of_a_machine_of_before_has_the_face_of_its_state() {
        assert_eq!(face_expression("at_rest", false), "awake");
        assert_eq!(face_expression("working", false), "busy");
        assert_eq!(face_expression("working", true), "asking");
        assert_eq!(face_expression("offline", true), "offline");
        assert_eq!(face_expression("", true), "loading");
    }

    #[test]
    fn a_client_of_before_shows_a_face_it_knows() {
        // The expressions 0.7.3 knows.
        let known = [
            "asleep", "thinking", "busy", "asking", "offline", "loading", "done", "error",
            "blocked", "awake",
        ];
        for expression in FACE_EXPRESSIONS {
            let said = face_expression_before(expression);
            assert!(known.contains(&said), "{expression}: {said}");
            assert!(!known.contains(&expression) || said == expression);
        }
    }

    #[test]
    fn a_looks_appearance_says_its_kind_and_all_it_is_made_of() {
        let face = Look::Face {
            head: "dome".into(),
            colour: "teal".into(),
            mouth: false,
            style: FaceStyle::default(),
        };
        assert_eq!(
            face.appearance(),
            json!({"kind": "face", "head": "dome", "colour": "teal", "mouth": false,
                "eyes": "round", "top": "none", "mark": "none", "temper": null})
        );
        assert_eq!(Look::Picture(true).appearance(), json!({"kind": "picture"}));
        assert_eq!(
            Look::Icon(Icon {
                name: "key".into(),
                colour: Some("blue".into())
            })
            .appearance(),
            json!({"kind": "icon", "icon": "key", "colour": "blue"})
        );
    }

    fn line(model: &str, what_for: &str) -> ModelLine {
        ModelLine {
            provider: Some("claude".into()),
            model: model.into(),
            effort: None,
            what_for: Some(what_for.into()),
        }
    }

    #[test]
    fn a_client_of_before_changes_the_usual_model_and_the_rest_of_the_list_is_kept() {
        let listed = || {
            let mut models = Models {
                sessions_models: vec![line("opus", "hard work"), line("haiku", "small tasks")],
                ..Models::default()
            };
            models.lead_former();
            models
        };
        let names = |models: &Models| -> Vec<String> {
            let lines = models.sessions_models.iter();
            lines.map(|line| line.model.clone()).collect()
        };
        let mut kept = listed();
        assert_eq!(kept.sessions.as_deref(), Some("opus"));
        kept.follow_former();
        assert_eq!(kept, listed(), "nothing said, nothing changed");

        let mut another = listed();
        another.sessions = Some("sonnet".into());
        another.follow_former();
        assert_eq!(names(&another), ["sonnet", "haiku"]);
        assert_eq!(another.sessions_models[0].what_for, None);

        let mut one_of_it = listed();
        one_of_it.sessions = Some("haiku".into());
        one_of_it.follow_former();
        assert_eq!(names(&one_of_it), ["haiku", "opus"]);
        let first = &one_of_it.sessions_models[0];
        assert_eq!(first.what_for.as_deref(), Some("small tasks"));

        let mut none = listed();
        none.sessions = None;
        none.follow_former();
        assert!(none.sessions_models.is_empty());
    }

    #[test]
    fn helpers_as_its_sessions_follow_the_list_and_keep_no_copy() {
        let mut models = Models {
            sessions_models: vec![line("opus", "hard work"), line("haiku", "small tasks")],
            helpers_models: vec![line("sonnet", "reads")],
            helpers_as_sessions: true,
            ..Models::default()
        };
        models.lead_former();
        assert_eq!(models.list(false), models.sessions_models);
        assert!(models.helpers_models.is_empty());
        // What a version before launches a helper on.
        assert_eq!(models.helpers.as_deref(), Some("opus"));

        models.sessions = Some("sonnet".into());
        models.follow_former();
        assert_eq!(models.list(false)[0].model, "sonnet");
        assert_eq!(models.helpers.as_deref(), Some("sonnet"));
    }

    #[test]
    fn a_list_names_each_model_once_with_words_of_one_line() {
        let refusal = |lines: Vec<ModelLine>| {
            Models {
                bot_provider: Some("claude".into()),
                helpers_models: lines,
                ..Models::default()
            }
            .lines_refusal()
        };
        let high = ModelLine {
            effort: Some("high".into()),
            ..line("opus", "")
        };
        assert_eq!(refusal(vec![line("opus", "hard work"), high]), None);
        let own = ModelLine {
            provider: None,
            ..line("opus", "")
        };
        for lines in [
            vec![line("opus", "hard work"), own],
            vec![line("opus", "two\nlines")],
            vec![line("opus", &"a".repeat(MODEL_FOR_MAX + 1))],
            vec![line(" ", "")],
        ] {
            assert!(refusal(lines.clone()).is_some(), "{lines:?}");
        }
    }

    #[test]
    fn a_released_client_reads_the_models_and_theirs_read_with_no_provider() {
        /// The models as 0.7.8 reads them.
        #[derive(Debug, PartialEq, Deserialize)]
        struct ModelsOf078 {
            #[serde(default)]
            bot: Option<String>,
            sessions: Option<String>,
            helpers: Option<String>,
            #[serde(default)]
            bot_effort: Option<String>,
        }
        let models = Models {
            bot: Some("gpt".into()),
            bot_provider: Some("codex".into()),
            sessions_provider: Some("claude".into()),
            ..Models::default()
        };
        let said = serde_json::to_value(&models).unwrap();
        assert_eq!(said["helpers_provider"], serde_json::Value::Null);
        assert!(said.get("helpers_provider").is_some(), "always said");
        assert_eq!(
            serde_json::from_value::<ModelsOf078>(said).unwrap(),
            ModelsOf078 {
                bot: Some("gpt".into()),
                sessions: None,
                helpers: None,
                bot_effort: None,
            }
        );
        let theirs = json!({"bot": "opus", "sessions": null, "helpers": null});
        let theirs: Models = serde_json::from_value(theirs).unwrap();
        assert_eq!(theirs.bot_provider, None);
        assert_eq!(theirs.sessions_provider, None);
    }

    #[test]
    fn a_look_is_a_colour_an_icon_or_a_picture() {
        assert_eq!(
            serde_json::to_value(Look::Colour("#3b82f6".into())).unwrap(),
            serde_json::json!({"colour": "#3b82f6"})
        );
        assert_eq!(
            serde_json::from_value::<Look>(serde_json::json!({"icon": "sparkles"})).unwrap(),
            Look::Icon(Icon {
                name: "sparkles".into(),
                colour: None
            })
        );
        assert!(Look::Colour("blue".into()).refusal().is_some());
        assert!(Look::Colour("#3b82f6".into()).refusal().is_none());
    }

    #[test]
    fn an_icon_look_carries_the_bots_colour() {
        let look = Look::Icon(Icon {
            name: "bell".into(),
            colour: Some("teal".into()),
        });
        let said = serde_json::json!({"icon": {"name": "bell", "colour": "teal"}});
        assert_eq!(serde_json::to_value(&look).unwrap(), said);
        assert_eq!(serde_json::from_value::<Look>(said).unwrap(), look);
        assert!(look.refusal().is_none());
        let pink = Look::Icon(Icon {
            name: "bell".into(),
            colour: Some("pink".into()),
        });
        assert!(pink.refusal().is_some(), "a colour of the palette or a hex");
        let free = Look::Icon(Icon {
            name: "bell".into(),
            colour: Some("#12ab34".into()),
        });
        assert!(free.refusal().is_none(), "any #rrggbb");
    }

    #[test]
    fn a_face_look_is_a_head_and_a_colour_of_the_palette() {
        let face = Look::Face {
            head: "dome".into(),
            colour: "teal".into(),
            mouth: false,
            style: FaceStyle::default(),
        };
        assert_eq!(
            serde_json::to_value(&face).unwrap(),
            serde_json::json!({"face": {"head": "dome", "colour": "teal"}})
        );
        assert_eq!(
            serde_json::from_value::<Look>(
                serde_json::json!({"face": {"head": "dome", "colour": "teal"}})
            )
            .unwrap(),
            face
        );
        assert!(face.refusal().is_none());
        for head in FACE_HEADS {
            for colour in FACE_COLOURS {
                let look = Look::Face {
                    head: head.into(),
                    colour: colour.into(),
                    mouth: false,
                    style: FaceStyle::default(),
                };
                assert!(look.refusal().is_none(), "{head} {colour}");
            }
        }
        assert_eq!(FACE_HEADS.len(), 10);
        let refused = |head: &str, colour: &str| {
            Look::Face {
                head: head.into(),
                colour: colour.into(),
                mouth: false,
                style: FaceStyle::default(),
            }
            .refusal()
        };
        assert!(
            refused("star", "teal").is_some(),
            "a head is one of the ten"
        );
        assert!(refused("dome", "pink").is_some(), "a colour of the palette");
    }

    #[test]
    fn a_face_colour_is_a_name_of_the_palette_or_any_hex() {
        assert_eq!(
            Look::face_of("face:egg:#12AB34"),
            Ok(Look::Face {
                head: "egg".into(),
                colour: "#12ab34".into(),
                mouth: false,
                style: FaceStyle::default(),
            }),
            "any #rrggbb, kept in lower case"
        );
        assert!(
            Look::face_of("face:egg:#12ab34")
                .unwrap()
                .refusal()
                .is_none()
        );
        let short = Look::face_of("face:egg:#12ab3").unwrap_err();
        assert!(
            short.contains("#rrggbb") && short.contains("#12ab3"),
            "{short}"
        );
        let pink = Look::face_of("face:egg:pink").unwrap_err();
        assert!(
            pink.contains("grey, red") && pink.contains("#rrggbb") && pink.contains("pink"),
            "{pink}"
        );
    }

    #[test]
    fn a_face_has_no_mouth_by_default_and_keeps_one_it_is_given() {
        let kept = json!({"face": {"head": "dome", "colour": "teal"}});
        let face: Look = serde_json::from_value(kept.clone()).unwrap();
        assert_eq!(
            face,
            Look::Face {
                head: "dome".into(),
                colour: "teal".into(),
                mouth: false,
                style: FaceStyle::default(),
            },
            "a look kept before the mouth has none"
        );
        assert_eq!(
            serde_json::to_value(&face).unwrap(),
            kept,
            "a face without a mouth is written as before"
        );
        let with = json!({"face": {"head": "dome", "colour": "teal", "mouth": true}});
        let face: Look = serde_json::from_value(with.clone()).unwrap();
        assert!(matches!(face, Look::Face { mouth: true, .. }));
        assert_eq!(serde_json::to_value(&face).unwrap(), with);
        assert!(face.refusal().is_none());
    }

    /// A look as 0.7.3 reads it, from the store, a request or another machine.
    #[derive(Debug, PartialEq, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum LookOf073 {
        Face {
            head: String,
            colour: String,
            #[serde(default)]
            mouth: bool,
        },
    }

    fn worn(eyes: &str, top: &str, mark: &str, temper: Option<&str>) -> FaceStyle {
        FaceStyle {
            eyes: Some(eyes.into()),
            top: Some(top.into()),
            mark: Some(mark.into()),
            temper: temper.map(str::to_owned),
            ..FaceStyle::default()
        }
    }

    /// A look as 0.8 reads it.
    #[derive(Debug, PartialEq, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum LookOf08 {
        Face {
            head: String,
            colour: String,
            #[serde(default)]
            mouth: bool,
            #[serde(flatten)]
            style: StyleOf08,
        },
    }

    #[derive(Debug, PartialEq, Deserialize)]
    struct StyleOf08 {
        eyes: Option<String>,
        top: Option<String>,
        mark: Option<String>,
        temper: Option<String>,
    }

    #[test]
    fn a_machine_of_before_the_new_pieces_reads_the_rest_of_a_face() {
        let style = FaceStyle {
            hair: Some("curls".into()),
            spacing: Some("wide".into()),
            ..worn("half", "cap", "none", Some("gloomy"))
        };
        let look = Look::face_of("face:tall-pill:teal").unwrap();
        let said = serde_json::to_value(look.with_style(style)).unwrap();
        let some = |name: &str| Some(name.to_owned());
        assert_eq!(
            serde_json::from_value::<LookOf08>(said).unwrap(),
            LookOf08::Face {
                head: "tall-pill".into(),
                colour: "teal".into(),
                mouth: false,
                style: StyleOf08 {
                    eyes: some("half"),
                    top: some("cap"),
                    mark: some("none"),
                    temper: some("gloomy"),
                },
            }
        );
    }

    #[test]
    fn every_new_piece_is_taken_and_its_family_a_field_of_the_look() {
        for (family, pieces) in NEW_PIECES {
            for piece in pieces {
                let mut said = json!({"face": {"head": "dome", "colour": "teal"}});
                said["face"][family] = (*piece).into();
                let look: Look = serde_json::from_value(said.clone()).unwrap();
                assert_eq!(look.refusal(), None, "{family} {piece}");
                assert_eq!(serde_json::to_value(&look).unwrap(), said);
                assert_eq!(look.appearance()[family], *piece);
            }
        }
        let wings = FaceStyle {
            hair: Some("wings".into()),
            ..FaceStyle::default()
        };
        let look = Look::face_of("face:dome:teal").unwrap();
        let why = look.with_style(wings.clone()).refusal().unwrap();
        assert!(why.contains("hair") && why.contains("tied-back"), "{why}");
        assert_eq!(wings.refusal(&wings), None);
    }

    #[test]
    fn a_face_says_a_new_piece_only_once_one_is_chosen() {
        assert_eq!(FaceStyle::plain().new_pieces(), FaceStyle::default());
        let curls = FaceStyle {
            hair: Some("curls".into()),
            ..FaceStyle::default()
        };
        let had = worn("iris", "wizard", "freckles", Some("shy"));
        let style = curls.clone().over(&had);
        assert_eq!(style.new_pieces(), curls);
        assert_eq!(style.top, had.top);
        // A client of before changes the hat.
        let hat = FaceStyle {
            top: Some("cook".into()),
            ..FaceStyle::default()
        };
        assert_eq!(hat.over(&style).hair, curls.hair);
    }

    #[test]
    fn a_machine_of_before_draws_the_head_and_the_colour_it_knows() {
        let look = Look::face_of("face:dome:teal:mouth")
            .unwrap()
            .with_style(worn("iris", "wizard", "none", Some("shy")));
        let said = serde_json::to_value(&look).unwrap();
        assert_eq!(
            said,
            json!({"face": {"head": "dome", "colour": "teal", "mouth": true, "eyes": "iris",
                "top": "wizard", "mark": "none", "temper": "shy"}})
        );
        assert_eq!(serde_json::from_value::<Look>(said.clone()).unwrap(), look);
        assert_eq!(
            serde_json::from_value::<LookOf073>(said).unwrap(),
            LookOf073::Face {
                head: "dome".into(),
                colour: "teal".into(),
                mouth: true,
            }
        );
    }

    #[test]
    fn a_style_keeps_what_is_not_said_and_says_none() {
        let had = worn("iris", "wizard", "freckles", Some("shy"));
        // What a client of before says of it.
        assert_eq!(FaceStyle::default().over(&had), had);
        // Nothing chosen on either side: nothing is written.
        assert_eq!(
            FaceStyle::default().over(&FaceStyle::default()),
            FaceStyle::default()
        );
        let bare = FaceStyle {
            top: Some("none".into()),
            ..FaceStyle::default()
        };
        assert_eq!(
            bare.clone().over(&had),
            worn("iris", "none", "freckles", Some("shy"))
        );
        assert_eq!(bare.over(&FaceStyle::default()), FaceStyle::plain());
    }

    #[test]
    fn a_name_of_a_later_version_is_refused_unless_the_bot_has_it() {
        let later = worn("round", "halo", "none", None);
        let look = Look::face_of("face:dome:teal")
            .unwrap()
            .with_style(later.clone());
        let why = look.refusal().unwrap();
        assert!(
            why.contains("halo") && why.contains("oilskin-hood"),
            "{why}"
        );
        assert_eq!(look.refusal_over(&later), None);
    }

    #[test]
    fn a_face_look_is_written_and_read_as_face_head_colour() {
        let face = Look::Face {
            head: "cloud".into(),
            colour: "purple".into(),
            mouth: false,
            style: FaceStyle::default(),
        };
        assert_eq!(Look::face_of("face:cloud:purple"), Ok(face));
        assert!(Look::face_of("face:cloud").is_err());
        assert_eq!(
            Look::face_of("face:cloud:purple:mouth"),
            Ok(Look::Face {
                head: "cloud".into(),
                colour: "purple".into(),
                mouth: true,
                style: FaceStyle::default(),
            }),
            "a face with a mouth"
        );
        assert!(Look::face_of("face:cloud:purple:nose").is_err());
        assert!(Look::face_of("face:star:purple").is_err());
        assert!(Look::face_of("colour:#3b82f6").is_err());
    }

    #[test]
    fn a_scope_is_all_or_a_list_of_one_project_at_least_none_forced() {
        assert_eq!(serde_json::to_value(Scope::All).unwrap(), "all");
        assert_eq!(
            serde_json::from_value::<Scope>(serde_json::json!(["app", "site"])).unwrap(),
            Scope::Projects(vec!["app".into(), "site".into()])
        );
        assert!(serde_json::from_value::<Scope>(serde_json::json!("some")).is_err());
        let scope = Scope::Projects(vec!["site".into(), " app ".into(), "site".into()]);
        assert_eq!(
            scope.tidied(),
            Some(Scope::Projects(vec!["site".into(), "app".into()]))
        );
        assert_eq!(Scope::Projects(vec![" ".into()]).tidied(), None);
        let site = Scope::Projects(vec!["site".into()]);
        assert!(site.covers("site"));
        assert!(!site.covers("app"));
        assert!(Scope::All.covers("kit"));
    }

    #[test]
    fn a_name_is_one_short_line() {
        assert!(name_refusal("  ").is_some());
        assert!(name_refusal("a\nb").is_some());
        assert!(name_refusal(&"x".repeat(NAME_MAX + 1)).is_some());
        assert!(name_refusal("Ada").is_none());
    }
}
