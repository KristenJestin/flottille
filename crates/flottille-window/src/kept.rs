//! What the daemon keeps of the window (`docs/design.md` §10, `docs/protocol.md`, "The draft and
//! window methods"): the text and the pictures a composer holds and did not send, and what the
//! sidebar has folded. They are the user's own: a draft is never logged, never in an event, never
//! given to an agent, and drawn nowhere but in its composer.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;

use gpui_kit::{Context, Task, WeakEntity};
use serde_json::{Value, json};

use crate::actions::{Command, Picture};

/// How long after the last change a draft is written.
pub const DEBOUNCE: Duration = Duration::from_millis(500);

/// The composer a draft belongs to, as the daemon names it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DraftKey {
    /// A session's composer, by its root agent's id on its machine.
    Session {
        machine: Option<String>,
        agent: String,
    },
    /// A project's first message of a new session.
    Project {
        machine: Option<String>,
        name: String,
    },
}

impl DraftKey {
    pub fn kind(&self) -> &'static str {
        match self {
            DraftKey::Session { .. } => "session",
            DraftKey::Project { .. } => "project",
        }
    }

    pub fn target(&self) -> &str {
        match self {
            DraftKey::Session { agent: target, .. } | DraftKey::Project { name: target, .. } => {
                target
            }
        }
    }

    /// The machine the session or the project is of (`None`: this one). Its draft is kept by this
    /// machine's daemon all the same, under that machine's name, and never travels.
    pub fn machine(&self) -> Option<&str> {
        match self {
            DraftKey::Session { machine, .. } | DraftKey::Project { machine, .. } => {
                machine.as_deref()
            }
        }
    }
}

/// What a composer holds and did not send.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Draft {
    pub text: String,
    pub pictures: Vec<Picture>,
    /// The passages it quotes, each with its answer, in the order they were added.
    pub quotes: Vec<flottille_protocol::Quote>,
}

impl Draft {
    /// Nothing worth keeping: no word, no picture and no quote.
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.pictures.is_empty() && self.quotes.is_empty()
    }
}

/// How a write of a draft, or of the window's state, ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Written {
    /// The daemon keeps it.
    Kept,
    /// The session or the project it belongs to is gone: nothing is kept, and nothing is asked
    /// again. Said to nobody: the composer of a thing that is gone is closing.
    Gone,
    /// The daemon could not be reached, or could not write: it is asked again, later.
    Retry,
    /// The daemon refused it for good (a text too long): asking again would be refused again.
    Refused,
}

/// The longest wait before a failed read or write is asked again.
const LONGEST_WAIT: Duration = Duration::from_secs(30);

/// What a composer knows of its draft and how it keeps it: the debounce, and what the daemon holds
/// as far as it is known, so that nothing is written that the daemon has already.
pub struct Keeping {
    key: DraftKey,
    /// What the daemon holds: what was read from it, or the last write it answered it kept.
    known: Option<Draft>,
    /// The daemon answered the read of the draft: until then nothing is written, which would
    /// replace what it holds with an empty field.
    read: bool,
    /// The wait that ends with the write.
    due: Option<Task<()>>,
    /// The wait that ends with the next try of a read the daemon did not answer.
    rereading: Option<Task<()>>,
    /// The writes asked and not answered yet, oldest first (the keeper answers in order).
    writing: VecDeque<Draft>,
    /// How many reads or writes in a row the daemon did not answer.
    failures: u32,
    /// The composer's session or project is gone: nothing is written.
    gone: bool,
    /// How many writes were asked.
    sent: usize,
}

impl Keeping {
    pub fn new(key: DraftKey) -> Self {
        Self {
            key,
            known: None,
            read: false,
            due: None,
            rereading: None,
            writing: VecDeque::new(),
            failures: 0,
            gone: false,
            sent: 0,
        }
    }

    pub fn key(&self) -> &DraftKey {
        &self.key
    }

    /// How many times the draft was written to the daemon.
    pub fn sent(&self) -> usize {
        self.sent
    }

    /// How many writes were asked and not answered yet.
    pub fn unanswered(&self) -> usize {
        self.writing.len()
    }

    /// Whether a write waits for its 500 ms.
    pub fn is_due(&self) -> bool {
        self.due.is_some()
    }

