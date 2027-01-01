//! What a runner tells its peers of the sessions it holds (`docs/remote.md`, "One list of every
//! machine"): the `sessions` machine message, a light list (each root session's title, project,
//! state and last exchange, never its conversation), sent over the link when a link is made and
//! again when it changes. The other machine keeps it, so that its clients list the sessions of a
//! machine that is off.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::offers::MOST_PROJECTS;

/// The most sessions a list may hold: past it, the sender keeps those of the latest exchange.
pub const MOST_SESSIONS: usize = 500;
/// The longest title it may hold, in characters.
pub const TITLE_LIMIT: usize = 200;
/// The longest project name or id it may hold, in characters.
const NAME_LIMIT: usize = 64;
/// The states a session of the list may be in, as the window marks them.
pub const STATES: [&str; 4] = ["running", "needs you", "waiting", "idle"];

/// The live root sessions of a runner.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionList {
    pub sessions: Vec<LightSession>,
}

/// The projects a runner holds, each by its repositories' remotes: what lets another machine say
/// two projects are one (`docs/remote.md`, "One list of every machine"). A message of its own, not
/// a field of [`SessionList`]: a machine of before refuses the message alone (it does not know
/// it), where a field it does not know would make it refuse the whole list of sessions.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectList {
    pub projects: Vec<LightProject>,
}

/// The pilots of another machine of a runner's led sessions: what lets every window draw such a
/// session under its pilot (`docs/remote.md`, "One list of every machine"). A message of its own,
/// as [`ProjectList`] is, for the same reason: `pilot` of a [`LightSession`] is a session of the
/// same list, and an id of another machine there, or a field a machine of before does not know,
/// would make it refuse the whole list.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PilotList {
    pub pilots: Vec<LightPilot>,
}

/// What a runner's routines hold for the user (#1893, `docs/remote.md`, "One list of every
/// machine"): which sessions of its list are a routine's runs the user did not write to, which
/// no client makes a row of the user's, and what each project's routines hold, its runs under way
/// and its results not opened, which its group in the sidebar says. A message of its own, as
/// [`ProjectList`] is, for the same reason.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoutineList {
    /// The ids of the sessions, of the sender's list, that are routines' runs.
    pub sessions: Vec<String>,
    /// The projects whose routines hold something, each once.
    pub projects: Vec<LightRoutines>,
}

/// One project of a [`RoutineList`], by its name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightRoutines {
    pub name: String,
    /// Its routines' runs under way.
    pub running: u64,
    /// Its routines' results with something to say that the user did not open.
    pub results: u64,
}

/// The next runs of the routines a runner holds for bots of other machines (#2752,
/// `docs/bots.md`, "What is coming"): what lets a bot's machine say them beside what is coming for
/// it there. A message of its own, for the reason of [`ProjectList`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComingList {
    pub runs: Vec<ComingRun>,
}

/// The next run of a routine of the sender, whose owner is a bot of another machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComingRun {
    /// The bot's id, on its machine.
    pub bot: String,
    /// The key of the bot's machine, as hex.
    pub machine: String,
    /// The routine's id on the sender, and its name.
    pub routine: String,
    pub name: String,
    /// Its days and its hour, as the routine says them (`every day 07:00`).
    pub schedule: String,
    /// When it runs next, in milliseconds.
    pub at: u64,
}

/// The routines a runner holds for bots of other machines that have no next run (#2690,
/// `docs/bots.md`, "What is coming"): those that are paused, and those that run on an event. With
/// [`ComingList`], all that a bot has there. A message of its own, for the reason of
/// [`ProjectList`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestingList {
    pub routines: Vec<RestingRoutine>,
}

/// A routine of the sender with no next run, whose owner is a bot of another machine: named as a
/// [`ComingRun`] is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestingRoutine {
    pub bot: String,
    pub machine: String,
    pub routine: String,
    pub name: String,
    /// Empty for one that runs on an event.
    pub schedule: String,
    /// What it runs on, as `routine.add` takes it; `null` for one that runs on a schedule.
    pub event: serde_json::Value,
    pub paused: bool,
}

/// The receiver's sessions and bots whose page is in front in a focused window of the sender
/// (#2128, `docs/remote.md`, "Machines are one"): the receiver counts them in sight as it counts
/// those of its own windows. Of the receiver's alone: no machine is told what the user looks at on
/// another. A message of its own, for the reason of [`ProjectList`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InFront {
    /// Each by its root agent's id, or the bot's, on the receiver.
    pub sessions: Vec<String>,
}

/// The most sessions an [`InFront`] names: one a focused window, and there are few.
const MOST_IN_FRONT: usize = 64;

impl InFront {
    /// Those of `ids` a machine may name, each once: a page whose session has not started yet has
    /// no id of its machine's.
    pub fn of(ids: impl IntoIterator<Item = String>) -> InFront {
        let ids: std::collections::BTreeSet<String> =
            ids.into_iter().filter(|id| an_id(id)).collect();
        InFront {
            sessions: ids.into_iter().take(MOST_IN_FRONT).collect(),
        }
    }

    /// Whether what another machine says is in front is one to keep: within the bounds, every id
    /// one of the receiver's form.
    pub fn check(&self) -> Result<(), String> {
        if self.sessions.len() > MOST_IN_FRONT {
            return Err(format!("{MOST_IN_FRONT} sessions at most are in front"));
        }
        if !self.sessions.iter().all(|id| an_id(id)) {
            return Err(
                "an id of a session is 1 to 64 letters, digits, dashes or underscores".to_owned(),
            );
        }
        Ok(())
    }
}

/// A session of the sender's list led from another machine: that machine by its name among the
/// members, and the pilot by its id there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightPilot {
    /// The session's id, one of the sender's list.
    pub session: String,
    /// The machine of its pilot, by its name.
    pub machine: String,
    /// Its pilot's id on that machine.
    pub pilot: String,
}

