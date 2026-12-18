//! The memory of the work in the window (`docs/memory.md`, "In the window"): the memory's tab of
//! Settings (`settings`), a project's Memory tab (`tab`) with its dialogs (`forms`), and the
//! project's own switch and private words in its settings (`project`). What the daemon says of an
//! entry and of a type is read here once, for all of them.

pub mod forms;
pub mod project;
pub mod session;
pub mod settings;
pub mod tab;

pub use project::ProjectMemory;
pub use settings::MemorySettings;
pub use tab::MemoryTab;

use serde_json::Value;

/// What the daemon's answers to the memory's requests lead to: the shell gives each to the view
/// that asked.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    /// The memory's tab of Settings.
    Settings(settings::Then),
    /// A project's Memory tab, by its project.
    Tab(String, tab::Then),
    /// A project's switch and private words, in its settings.
    Project(String, project::Then),
    /// What became of the notes of a session, by its root's id.
    Session(String, session::Then),
    /// A bot's own memory, in its page's "⋯" → Memory, by the bot's id.
    Bot(String, tab::Then),
}

/// Whose memory a Memory tab shows (`docs/memory.md`, "A bot's memory"): a project's, with the
/// global entries; or a bot's own, asked of the machine the bot runs on.
#[derive(Clone, Debug, PartialEq)]
pub enum Owner {
    Project(String),
    /// The bot's id, and its machine when it is not the one in front.
    Bot {
        id: String,
        machine: Option<String>,
    },
}

impl Owner {
    /// The project of a project's tab; none for a bot's.
    pub fn project(&self) -> Option<&str> {
        match self {
            Owner::Project(project) => Some(project),
            Owner::Bot { .. } => None,
        }
    }

    /// The bot of a bot's memory.
    pub fn bot(&self) -> Option<&str> {
        match self {
            Owner::Bot { id, .. } => Some(id),
            Owner::Project(_) => None,
        }
    }

    /// The request `method` of the tab or its dialogs, its answer led back to them: a bot of
    /// another machine is asked there, signed as its other dialogs are.
    pub fn command(&self, method: &str, params: Value, then: tab::Then) -> crate::actions::Command {
        let method = method.to_owned();
        match self {
            Owner::Project(project) => crate::actions::Command::Ask {
                method,
                params,
                then: crate::extensions::Then::Memory(Then::Tab(project.clone(), then)),
            },
            Owner::Bot { id, machine } => {
                let then = crate::extensions::Then::Memory(Then::Bot(id.clone(), then));
                match machine {
                    None => crate::actions::Command::Ask {
                        method,
                        params,
                        then,
                    },
                    Some(machine) => crate::actions::Command::Signed {
                        machine: Some(machine.clone()),
                        method,
                        params,
                        then,
                    },
                }
            }
        }
    }
}

/// One entry, as `memory.list` and `memory.show` give it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    /// `project`, `global` or `bot`.
    pub scope: String,
    pub project: Option<String>,
    /// The bot whose own memory it is.
    pub bot: Option<String>,
    pub kind: String,
    pub at: u64,
    pub updated_at: u64,
    pub written_at: u64,
    /// `flottille`, `writer` or `user`.
    pub by: String,
    pub title: String,
    pub body: String,
    /// The type's own fields, in the order the daemon gave them.
    pub fields: Vec<(String, String)>,
    /// The paths it is about, each with its repository (`.` for the project's folder).
    pub files: Vec<(String, String)>,
    pub sources: Vec<(String, String)>,
    /// `(kind, entry, way)`: `replaces` or `related`, the other entry, `to` or `from`.
    pub links: Vec<(String, String, String)>,
    /// `current` or `replaced`.
    pub state: String,
    pub corrected: bool,
    pub outside: bool,
    pub pinned: bool,
    /// Whether a commit of its base touched one of its files since (`None`: not read).
    pub stale: Option<bool>,
    /// The notes it was filed from: each one's note id, its session and the session's title.
    pub noted: Vec<Noted>,
    /// A global entry with a hub: whether the hub has it (`held`, `waiting` or `not_shared`),
    /// and why it was not shared.
    pub hub: Option<(String, Option<String>)>,
}

/// A note an entry was filed or updated from.
#[derive(Clone, Debug, PartialEq)]
pub struct Noted {
    pub note: Option<String>,
    pub session: Option<String>,
    pub title: Option<String>,
    /// The bot that noted it, by its name.
    pub bot: Option<String>,
}

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_owned()
}