    /// The daemon's answer to the read of the draft: what it holds, which the composer takes if
    /// it is still empty.
    pub fn answered(&mut self, found: Option<Draft>) {
        self.read = true;
        self.failures = 0;
        self.rereading = None;
        self.known = found.filter(|draft| !draft.is_empty());
    }

    /// Whether the daemon answered the read of the draft.
    pub fn was_read(&self) -> bool {
        self.read
    }

    /// How long the next try waits: the debounce, doubled by each failure in a row.
    fn wait(&self) -> Duration {
        (DEBOUNCE * 2u32.pow(self.failures.min(6))).min(LONGEST_WAIT)
    }

    /// The daemon did not answer the read: it is asked again, later, by `again`. Nothing is
    /// written meanwhile, a field read as empty would replace what the daemon holds.
    pub fn read_failed<T: 'static>(
        &mut self,
        cx: &mut Context<T>,
        again: fn(&mut T, &mut Context<T>),
    ) {
        let wait = self.wait();
        self.failures += 1;
        self.rereading = Some(cx.spawn(async move |this: WeakEntity<T>, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, again).ok();
        }));
    }

    /// The composer changed: the draft is written 500 ms after its last change, by `write`.
    pub fn changed<T: 'static>(&mut self, cx: &mut Context<T>, write: fn(&mut T, &mut Context<T>)) {
        let wait = self.wait();
        self.due = Some(cx.spawn(async move |this: WeakEntity<T>, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, write).ok();
        }));
    }

    /// What to ask of the daemon to keep `now`, when it does not hold it already: its pictures
    /// only when they are not the ones it holds. Ends the wait for the write.
    ///
    /// `closing`: the window is closing, nothing will answer, so what the daemon is not known to
    /// hold is asked whatever is in flight, and a field typed in before the read of the draft was
    /// answered is written once the keeper has read it.
    pub fn write(&mut self, now: Draft, closing: bool) -> Option<Command> {
        self.due = None;
        if self.gone {
            return None;
        }
        let known = self.known.clone().unwrap_or_default();
        let after_read = !self.read;
        if after_read {
            if !closing || now.is_empty() {
                return None;
            }
        } else {
            let expected = if closing {
                known.clone()
            } else {
                self.writing
                    .back()
                    .cloned()
                    .unwrap_or_else(|| known.clone())
            };
            if now == expected {
                return None;
            }
        }
        let pictures = (after_read || now.pictures != known.pictures).then(|| now.pictures.clone());
        let command = Command::DraftWrite {
            key: self.key.clone(),
            text: now.text.clone(),
            pictures,
            quotes: now.quotes.clone(),
            after_read,
        };
        self.sent += 1;
        self.writing.push_back(now);
        Some(command)
    }

    /// The daemon answered the oldest write asked. `true` when it must be asked again.
    pub fn wrote(&mut self, result: Written) -> bool {
        let sent = self.writing.pop_front();
        match result {
            Written::Kept => {
                self.failures = 0;
                self.known = sent.filter(|draft| !draft.is_empty());
                false
            }
            Written::Gone => {
                self.gone = true;
                self.known = None;
                false
            }
            Written::Refused => false,
            Written::Retry => {
                self.failures += 1;
                true
            }
        }
    }
}

/// What the sidebar has folded: each project, the "Ended" group, by what it is now. A
/// node that is not in it keeps its default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folds {
    /// Each project, by name: whether its sessions are unfolded in a window of before 0.8, whose
    /// projects held them. This one only keeps it.
    pub projects: HashMap<String, bool>,
    /// The user's sessions and the projects, each under its heading: whether they are unfolded.
    pub sessions_open: Option<bool>,
    pub projects_open: Option<bool>,
    /// The "Ended" group: whether it is unfolded.
    pub ended: Option<bool>,
    /// The projects are shown by machine, one section each, instead of in one list.
    pub by_machine: bool,
    /// Each machine's section, by its name: whether it is unfolded.
    pub machines: HashMap<String, bool>,
    /// Each project of a machine's section: whether it is unfolded, in a window of before 0.8.
    pub on_machines: HashMap<String, bool>,
    /// Each shared project, by name: the machine the user chose its sessions start on (#1266).
    pub starts: HashMap<String, String>,
    /// Each bot's rail, by the bot's id: whether it is open (#2124). Read from keys of their own
    /// (`rail:<bot>`), which a window writes one at a time, never with the sidebar's.
    pub rails: HashMap<String, bool>,
    /// Whether each section of each bot's rail is unfolded, by the bot's id and the section's name
    /// (#2251). Read from keys of their own too (`rail-section:<bot>:<section>`).
    pub sections: HashMap<(String, String), bool>,
    /// The user closed the list at the left to its faces (#2680). Read from a key of its own
    /// ([`LIST_CLOSED`]), which a window of before does not know and does not erase.
    pub closed: bool,
    /// The page the window was left on, as [`Shell::page_name`](crate::Shell::page_name) names it. Read
    /// from a key of its own ([`PAGE`]).
    pub page: Option<String>,
    /// The questions whose card the user folded, by the agent that asks and the ask's number
    /// (#2329). Read from keys of their own too (`ask-folded:<agent>:<ask>`).
    pub asks: HashSet<(String, u64)>,
    /// The lines of a usage limit near the user closed (`usage_limits::Near::closing`). Read from keys
    /// of their own too (`limit-near:<account>:<limit>:<the hour of its reset>`).
    pub limits: HashMap<String, u64>,
}