/// A project as another machine's list shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightProject {
    pub name: String,
    /// The remotes of its repositories, normalised (`flottille_core::remote_key`), sorted, each
    /// once; empty when one of its repositories has no remote to say it by.
    pub remotes: Vec<String>,
}

/// The most remotes a project of a list may hold, and the longest one, in characters.
const MOST_REMOTES: usize = 64;
const REMOTE_LIMIT: usize = 256;

/// What was proper to each of a runner's projects, for the check of a global entry of the memory
/// (`docs/memory.md`, "What was global"): still told over the link by a machine of a release that
/// has that memory, and no longer read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WordList {
    pub projects: Vec<ProjectWords>,
}

/// One project of a [`WordList`], by its name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectWords {
    pub name: String,
    /// Its private words (`[memory] private`).
    pub private: Vec<String>,
    /// The keys of its tracker's tickets (`WEB` of `WEB-41`).
    pub keys: Vec<String>,
    /// Its workspaces' branches.
    pub branches: Vec<String>,
    /// Its repositories' base branches: words of every project, never looked for.
    pub bases: Vec<String>,
    /// The name of its folder, when it is not the project's.
    pub folder: Option<String>,
}

/// The most words of each kind a project of a [`WordList`] holds, and the longest one.
const MOST_WORDS: usize = 200;
const WORD_LIMIT: usize = 256;

/// A session as another machine's list shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightSession {
    /// Its root agent's id on its machine.
    pub id: String,
    pub title: String,
    pub project: String,
    /// One of [`STATES`].
    pub state: String,
    /// Its last exchange, in milliseconds since the Unix epoch: the list is ordered by it.
    pub exchanged_at: u64,
    pub created_at: u64,
    /// The session of the agent that leads it, on the same machine, whose row it sits under.
    pub pilot: Option<String>,
}

/// One id of the sender's: 1 to 64 letters, digits, dashes or underscores.
pub(crate) fn an_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= NAME_LIMIT
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// A text a client may show as it is: no control and no invisible character.
fn showable(text: &str, most: usize) -> bool {
    text.chars().count() <= most
        && !text
            .chars()
            .any(|c| c.is_control() || crate::serial::invisible(c))
}

impl SessionList {
    /// Whether another machine's list is one to keep: within the bounds, every id one of the
    /// sender's, every text one a client may show as it is.
    pub fn check(&self) -> Result<(), String> {
        if self.sessions.len() > MOST_SESSIONS {
            return Err(format!("a list names {MOST_SESSIONS} sessions at most"));
        }
        for session in &self.sessions {
            if !an_id(&session.id) || !session.pilot.as_deref().is_none_or(an_id) {
                return Err(
                    "an id of a list is 1 to 64 letters, digits, dashes or underscores".to_owned(),
                );
            }
            if session.project.is_empty() || !showable(&session.project, NAME_LIMIT) {
                return Err(format!(
                    "a project of a list is 1 to {NAME_LIMIT} characters, none of them a control \
                     or an invisible one"
                ));
            }
            if !showable(&session.title, TITLE_LIMIT) {
                return Err(format!(
                    "a title of a list is {TITLE_LIMIT} characters at most, none of them a \
                     control or an invisible one"
                ));
            }
            if !STATES.contains(&session.state.as_str()) {
                return Err(format!("a state of a list is one of {}", STATES.join(", ")));
            }
        }
        let mut pilots = HashMap::new();
        for session in &self.sessions {
            if pilots
                .insert(session.id.as_str(), session.pilot.as_deref())
                .is_some()
            {
                return Err(format!("the id {} is in a list twice", session.id));
            }
        }
        // A session under its own pilot, directly or through others, shows under no row.
        for session in &self.sessions {
            let mut at = session.pilot.as_deref();
            for _ in 0..pilots.len() {
                at = match at.and_then(|id| pilots.get(id)) {
                    Some(pilot) => *pilot,
                    None => break,
                };
            }
            if at.is_some_and(|id| pilots.contains_key(id)) {
                return Err(format!(
                    "the pilots of a list make a cycle at {}",
                    session.id
                ));
            }
        }
        Ok(())
    }
}

impl ProjectList {
    /// Whether another machine's projects are ones to keep: within the bounds, every text one a
    /// client may show as it is.
    pub fn check(&self) -> Result<(), String> {
        if self.projects.len() > MOST_PROJECTS {
            return Err(format!("a list names {MOST_PROJECTS} projects at most"));
        }
        for project in &self.projects {
            if project.name.is_empty() || !showable(&project.name, NAME_LIMIT) {
                return Err(format!(
                    "a project of a list is 1 to {NAME_LIMIT} characters, none of them a control \
                     or an invisible one"
                ));
            }
            if project.remotes.len() > MOST_REMOTES
                || project
                    .remotes
                    .iter()
                    .any(|remote| remote.is_empty() || !showable(remote, REMOTE_LIMIT))
            {
                return Err(format!(
                    "a project names {MOST_REMOTES} remotes at most, of {REMOTE_LIMIT} characters \
                     at most"
                ));
            }
        }
        Ok(())
    }
}

impl RoutineList {
    /// Whether another machine's routines are ones to keep: within the bounds, every id one of
    /// the sender's, every name one a client may show as it is.
    pub fn check(&self) -> Result<(), String> {
        if self.sessions.len() > MOST_SESSIONS {
            return Err(format!("a list names {MOST_SESSIONS} sessions at most"));
        }
        if !self.sessions.iter().all(|id| an_id(id)) {
            return Err(
                "an id of a list is 1 to 64 letters, digits, dashes or underscores".to_owned(),
            );
        }
        if self.projects.len() > MOST_PROJECTS {
            return Err(format!("a list names {MOST_PROJECTS} projects at most"));
        }
        for project in &self.projects {
            if project.name.is_empty() || !showable(&project.name, NAME_LIMIT) {
                return Err(format!(
                    "a project of a list is 1 to {NAME_LIMIT} characters, none of them a control \
                     or an invisible one"
                ));
            }
        }
        Ok(())
    }
}

