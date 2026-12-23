//! A bot (`docs/bots.md`): someone the user talks to, its own object and not a session. Its
//! settings are a row of `bots`; its agent process runs as every agent's does, on a record of its
//! own in `agents` that shares its id and is in no project's tree.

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
    /// The bot the window opens at start: one at most.
    pub default: bool,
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
    pub created_at: u64,
    pub updated_at: u64,
}

/// The heads a face look may have, by the name the store keeps (`docs/bots.md`, "Its settings").
pub const FACE_HEADS: [&str; 10] = [
    "squircle", "dome", "pill", "circle", "hexagon", "tv", "bean", "egg", "eared", "cloud",
];

/// The palette a look takes its colour from, by name: the window's swatches. A face or an icon may
/// also take any colour, `#rrggbb` ([`is_hex`]).
pub const FACE_COLOURS: [&str; 8] = [
    "grey", "red", "orange", "yellow", "green", "teal", "blue", "purple",
];

/// The expressions a face shows, by the name the window and its clients give them.
pub const FACE_EXPRESSIONS: [&str; 10] = [
    "asleep", "thinking", "busy", "asking", "offline", "loading", "done", "error", "blocked",
    "awake",
];

/// What a bot's face says, of [`FACE_EXPRESSIONS`], for its state ([`BotState::as_str`]), whether
/// anything of its tree waits for the user (a question, a request held for them, a vault entry
/// asked), whether its turn streams a thought and whether a session it launched works (its tree,
/// on any machine): awake at rest (a bot is always on, its face lives), busy while it works, in
/// its turn or through a session it launched, thinking while its turn streams a thought, asking
/// while something waits for the user, offline; loading while its state is not read. Its
/// compaction is not seen. No state of a bot says asleep. The daemon says it (`expression` of a
/// bot, `bot.state`), the one answer every client shows; a window gives it by the state alone
/// only for a bot of a machine of before, which says none.
pub fn face_expression(
    state: &str,
    waiting: bool,
    thinking: bool,
    launched_working: bool,
) -> &'static str {
    match state {
        "offline" => "offline",
        _ if waiting => "asking",
        "working" if thinking => "thinking",
        "working" => "busy",
        "at_rest" if launched_working => "busy",
        "at_rest" => "awake",
        _ => "loading",
    }
}

/// A bot's avatar: a colour, an icon of the kit, the user's picture, kept apart (a 128 px square
/// PNG) and never sent to an agent, or a face Flottille draws.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    /// `#rrggbb`.
    Colour(String),
    /// An icon of the kit, by its name, drawn on the bot's colour.
    Icon(Icon),
    /// Its picture, read with `bot.show`.
    Picture(bool),
    /// A face: one of [`FACE_HEADS`] in one of [`FACE_COLOURS`] or any `#rrggbb`, whose expression follows the
    /// bot's state, with a mouth or not (none by default, and not written then: a look kept
    /// before the mouth reads as it was).
    Face {
        head: String,
        colour: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        mouth: bool,
    },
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
    /// The look as a client draws it, its kind first and nothing left to a default:
    /// `{"kind": "face", "head", "colour", "mouth"}`, `{"kind": "icon", "icon", "colour"}` (no
    /// colour for an icon kept before it had one), `{"kind": "colour", "colour"}`, or
    /// `{"kind": "picture"}`.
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
            } => json!({"kind": "face", "head": head, "colour": colour, "mouth": mouth}),
        }
    }

    /// What is wrong with the look, when something is.
    pub fn refusal(&self) -> Option<String> {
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
            Look::Face { head, colour, .. } => {
                if !FACE_HEADS.contains(&head.as_str()) {
                    Some(format!(
                        "a face's head is one of {}, not {head}",
                        FACE_HEADS.join(", ")
                    ))
                } else if !FACE_COLOURS.contains(&colour.as_str()) && !is_hex(colour) {
                    Some(format!(
                        "a face's colour is one of {} or #rrggbb, not {colour}",
                        FACE_COLOURS.join(", ")
                    ))
                } else {
                    None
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
/// default.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Models {
    /// The model the bot itself runs on.
    #[serde(default)]
    pub bot: Option<String>,
    pub sessions: Option<String>,
    pub helpers: Option<String>,
    /// The effort of each, the model's own when unsaid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sessions_effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub helpers_effort: Option<String>,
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
    pub created_at: u64,
    pub updated_at: u64,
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
    fn a_working_bot_is_busy() {
        assert_eq!(face_expression("working", false, false, false), "busy");
        assert_eq!(face_expression("working", false, false, true), "busy");
    }

    #[test]
    fn a_bot_that_streams_a_thought_in_its_turn_is_thinking() {
        assert_eq!(face_expression("working", false, true, false), "thinking");
        assert_eq!(face_expression("working", false, true, true), "thinking");
        // A thought said of a turn that ended is no more.
        assert_eq!(face_expression("at_rest", false, true, false), "awake");
        assert_eq!(face_expression("at_rest", false, true, true), "busy");
    }

    #[test]
    fn a_bot_at_rest_while_a_session_it_launched_works_is_busy() {
        assert_eq!(face_expression("at_rest", false, false, true), "busy");
    }

    #[test]
    fn a_bots_face_is_awake_at_rest_asking_while_it_waits_offline_and_loading_unread() {
        assert_eq!(face_expression("at_rest", false, false, false), "awake");
        assert_eq!(face_expression("at_rest", true, false, false), "asking");
        assert_eq!(face_expression("working", true, true, true), "asking");
        assert_eq!(face_expression("offline", false, false, false), "offline");
        assert_eq!(face_expression("offline", true, true, true), "offline");
        assert_eq!(face_expression("", false, false, false), "loading");
        assert_eq!(face_expression("", false, true, true), "loading");
        for state in ["working", "at_rest", "offline", ""] {
            for inputs in 0..8 {
                let [waiting, thinking, launched] = [1, 2, 4].map(|bit| inputs & bit != 0);
                assert!(
                    FACE_EXPRESSIONS.contains(&face_expression(state, waiting, thinking, launched))
                );
            }
        }
    }

    #[test]
    fn a_looks_appearance_says_its_kind_and_all_it_is_made_of() {
        let face = Look::Face {
            head: "dome".into(),
            colour: "teal".into(),
            mouth: false,
        };
        assert_eq!(
            face.appearance(),
            json!({"kind": "face", "head": "dome", "colour": "teal", "mouth": false})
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

    #[test]
    fn a_face_look_is_written_and_read_as_face_head_colour() {
        let face = Look::Face {
            head: "cloud".into(),
            colour: "purple".into(),
            mouth: false,
        };
        assert_eq!(Look::face_of("face:cloud:purple"), Ok(face));
        assert!(Look::face_of("face:cloud").is_err());
        assert_eq!(
            Look::face_of("face:cloud:purple:mouth"),
            Ok(Look::Face {
                head: "cloud".into(),
                colour: "purple".into(),
                mouth: true,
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