/// The key of the window's state that keeps that the list at the left is closed to its faces: there
/// only while it is.
pub const LIST_CLOSED: &str = "list-closed";

/// The key of the window's state that keeps the page it was left on, which it opens on (#2696).
pub const PAGE: &str = "page";

/// The key of the window's state that keeps that the line of the limit near `limit` is closed.
pub fn limit_key(limit: &str) -> String {
    format!("limit-near:{limit}")
}

/// The key of the window's state that keeps the rail of the bot `bot` (#2124): one per bot, so
/// that two windows that each change one never erase the other's.
pub fn rail_key(bot: &str) -> String {
    format!("rail:{bot}")
}

/// The bot whose rail `key` keeps, when it is such a key.
pub fn rail_bot(key: &str) -> Option<&str> {
    key.strip_prefix("rail:").filter(|bot| !bot.is_empty())
}

/// The key of the window's state that keeps whether the section `section` of the rail of the bot
/// `bot` is unfolded (#2251): one per bot and section, so that two windows never erase each
/// other's.
pub fn section_key(bot: &str, section: &str) -> String {
    format!("rail-section:{bot}:{section}")
}

/// Whether the section `section` of a bot's rail is unfolded until the user folds or unfolds it:
/// each is, but what is to do (#2622).
pub fn section_at_first(section: &str) -> bool {
    section != crate::bot_tasks::TO_DO_SECTION
}

/// The bot and the section `key` keeps, when it is such a key.
pub fn section_of(key: &str) -> Option<(&str, &str)> {
    key.strip_prefix("rail-section:")?
        .rsplit_once(':')
        .filter(|(bot, section)| !bot.is_empty() && !section.is_empty())
}

/// The key of the window's state that keeps that the card of the ask `ask` of `agent` is folded
/// (#2329): one per ask, there only while it is, so that two windows never erase each other's.
pub fn ask_key(agent: &str, ask: u64) -> String {
    format!("ask-folded:{agent}:{ask}")
}

/// The agent and the ask `key` keeps, when it is such a key.
pub fn ask_of(key: &str) -> Option<(&str, u64)> {
    let (agent, ask) = key.strip_prefix("ask-folded:")?.rsplit_once(':')?;
    Some((agent, ask.parse().ok()?)).filter(|(agent, _)| !agent.is_empty())
}