impl ComingRun {
    /// Whether it is one to say, and to keep.
    pub fn fits(&self) -> bool {
        an_id(&self.bot)
            && an_id(&self.machine)
            && an_id(&self.routine)
            && !self.name.is_empty()
            && showable(&self.name, TITLE_LIMIT)
            && showable(&self.schedule, NAME_LIMIT)
    }
}

impl ComingList {
    /// Whether another machine's list is one to keep.
    pub fn check(&self) -> Result<(), String> {
        match self.runs.len() <= MOST_SESSIONS && self.runs.iter().all(ComingRun::fits) {
            true => Ok(()),
            false => Err(format!(
                "a list names {MOST_SESSIONS} runs at most, each by ids and words a client may show"
            )),
        }
    }
}

/// The longest an event is, written whole.
const EVENT_LIMIT: usize = 2000;

impl RestingRoutine {
    /// Whether it is one to say, and to keep.
    pub fn fits(&self) -> bool {
        an_id(&self.bot)
            && an_id(&self.machine)
            && an_id(&self.routine)
            && !self.name.is_empty()
            && showable(&self.name, TITLE_LIMIT)
            && showable(&self.schedule, NAME_LIMIT)
            && (self.event.is_null() || self.event.is_object())
            && showable(&self.event.to_string(), EVENT_LIMIT)
    }
}

impl RestingList {
    /// Whether another machine's list is one to keep.
    pub fn check(&self) -> Result<(), String> {
        let fits = self.routines.iter().all(RestingRoutine::fits);
        match self.routines.len() <= MOST_SESSIONS && fits {
            true => Ok(()),
            false => Err(format!(
                "a list names {MOST_SESSIONS} routines at most, each by ids and words a client may \
                 show"
            )),
        }
    }
}

impl WordList {
    /// Whether another machine's words are ones to keep: within the bounds, every word one line.
    pub fn check(&self) -> Result<(), String> {
        if self.projects.len() > MOST_PROJECTS {
            return Err(format!("a list names {MOST_PROJECTS} projects at most"));
        }
        for project in &self.projects {
            if project.name.is_empty() || !showable(&project.name, NAME_LIMIT) {
                return Err(format!(
                    "a project of a list is 1 to {NAME_LIMIT} characters, none of them a control \
                     or an invisible one"
                ));
            }
            if project
                .folder
                .as_deref()
                .is_some_and(|folder| folder.trim().is_empty() || !showable(folder, WORD_LIMIT))
            {
                return Err(format!(
                    "a project's folder is one line of {WORD_LIMIT} characters at most"
                ));
            }
            for words in [
                &project.private,
                &project.keys,
                &project.branches,
                &project.bases,
            ] {
                if words.len() > MOST_WORDS
                    || words
                        .iter()
                        .any(|word| word.trim().is_empty() || !showable(word, WORD_LIMIT))
                {
                    return Err(format!(
                        "a project's words are {MOST_WORDS} of each kind at most, each one line \
                         of {WORD_LIMIT} characters at most"
                    ));
                }
            }
        }
        Ok(())
    }
}

/// The sender's bots, light (`docs/bots.md`, "Machines are one"): what every client of the user
/// shows of a bot of another machine, never its conversation, its role or its picture. A message of
/// its own, for the reason of [`ProjectList`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BotList {
    pub bots: Vec<LightBot>,
}

/// A bot as another machine's list shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightBot {
    pub id: String,
    pub name: String,
    /// `{"colour": "#rrggbb"}`, `{"icon": name}`, `{"picture": true}` or `{"face": {"head",
    /// "colour", "mouth"}}`, as a string of JSON; what else a face has is in a [`LookList`].
    pub look: String,
    /// `working`, `at_rest` or `offline`.
    pub state: String,
    /// What a machine of an earlier 0.7 build reads as the bot's home project, which it covers
    /// and requires: a project of the scope, said for it alone and read by none here (a bot has no
    /// home since #2072). Empty when no project is known.
    #[serde(rename = "home", default, skip_serializing_if = "String::is_empty")]
    pub home_of_before: String,
    pub mode: String,
    /// The bot the windows open at start.
    pub default: bool,
    /// Its page shows its work beside what it tells: said only when on, so that a machine of
    /// before still reads the list of a bot that never turned it on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub show_work: bool,
}

/// The most bots a list names.
pub const MOST_BOTS: usize = 64;

/// What the face of each of the sender's bots shows now (`docs/bots.md`, "Its face"), as its
/// daemon says it: the one answer every machine shows. A message of its own, for the reason of
/// [`ProjectList`]: a machine of before refuses it alone and goes on taking the bots, which it
/// would refuse whole for a field of [`LightBot`] it does not know. It changes (a
/// message seen, a session that starts) where the list of bots does not, and is sent alone then.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaceList {
    pub faces: Vec<LightFace>,
}

/// One bot's face of a [`FaceList`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightFace {
    /// The bot's id, one of the sender's list of bots.
    pub bot: String,
    /// One of the face's expressions, by name (`busy`, `unread`, `awake`…).
    pub expression: String,
    /// When the message the face says is not seen came, in milliseconds since the Unix epoch. A
    /// machine of before 0.7.4, which refuses a field it does not know, is sent none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unread_since: Option<u64>,
    /// The bot's wait for its usage limit to be over (`quota` of `bot.list`), as a string of JSON,
    /// while it waits. A machine of before 0.7.7 is sent none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quota: Option<String>,
    /// The last thing it said to the user (`last` of `bot.list`): its first words, and when, in
    /// milliseconds since the Unix epoch. A machine of before 0.8 is sent none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<LightLast>,
}