impl Entry {
    pub fn of(value: &Value) -> Option<Entry> {
        let id = value["id"].as_str()?.to_owned();
        let pairs = |key: &str, a: &str, b: &str| -> Vec<(String, String)> {
            value[key]
                .as_array()
                .into_iter()
                .flatten()
                .map(|pair| (text(pair, a), text(pair, b)))
                .collect()
        };
        let fields = value["fields"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(name, said)| Some((name.clone(), said.as_str()?.to_owned())))
            .filter(|(_, said)| !said.is_empty())
            .collect();
        let files = value["files"]
            .as_object()
            .into_iter()
            .flatten()
            .flat_map(|(repository, paths)| {
                paths
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|path| Some((repository.clone(), path.as_str()?.to_owned())))
                    .collect::<Vec<_>>()
            })
            .collect();
        let links = value["links"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|link| (text(link, "kind"), text(link, "entry"), text(link, "way")))
            .collect();
        let noted = value["noted_by"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|by| Noted {
                note: by["note"]["id"].as_str().map(str::to_owned),
                session: by["session"].as_str().map(str::to_owned),
                title: by["title"].as_str().map(str::to_owned),
                bot: by["bot"].as_str().map(str::to_owned),
            })
            .collect();
        Some(Entry {
            id,
            scope: text(value, "scope"),
            project: value["project"].as_str().map(str::to_owned),
            bot: value["bot"].as_str().map(str::to_owned),
            kind: text(value, "type"),
            at: value["at"].as_u64().unwrap_or_default(),
            updated_at: value["updated_at"].as_u64().unwrap_or_default(),
            written_at: value["written_at"].as_u64().unwrap_or_default(),
            by: text(value, "by"),
            title: text(value, "title"),
            body: text(value, "body"),
            fields,
            files,
            sources: pairs("sources", "kind", "value"),
            links,
            state: text(value, "state"),
            corrected: value["corrected"] == true,
            outside: value["outside"]
                .as_array()
                .is_some_and(|fields| !fields.is_empty()),
            pinned: value["pinned"] == true,
            stale: value["stale"]["stale"].as_bool(),
            noted,
            hub: value["hub"]["state"].as_str().map(|state| {
                (
                    state.to_owned(),
                    value["hub"]["why"].as_str().map(str::to_owned),
                )
            }),
        })
    }

    pub fn global(&self) -> bool {
        self.scope == "global"
    }

    /// Flottille recorded it: the user removes it, and never edits nor moves it.
    pub fn recorded(&self) -> bool {
        self.by == "flottille"
    }

    /// Who wrote it, as its row says it: Flottille, the session whose note it was, the bot that
    /// noted it, You.
    pub fn author(&self) -> String {
        match self.by.as_str() {
            "flottille" => "Flottille".to_owned(),
            "user" => "You".to_owned(),
            _ => self
                .noted
                .iter()
                .find_map(|noted| match &noted.bot {
                    Some(bot) => Some(format!("noted by {bot}")),
                    None => noted.title.clone(),
                })
                .unwrap_or_else(|| "The memory writer".to_owned()),
        }
    }

    /// Its marks, in their order: pinned, stale, replaced, updated, outside.
    pub fn marks(&self) -> Vec<&'static str> {
        let mut marks = Vec::new();
        if self.pinned {
            marks.push("pinned");
        }
        if self.stale == Some(true) {
            marks.push("stale");
        }
        if self.state == "replaced" {
            marks.push("replaced");
        }
        if self.updated_at > self.written_at {
            marks.push("updated");
        }
        if self.outside {
            marks.push("outside");
        }
        marks
    }

    /// Whether the hub has it, as its row says it; nothing without a hub.
    pub fn hub_said(&self) -> Option<String> {
        let (state, why) = self.hub.as_ref()?;
        Some(match (state.as_str(), why) {
            ("held", _) => "In the hub".to_owned(),
            ("not_shared", Some(why)) => format!("Not shared: {why}"),
            ("not_shared", None) => "Not shared".to_owned(),
            _ => "Waits on this machine".to_owned(),
        })
    }

    /// The text **Copy to my rules** appends to the user's rules: its title, its body and its
    /// fields, as the user reads them.
    pub fn as_rule(&self) -> String {
        let mut said = vec![self.title.clone()];
        if !self.body.trim().is_empty() {
            said.push(self.body.trim().to_owned());
        }
        for (name, value) in &self.fields {
            said.push(format!("{}: {value}", field_label(name)));
        }
        said.join("\n")
    }
}

/// A field of a type, as a person reads its name: `set_aside` is "Set aside".
pub fn field_label(name: &str) -> String {
    let words = name.replace('_', " ");
    let mut letters = words.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

/// A type of the memory, as `memory.types` gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct Kind {
    pub name: String,
    pub when: String,
    /// `flottille`, `agents` or `user`.
    pub writers: String,
    /// `project`, `global` or `both`.
    pub scopes: String,
    /// Its fields beyond the common ones, each with whether it is required.
    pub fields: Vec<(String, bool)>,
    /// `built-in`, `user` or `writer`.
    pub by: String,
    pub retired: bool,
}