impl Folds {
    /// The sidebar as the daemon keeps it (`window.get`'s `state`).
    pub fn of(state: &Value) -> Folds {
        let flags = |key: &str| -> HashMap<String, bool> {
            state["sidebar"][key]
                .as_object()
                .map(|map| {
                    map.iter()
                        .filter_map(|(name, open)| Some((name.clone(), open.as_bool()?)))
                        .collect()
                })
                .unwrap_or_default()
        };
        Folds {
            projects: flags("projects"),
            sessions_open: state["sidebar"]["sessions_open"].as_bool(),
            projects_open: state["sidebar"]["projects_open"].as_bool(),
            ended: state["sidebar"]["ended"].as_bool(),
            by_machine: state["sidebar"]["by_machine"].as_bool().unwrap_or(false),
            closed: state[LIST_CLOSED].as_bool().unwrap_or(false),
            page: state[PAGE].as_str().map(str::to_owned),
            machines: flags("machines"),
            on_machines: flags("on_machines"),
            rails: state
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(key, open)| Some((rail_bot(key)?.to_owned(), open.as_bool()?)))
                .collect(),
            sections: state
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(key, open)| {
                    let (bot, section) = section_of(key)?;
                    Some(((bot.to_owned(), section.to_owned()), open.as_bool()?))
                })
                .collect(),
            asks: state
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(_, folded)| **folded == json!(true))
                .filter_map(|(key, _)| ask_of(key))
                .map(|(agent, ask)| (agent.to_owned(), ask))
                .collect(),
            limits: state
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(key, until)| {
                    Some((key.strip_prefix("limit-near:")?.to_owned(), until.as_u64()?))
                })
                .collect(),
            starts: state["sidebar"]["starts"]
                .as_object()
                .map(|map| {
                    map.iter()
                        .filter_map(|(name, on)| Some((name.clone(), on.as_str()?.to_owned())))
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    pub fn to_json(&self) -> Value {
        let mut json = json!({"projects": self.projects});
        for (key, open) in [
            ("sessions_open", self.sessions_open),
            ("projects_open", self.projects_open),
            ("ended", self.ended),
        ] {
            if let Some(open) = open {
                json[key] = json!(open);
            }
        }
        if self.by_machine {
            json["by_machine"] = json!(true);
        }
        if !self.machines.is_empty() {
            json["machines"] = json!(self.machines);
        }
        if !self.on_machines.is_empty() {
            json["on_machines"] = json!(self.on_machines);
        }
        if !self.starts.is_empty() {
            json["starts"] = json!(self.starts);
        }
        json
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bot_s_rail_is_kept_under_a_key_of_its_own_never_with_the_sidebar() {
        let state = json!({"sidebar": {"projects": {}}, "rail:bot-1": false, "rail:bot-2": true,
            "rail:": false, "hidden": []});
        let folds = Folds::of(&state);
        assert_eq!(
            folds.rails,
            HashMap::from([("bot-1".to_owned(), false), ("bot-2".to_owned(), true)])
        );
        // The sidebar's write carries none: it cannot erase another window's choice.
        assert!(folds.to_json().get("rails").is_none());
        assert_eq!(rail_key("bot-1"), "rail:bot-1");
        assert_eq!(rail_bot("rail:bot-1"), Some("bot-1"));
    }

    #[test]
    fn the_closed_list_is_kept_under_a_key_of_its_own_never_with_the_sidebar() {
        assert!(Folds::of(&json!({"list-closed": true})).closed);
        assert!(!Folds::of(&json!({"sidebar": {"projects": {}}})).closed);
        let folds = Folds::of(&json!({"list-closed": true, "sidebar": {"ended": true}}));
        // A window of before writes the sidebar whole: the choice is not in it to be lost.
        assert_eq!(folds.to_json(), json!({"projects": {}, "ended": true}));
    }

    #[test]
    fn each_section_of_a_bot_s_rail_is_kept_under_a_key_of_its_own() {
        let key = section_key("bot-1", "tasks");
        let folds = Folds::of(&json!({"rail:bot-1": true, key.clone(): false}));
        assert_eq!(folds.rails, HashMap::from([("bot-1".to_owned(), true)]));
        assert_eq!(
            folds.sections,
            HashMap::from([(("bot-1".to_owned(), "tasks".to_owned()), false)])
        );
        // Neither key is read as the other: an older window ignores this one.
        assert_eq!(rail_bot(&key), None);
        assert_eq!(section_of("rail:bot-1"), None);
        assert!(folds.to_json().get("sections").is_none());
    }

    #[test]
    fn a_folded_question_is_kept_under_a_key_of_its_own() {
        let key = ask_key("0a1b", 42);
        let folds = Folds::of(&json!({"rail:bot-1": true, key.clone(): true,
            "ask-folded:0a1b:43": false, "ask-folded:0a1b:x": true}));
        assert_eq!(folds.asks, HashSet::from([("0a1b".to_owned(), 42)]));
        // Neither key is read as the other: an older window ignores this one.
        assert_eq!((rail_bot(&key), section_of(&key)), (None, None));
        assert_eq!(ask_of("rail-section:bot-1:tasks"), None);
        assert!(folds.to_json().get("asks").is_none());
    }
}