/// The last thing a bot said to the user, in a [`LightFace`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightLast {
    pub text: String,
    pub at: u64,
}

/// What the face of each of the sender's bots has beside its head, its colour and its mouth
/// (`docs/bots.md`, "Its look"): a message of its own, for the reason of [`FaceList`]. A machine of
/// before takes a [`LightBot::look`] of [`NAME_LIMIT`] characters at most, and refuses the whole
/// list of bots for a longer one: the look there says the head, the colour and the mouth alone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LookList {
    pub looks: Vec<LightLook>,
}

/// What one bot's face has, of a [`LookList`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightLook {
    /// The bot's id, one of the sender's list of bots.
    pub bot: String,
    /// `{"eyes", "top", "mark", "temper"}` and the new pieces it has, as a string of JSON: a key or a
    /// name of a later version is kept, and draws nothing.
    pub wears: String,
}

/// The longest [`LightLook::wears`], in characters.
const WEARS_LIMIT: usize = 512;

impl LookList {
    /// Whether another machine's looks are ones to keep: within the bounds of a list, every id one
    /// of the sender's form, every text one a client may show as it is, each bot once.
    pub fn check(&self) -> Result<(), String> {
        if self.looks.len() > MOST_BOTS {
            return Err(format!("a list names {MOST_BOTS} looks at most"));
        }
        let mut seen = std::collections::HashSet::new();
        for look in &self.looks {
            if !an_id(&look.bot) {
                return Err(
                    "an id of a list is 1 to 64 letters, digits, dashes or underscores".to_owned(),
                );
            }
            if look.wears.is_empty() || !showable(&look.wears, WEARS_LIMIT) {
                return Err(format!(
                    "what a face wears is 1 to {WEARS_LIMIT} characters, none of them a control or \
                     an invisible one"
                ));
            }
            if !seen.insert(look.bot.as_str()) {
                return Err(format!("the bot {} has two looks", look.bot));
            }
        }
        Ok(())
    }
}

/// What a bot's face plays once, now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BotReaction {
    pub bot: String,
    /// `done` or `error`.
    pub reaction: String,
    /// Whether the bot is the receiver's: its machine says it to everyone then.
    #[serde(default)]
    pub yours: bool,
}

impl BotReaction {
    pub fn check(&self) -> Result<(), String> {
        match an_id(&self.bot) && a_face_word(&self.reaction) {
            true => Ok(()),
            false => Err("a reaction is of a bot, by its id, and one lowercase word".to_owned()),
        }
    }
}

/// Whether `word` may name an expression or a reaction: a short lowercase one.
fn a_face_word(word: &str) -> bool {
    !word.is_empty()
        && word.len() <= EXPRESSION_LIMIT
        && word.chars().all(|c| c.is_ascii_lowercase())
}

/// The longest name of an expression.
const EXPRESSION_LIMIT: usize = 16;

impl FaceList {
    /// Whether another machine's faces are ones to keep: within the bounds of a list, every id one
    /// of the sender's form, every expression a short lowercase word, each bot once.
    pub fn check(&self) -> Result<(), String> {
        if self.faces.len() > MOST_BOTS {
            return Err(format!("a list names {MOST_BOTS} faces at most"));
        }
        let mut seen = std::collections::HashSet::new();
        for face in &self.faces {
            if !an_id(&face.bot) {
                return Err(
                    "an id of a list is 1 to 64 letters, digits, dashes or underscores".to_owned(),
                );
            }
            if !a_face_word(&face.expression) {
                return Err(format!(
                    "an expression is 1 to {EXPRESSION_LIMIT} lowercase letters"
                ));
            }
            if !face
                .quota
                .as_deref()
                .is_none_or(|quota| showable(quota, WEARS_LIMIT))
            {
                return Err(format!(
                    "a bot's wait is {WEARS_LIMIT} characters at most, none of them a control or \
                     an invisible one"
                ));
            }
            if !face
                .last
                .as_ref()
                .is_none_or(|last| showable(&last.text, WEARS_LIMIT))
            {
                return Err(format!(
                    "a bot's last words are {WEARS_LIMIT} characters at most, none of them a \
                     control or an invisible one"
                ));
            }
            if !seen.insert(face.bot.as_str()) {
                return Err(format!("the bot {} has two faces", face.bot));
            }
        }
        Ok(())
    }
}

/// What each of the sender's bots is to the user's other bots, on every machine (`docs/bots.md`,
/// "Bots between them"): what a [`LightBot`] does not say, in a message of its own for the reason
/// of [`FaceList`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CardList {
    pub cards: Vec<LightCard>,
}

/// One bot's card of a [`CardList`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightCard {
    /// The bot's id, one of the sender's list of bots.
    pub bot: String,
    /// Its role in one sentence, on one line; empty when it has none.
    pub role: String,
    /// It covers every project, as they are registered.
    pub all: bool,
    /// The projects it covers, when not all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<String>,
    /// The user set it apart: it writes to no other bot and takes no message of theirs.
    pub apart: bool,
}

/// The longest role of a card, in characters.
pub const CARD_ROLE_LIMIT: usize = 160;