impl Kind {
    pub fn of(value: &Value) -> Option<Kind> {
        let scopes = match &value["scopes"] {
            Value::Array(scopes) => {
                let has = |scope: &str| scopes.iter().any(|s| s == scope);
                match (has("project"), has("global")) {
                    (true, true) => "both",
                    (false, true) => "global",
                    _ => "project",
                }
                .to_owned()
            }
            Value::String(scopes) => scopes.clone(),
            _ => "both".to_owned(),
        };
        Some(Kind {
            name: value["name"].as_str()?.to_owned(),
            when: text(value, "when"),
            writers: text(value, "writers"),
            scopes,
            fields: value["fields"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|field| {
                    Some((
                        field["name"].as_str()?.to_owned(),
                        field["required"] == true,
                    ))
                })
                .collect(),
            by: text(value, "by"),
            retired: value["retired"] == true,
        })
    }

    /// The user writes entries of it.
    pub fn written_by_the_user(&self) -> bool {
        !self.retired && self.writers != "flottille"
    }

    /// It takes entries of `scope`.
    pub fn takes(&self, scope: &str) -> bool {
        self.scopes == "both" || self.scopes == scope
    }

    /// Who defined it, as its row says it.
    pub fn defined_by(&self) -> &'static str {
        match self.by.as_str() {
            "built-in" => "Built in",
            "writer" => "Defined by the memory writer",
            _ => "Yours",
        }
    }

    /// Who writes its entries, and where they are kept, in a few words.
    pub fn said(&self) -> String {
        let writers = match self.writers.as_str() {
            "flottille" => "Recorded by Flottille",
            "user" => "Written by you",
            _ => "Filed from the agents' notes, or written by you",
        };
        let scopes = match self.scopes.as_str() {
            "project" => "of a project",
            "global" => "global",
            _ => "of a project or global",
        };
        format!("{writers} · {scopes}")
    }
}

/// The types of `answer` (`memory.types`).
pub fn kinds_of(answer: &Value) -> Vec<Kind> {
    answer["types"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Kind::of)
        .collect()
}

/// The entries of `answer` (`memory.list`).
pub fn entries_of(answer: &Value) -> Vec<Entry> {
    answer["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Entry::of)
        .collect()
}

/// A count of things, in words: `1 note`, `3 notes`.
pub fn counted(count: usize, one: &str, many: &str) -> String {
    match count {
        1 => format!("1 {one}"),
        count => format!("{count} {many}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_entry_says_its_author_and_its_marks() {
        let entry = Entry::of(&json!({"id": "M-3", "scope": "project", "project": "app",
            "type": "lesson", "at": 1, "written_at": 1, "updated_at": 5, "by": "writer",
            "title": "Build the fakes first", "pinned": true, "outside": ["note"],
            "state": "current", "noted_by": [{"session": "s1", "title": "Upload tests",
                "note": {"id": "N-1"}}]}))
        .unwrap();
        assert_eq!(entry.author(), "Upload tests");
        assert_eq!(entry.marks(), ["pinned", "updated", "outside"]);
        assert_eq!(entry.noted[0].note.as_deref(), Some("N-1"));
    }

    #[test]
    fn an_entry_a_bot_noted_says_noted_by_the_bot() {
        let entry = Entry::of(&json!({"id": "M-4", "scope": "project", "project": "app",
            "type": "lesson", "by": "writer", "title": "Build the assets first",
            "noted_by": [{"agent": "b1", "session": "b1", "title": "Ada", "bot": "Ada",
                "note": {"id": "N-2"}}]}))
        .unwrap();
        assert_eq!(entry.author(), "noted by Ada");
        // A global entry keeps the bot's name, and nothing of the project.
        let global = Entry::of(&json!({"id": "G-1", "scope": "global", "type": "lesson",
            "by": "writer", "title": "Rebase before a review",
            "noted_by": [{"role": "bot", "bot": "Ada"}]}))
        .unwrap();
        assert_eq!(global.author(), "noted by Ada");
        let own = Entry::of(
            &json!({"id": "M-5", "scope": "bot", "bot": "b1", "type": "memo",
            "by": "user", "title": "Three lines"}),
        )
        .unwrap();
        assert_eq!(own.bot.as_deref(), Some("b1"));
        assert!(!own.global());
    }

    #[test]
    fn an_entry_copied_to_the_rules_says_its_fields_by_their_names() {
        let entry = Entry::of(&json!({"id": "G-1", "scope": "global", "type": "decision",
            "by": "user", "title": "A fixed backoff", "body": "",
            "fields": {"set_aside": "an exponential one"}}))
        .unwrap();
        assert_eq!(
            entry.as_rule(),
            "A fixed backoff\nSet aside: an exponential one"
        );
    }
}