impl CardList {
    /// Whether another machine's cards are ones to keep: within the bounds of a list, every id one
    /// of the sender's form, every text one line.
    pub fn check(&self) -> Result<(), String> {
        if self.cards.len() > MOST_BOTS {
            return Err(format!("a list names {MOST_BOTS} bots at most"));
        }
        for card in &self.cards {
            if !an_id(&card.bot) {
                return Err(
                    "an id of a list is 1 to 64 letters, digits, dashes or underscores".to_owned(),
                );
            }
            if card.role.chars().count() > CARD_ROLE_LIMIT || card.role.contains(char::is_control) {
                return Err(format!(
                    "a bot's role is one line of {CARD_ROLE_LIMIT} characters at most"
                ));
            }
            if card.projects.len() > crate::MOST_SCOPE_PROJECTS
                || card.projects.iter().any(|project| {
                    project.chars().count() > 64 || project.contains(char::is_control)
                })
            {
                return Err(format!(
                    "a bot covers {} projects at most, each named by one line of 64 characters at \
                     most",
                    crate::MOST_SCOPE_PROJECTS
                ));
            }
        }
        Ok(())
    }
}

impl BotList {
    /// Whether another machine's bots are ones to keep: within the bounds of a list, every id one
    /// of the sender's form, every text one a client may show as it is, each bot once.
    pub fn check(&self) -> Result<(), String> {
        if self.bots.len() > MOST_BOTS {
            return Err(format!("a list names {MOST_BOTS} bots at most"));
        }
        let mut seen = std::collections::HashSet::new();
        for bot in &self.bots {
            if !an_id(&bot.id) {
                return Err(
                    "an id of a list is 1 to 64 letters, digits, dashes or underscores".to_owned(),
                );
            }
            if !bot.home_of_before.is_empty() && !showable(&bot.home_of_before, NAME_LIMIT) {
                return Err(format!(
                    "a bot's project is 1 to {NAME_LIMIT} characters, none of them a control or \
                     an invisible one"
                ));
            }
            for text in [&bot.name, &bot.look] {
                if text.is_empty() || !showable(text, NAME_LIMIT) {
                    return Err(format!(
                        "a bot's name and look are 1 to {NAME_LIMIT} characters, none of \
                         them a control or an invisible one"
                    ));
                }
            }
            if !["working", "at_rest", "offline"].contains(&bot.state.as_str())
                || !["ask", "auto", "full"].contains(&bot.mode.as_str())
            {
                return Err(format!(
                    "the bot {} has a state or a mode of no list",
                    bot.id
                ));
            }
            if !seen.insert(bot.id.as_str()) {
                return Err(format!("the bot {} is listed twice", bot.id));
            }
        }
        Ok(())
    }
}

impl PilotList {
    /// Whether another machine's pilots are ones to keep: within the bounds of a list, every id
    /// one of the sender's form, every name one a client may show as it is, each session once.
    pub fn check(&self) -> Result<(), String> {
        if self.pilots.len() > MOST_SESSIONS {
            return Err(format!("a list names {MOST_SESSIONS} pilots at most"));
        }
        let mut seen = std::collections::HashSet::new();
        for pilot in &self.pilots {
            if !an_id(&pilot.session) || !an_id(&pilot.pilot) {
                return Err(
                    "an id of a list is 1 to 64 letters, digits, dashes or underscores".to_owned(),
                );
            }
            if pilot.machine.is_empty() || !showable(&pilot.machine, NAME_LIMIT) {
                return Err(format!(
                    "a machine of a list is 1 to {NAME_LIMIT} characters, none of them a control \
                     or an invisible one"
                ));
            }
            if !seen.insert(pilot.session.as_str()) {
                return Err(format!("the session {} has two pilots", pilot.session));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bot_list_reads_both_ways_with_a_machine_of_an_earlier_build() {
        // An earlier 0.7 build says each bot's home, and requires it.
        let before = serde_json::json!({"bots": [{"id": "b1", "name": "Ada",
            "look": "{\"colour\":\"#3b82f6\"}", "state": "at_rest", "home": "app",
            "mode": "ask", "default": false}]});
        let read: BotList = serde_json::from_value(before.clone()).unwrap();
        assert_eq!(read.check(), Ok(()));
        // This build says the first project of the scope there, which such a machine reads.
        assert_eq!(serde_json::to_value(&read).unwrap(), before);
        let none = LightBot {
            home_of_before: String::new(),
            ..read.bots[0].clone()
        };
        let list = BotList { bots: vec![none] };
        assert_eq!(list.check(), Ok(()));
        assert!(
            serde_json::to_value(&list).unwrap()["bots"][0]
                .get("home")
                .is_none()
        );
    }

    /// The bot of a list as a released 0.7 machine reads it: a field it does not know refuses the
    /// whole list.
    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code)]
    struct ReleasedBot {
        id: String,
        name: String,
        look: String,
        state: String,
        #[serde(default)]
        home: String,
        mode: String,
        default: bool,
        #[serde(default)]
        show_work: bool,
    }

    #[test]
    fn a_released_machine_reads_the_list_of_bots_whatever_their_faces() {
        let bot = LightBot {
            id: "b1".into(),
            name: "Ada".into(),
            look: "{\"face\":{\"head\":\"dome\",\"colour\":\"teal\"}}".into(),
            state: "working".into(),
            home_of_before: String::new(),
            mode: "ask".into(),
            default: false,
            show_work: true,
        };
        let list = serde_json::to_value(BotList { bots: vec![bot] }).unwrap();
        let read: Vec<ReleasedBot> = serde_json::from_value(list["bots"].clone()).unwrap();
        assert_eq!(read.len(), 1);
        // The faces go in a message of their own, which such a machine refuses alone.
        let faces = FaceList {
            faces: vec![LightFace {
                bot: "b1".into(),
                expression: "busy".into(),
                unread_since: None,
                quota: None,
                last: None,
            }],
        };
        assert_eq!(faces.check(), Ok(()));
        let message =
            serde_json::to_value(crate::Message::Machine(crate::MachineMessage::Faces(faces)))
                .unwrap();
        // Exactly the fields a released machine reads: it refuses any other.
        assert_eq!(
            message["machine"]["faces"]["faces"][0],
            serde_json::json!({"bot": "b1", "expression": "busy"})
        );
    }

    #[test]
    fn what_the_faces_wear_is_a_message_of_its_own_within_its_bounds() {
        let list = |wears: String| LookList {
            looks: vec![LightLook {
                bot: "b1".into(),
                wears,
            }],
        };
        let wears = "{\"eyes\":\"glossy\",\"top\":\"scientist\",\"mark\":\"moustache\",\
                     \"temper\":\"dreamy\"}";
        // Past what a released machine takes of a look in its list of bots.
        assert!(wears.len() > NAME_LIMIT);
        let kept = list(wears.into());
        assert_eq!(kept.check(), Ok(()));
        assert!(list(String::new()).check().is_err());
        assert!(list("a".repeat(WEARS_LIMIT + 1)).check().is_err());
        let twice = LookList {
            looks: [kept.looks.clone(), kept.looks.clone()].concat(),
        };
        assert!(twice.check().is_err());
        let message =
            serde_json::to_value(crate::Message::Machine(crate::MachineMessage::Looks(kept)))
                .unwrap();
        assert_eq!(message["machine"]["looks"]["looks"][0]["bot"], "b1");
    }

    #[test]
    fn a_card_list_is_a_message_of_its_own_within_its_bounds() {
        let list = |role: String| CardList {
            cards: vec![LightCard {
                bot: "b1".into(),
                role,
                all: false,
                projects: vec!["app".into()],
                apart: false,
            }],
        };
        let kept = list("Keeps the login.".into());
        assert_eq!(kept.check(), Ok(()));
        assert!(list("one\ntwo".into()).check().is_err());
        assert!(list("a".repeat(CARD_ROLE_LIMIT + 1)).check().is_err());
        // A released machine knows no such message: it refuses it alone, and keeps the bots.
        let message =
            serde_json::to_value(crate::Message::Machine(crate::MachineMessage::Cards(kept)))
                .unwrap();
        assert_eq!(message["machine"]["cards"]["cards"][0]["bot"], "b1");
    }

    #[test]
    fn a_face_list_refuses_what_no_face_shows() {
        let face = |bot: &str, expression: &str| FaceList {
            faces: vec![LightFace {
                bot: bot.into(),
                expression: expression.into(),
                unread_since: None,
                quota: None,
                last: None,
            }],
        };
        assert!(face("b1", "Busy").check().is_err());
        assert!(face("b1", "").check().is_err());
        assert!(face("b 1", "busy").check().is_err());
        let twice = FaceList {
            faces: [face("b1", "busy").faces, face("b1", "awake").faces].concat(),
        };
        assert!(twice.check().is_err());
    }

    fn session(id: &str) -> LightSession {
        LightSession {
            id: id.to_owned(),
            title: "Ship the export".to_owned(),
            project: "app".to_owned(),
            state: "idle".to_owned(),
            exchanged_at: 2,
            created_at: 1,
            pilot: None,
        }
    }

    #[test]
    fn a_list_within_its_bounds_is_kept() {
        let list = SessionList {
            sessions: vec![session("a1"), session("b-2")],
        };
        assert_eq!(list.check(), Ok(()));
    }

    #[test]
    fn a_list_past_its_bounds_is_refused() {
        let many = SessionList {
            sessions: (0..=MOST_SESSIONS)
                .map(|at| session(&format!("s{at}")))
                .collect(),
        };
        assert!(many.check().is_err());
        let mut long = session("a1");
        long.title = "x".repeat(TITLE_LIMIT + 1);
        assert!(
            SessionList {
                sessions: vec![long],
            }
            .check()
            .is_err()
        );
        let mut hidden = session("a1");
        hidden.title = "a\u{202e}b".to_owned();
        assert!(
            SessionList {
                sessions: vec![hidden],
            }
            .check()
            .is_err()
        );
        let mut odd = session("a1");
        odd.state = "sleeping".to_owned();
        assert!(
            SessionList {
                sessions: vec![odd],
            }
            .check()
            .is_err()
        );
        assert!(
            SessionList {
                sessions: vec![session("../x")],
            }
            .check()
            .is_err()
        );
    }

    #[test]
    fn a_list_with_a_cycle_of_pilots_is_refused() {
        let mut a = session("a1");
        let mut b = session("b2");
        a.pilot = Some("b2".to_owned());
        b.pilot = Some("a1".to_owned());
        let cycle = SessionList {
            sessions: vec![a, b],
        };
        let why = cycle.check().unwrap_err();
        assert!(why.contains("cycle"), "{why}");
        let mut itself = session("a1");
        itself.pilot = Some("a1".to_owned());
        assert!(
            SessionList {
                sessions: vec![itself],
            }
            .check()
            .is_err()
        );
        // A chain is no cycle, and a pilot that is not listed is the sender's business.
        let mut under = session("b2");
        under.pilot = Some("a1".to_owned());
        let mut away = session("c3");
        away.pilot = Some("gone".to_owned());
        let chain = SessionList {
            sessions: vec![session("a1"), under, away],
        };
        assert_eq!(chain.check(), Ok(()));
    }

    #[test]
    fn a_list_with_the_same_id_twice_is_refused() {
        let twice = SessionList {
            sessions: vec![session("a1"), session("b2"), session("a1")],
        };
        let why = twice.check().unwrap_err();
        assert!(why.contains("twice"), "{why}");
    }

    #[test]
    fn the_projects_of_a_machine_are_bounded() {
        let project = |name: &str, remote: &str| LightProject {
            name: name.to_owned(),
            remotes: vec![remote.to_owned()],
        };
        let list = ProjectList {
            projects: vec![project("app", "github.com/acme/app")],
        };
        assert_eq!(list.check(), Ok(()));
        for odd in [
            project("", "x/y"),
            project("app", ""),
            project("app", "a\u{202e}b"),
        ] {
            assert!(
                ProjectList {
                    projects: vec![odd]
                }
                .check()
                .is_err()
            );
        }
        let many = ProjectList {
            projects: (0..=MOST_PROJECTS)
                .map(|at| project(&format!("p{at}"), "x/y"))
                .collect(),
        };
        assert!(many.check().is_err());
    }

    #[test]
    fn the_list_of_sessions_keeps_the_shape_a_machine_of_before_reads() {
        // A list of sessions carries no projects: a machine of before refuses a field it does not
        // know (`deny_unknown_fields`), and would lose the whole list.
        let list = SessionList {
            sessions: vec![session("a1")],
        };
        let wire = serde_json::to_value(&list).unwrap();
        assert_eq!(
            wire.as_object().unwrap().keys().collect::<Vec<_>>(),
            ["sessions"]
        );
    }

    #[test]
    fn the_pilots_of_another_machine_are_bounded() {
        let pilot = |session: &str, machine: &str, id: &str| LightPilot {
            session: session.to_owned(),
            machine: machine.to_owned(),
            pilot: id.to_owned(),
        };
        let list = PilotList {
            pilots: vec![pilot("a1", "pc", "r1"), pilot("b2", "pc", "r1")],
        };
        assert_eq!(list.check(), Ok(()));
        for odd in [
            vec![pilot("a1", "pc", "r1@00ff")],
            vec![pilot("../a", "pc", "r1")],
            vec![pilot("a1", "", "r1")],
            vec![pilot("a1", "p\u{202e}c", "r1")],
            vec![pilot("a1", "pc", "r1"), pilot("a1", "lab", "r2")],
        ] {
            assert!(PilotList { pilots: odd }.check().is_err());
        }
        let many = PilotList {
            pilots: (0..=MOST_SESSIONS)
                .map(|at| pilot(&format!("s{at}"), "pc", "r1"))
                .collect(),
        };
        assert!(many.check().is_err());
    }

    #[test]
    fn the_words_of_another_machine_are_bounded() {
        let words = |name: &str, private: Vec<&str>| WordList {
            projects: vec![ProjectWords {
                name: name.to_owned(),
                private: private.into_iter().map(str::to_owned).collect(),
                keys: vec!["WEB".to_owned()],
                branches: vec!["fix/upload".to_owned()],
                bases: vec!["main".to_owned()],
                folder: Some("web-checkout".to_owned()),
            }],
        };
        assert_eq!(words("web", vec!["Globex", "Acme Corp"]).check(), Ok(()));
        assert!(words("", vec!["Globex"]).check().is_err());
        assert!(words("web", vec![" "]).check().is_err());
        assert!(words("web", vec!["Glo\nbex"]).check().is_err());
        assert!(
            words("web", vec!["Globex"; MOST_WORDS + 1])
                .check()
                .is_err()
        );
    }

    #[test]
    fn a_machine_of_before_refuses_the_words_alone() {
        use crate::link::{MachineMessage, Message};
        let words = Message::Machine(MachineMessage::Words(WordList {
            projects: vec![ProjectWords {
                name: "web".to_owned(),
                private: vec!["Globex".to_owned()],
                ..ProjectWords::default()
            }],
        }));
        let machine = serde_json::to_value(&words).unwrap()["machine"].clone();
        assert!(serde_json::from_value::<Before>(machine).is_err());
        let back: Message = serde_json::from_value(serde_json::to_value(&words).unwrap()).unwrap();
        assert_eq!(back, words);
    }

    #[test]
    fn a_machine_of_before_still_reads_the_sessions_and_refuses_the_pilots_alone() {
        use crate::link::{MachineMessage, Message};
        let sessions = Message::Machine(MachineMessage::Sessions(SessionList {
            sessions: vec![session("a1")],
        }));
        let pilots = Message::Machine(MachineMessage::Pilots(PilotList {
            pilots: vec![LightPilot {
                session: "a1".to_owned(),
                machine: "pc".to_owned(),
                pilot: "r1".to_owned(),
            }],
        }));
        let machine = |message: &Message| serde_json::to_value(message).unwrap()["machine"].clone();
        let Before::Sessions(older) = serde_json::from_value(machine(&sessions)).unwrap();
        assert_eq!(older.sessions.len(), 1);
        assert!(serde_json::from_value::<Before>(machine(&pilots)).is_err());
        for message in [sessions, pilots] {
            let back: Message =
                serde_json::from_value(serde_json::to_value(&message).unwrap()).unwrap();
            assert_eq!(back, message);
        }
    }

    #[test]
    fn a_machine_of_before_refuses_the_routines_alone() {
        use crate::link::{MachineMessage, Message};
        let routines = Message::Machine(MachineMessage::Routines(RoutineList {
            sessions: vec!["a1".to_owned()],
            projects: vec![LightRoutines {
                name: "app".to_owned(),
                running: 1,
                results: 2,
            }],
        }));
        let machine = serde_json::to_value(&routines).unwrap()["machine"].clone();
        assert!(serde_json::from_value::<Before>(machine).is_err());
        let back: Message =
            serde_json::from_value(serde_json::to_value(&routines).unwrap()).unwrap();
        assert_eq!(back, routines);
    }

    #[test]
    fn a_machine_of_before_refuses_what_is_coming_alone() {
        use crate::link::{MachineMessage, Message};
        let list = ComingList {
            runs: vec![ComingRun {
                bot: "3f9a1c2b7d04".to_owned(),
                machine: "ab".repeat(32),
                routine: "r1".to_owned(),
                name: "Reviews".to_owned(),
                schedule: "every day 07:00".to_owned(),
                at: 1,
            }],
        };
        assert_eq!(list.check(), Ok(()));
        let coming = Message::Machine(MachineMessage::Coming(list.clone()));
        let machine = serde_json::to_value(&coming).unwrap()["machine"].clone();
        assert!(serde_json::from_value::<Before>(machine).is_err());
        let back: Message = serde_json::from_value(serde_json::to_value(&coming).unwrap()).unwrap();
        assert_eq!(back, coming);

        let mut hidden = list;
        hidden.runs[0].name = "Rev\u{202e}iews".to_owned();
        assert!(hidden.check().is_err());
    }

    #[test]
    fn a_machine_of_before_refuses_the_routines_with_no_next_run_alone() {
        use crate::link::{MachineMessage, Message};
        let list = RestingList {
            routines: vec![RestingRoutine {
                bot: "3f9a1c2b7d04".to_owned(),
                machine: "ab".repeat(32),
                routine: "r1".to_owned(),
                name: "Nightly".to_owned(),
                schedule: String::new(),
                event: serde_json::json!({"kind": "workflow_run", "workflow": "nightly.yml"}),
                paused: false,
            }],
        };
        assert_eq!(list.check(), Ok(()));
        let resting = Message::Machine(MachineMessage::Resting(list.clone()));
        let machine = serde_json::to_value(&resting).unwrap()["machine"].clone();
        assert!(serde_json::from_value::<Before>(machine).is_err());
        let back: Message =
            serde_json::from_value(serde_json::to_value(&resting).unwrap()).unwrap();
        assert_eq!(back, resting);

        let mut hidden = list;
        hidden.routines[0].event = serde_json::json!({"kind": "a\u{202e}b"});
        assert!(hidden.check().is_err());
    }

    #[test]
    fn a_machine_of_before_refuses_what_another_takes_alone() {
        use crate::link::{MachineMessage, Message};
        let takes = crate::Takes::ours();
        assert_eq!(takes.check(), Ok(()));
        let said = Message::Machine(MachineMessage::Takes(takes));
        let machine = serde_json::to_value(&said).unwrap()["machine"].clone();
        assert!(serde_json::from_value::<Before>(machine).is_err());
        let back: Message = serde_json::from_value(serde_json::to_value(&said).unwrap()).unwrap();
        assert_eq!(back, said);
        let names = vec!["a word?".to_owned()];
        assert!(crate::Takes { names }.check().is_err());
    }

    #[test]
    fn a_machine_of_before_refuses_what_is_in_front_alone() {
        use crate::link::{MachineMessage, Message};
        let front = Message::Machine(MachineMessage::InFront(InFront {
            sessions: vec!["a1".to_owned()],
        }));
        let machine = serde_json::to_value(&front).unwrap()["machine"].clone();
        assert_eq!(
            machine,
            serde_json::json!({"in_front": {"sessions": ["a1"]}})
        );
        assert!(serde_json::from_value::<Before>(machine).is_err());
        let back: Message = serde_json::from_value(serde_json::to_value(&front).unwrap()).unwrap();
        assert_eq!(back, front);
    }

    #[test]
    fn what_is_in_front_names_ids_of_the_receiver_each_once() {
        let ids = ["b2", "starting:1", "a1", "b2"].map(str::to_owned);
        let front = InFront::of(ids);
        assert_eq!(front.sessions, ["a1", "b2"]);
        assert_eq!(front.check(), Ok(()));
        let odd = InFront {
            sessions: vec!["../x".to_owned()],
        };
        assert!(odd.check().is_err());
        let many = InFront {
            sessions: vec!["a1".to_owned(); MOST_IN_FRONT + 1],
        };
        assert!(many.check().is_err());
    }

    #[test]
    fn routines_within_their_bounds_are_kept_and_others_refused() {
        let project = |name: &str| LightRoutines {
            name: name.to_owned(),
            running: 0,
            results: 1,
        };
        let list = RoutineList {
            sessions: vec!["a1".to_owned()],
            projects: vec![project("app")],
        };
        assert_eq!(list.check(), Ok(()));
        let odd = RoutineList {
            sessions: vec!["../x".to_owned()],
            projects: Vec::new(),
        };
        assert!(odd.check().is_err());
        let hidden = RoutineList {
            sessions: Vec::new(),
            projects: vec![project("a\u{202e}b")],
        };
        assert!(hidden.check().is_err());
    }

    /// What a machine of before knows of this link's messages: its list of sessions as this one
    /// writes it, and no `projects` message.
    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Before {
        Sessions(Older),
    }
    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Older {
        sessions: Vec<LightSession>,
    }

    #[test]
    fn a_machine_of_before_still_reads_the_sessions_and_refuses_the_projects_alone() {
        use crate::link::{MachineMessage, Message};
        let sessions = Message::Machine(MachineMessage::Sessions(SessionList {
            sessions: vec![session("a1")],
        }));
        let projects = Message::Machine(MachineMessage::Projects(ProjectList {
            projects: vec![LightProject {
                name: "app".to_owned(),
                remotes: vec!["github.com/acme/app".to_owned()],
            }],
        }));
        let machine = |message: &Message| serde_json::to_value(message).unwrap()["machine"].clone();
        let read: Before = serde_json::from_value(machine(&sessions)).unwrap();
        let Before::Sessions(older) = read;
        assert_eq!(older.sessions.len(), 1);
        // The message it does not know is refused alone: the link and the sessions go on.
        assert!(serde_json::from_value::<Before>(machine(&projects)).is_err());
        // And this version reads both.
        for message in [sessions, projects] {
            let back: Message =
                serde_json::from_value(serde_json::to_value(&message).unwrap()).unwrap();
            assert_eq!(back, message);
        }
    }
}
