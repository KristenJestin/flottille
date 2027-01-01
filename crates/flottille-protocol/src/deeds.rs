//! What a held call does, in plain words (#2684, `docs/tools.md`, "What a request says"): a kind of
//! a closed list, its values and the English beside. Flottille states it from its own reading of the
//! call: no word an agent wrote is ever in it. The agent's reason is said apart, under its name.

use serde_json::{Map, Value, json};

use crate::hidden::hidden;
use crate::words::thousands;

/// Said of a request whose deed can be undone for certain; nothing is said of any other.
pub const CAN_BE_UNDONE: &str = "Can be undone";

const UNKNOWN: &str = "Flottille does not know what this does. If you do not either, ask the agent \
                       before you let it.";

/// Who gives a reason: never said by a name alone, which could be Flottille's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who<'a> {
    /// The agent of the page the card is on.
    Agent,
    Bot(&'a str),
    /// Any other, by its title.
    Session(&'a str),
    /// An agent within a session: its title, then the session's.
    Helper(&'a str, &'a str),
}

/// Over the agent's own reason: whose words they are. A name that could pass for something else than
/// a name (a quote that closes it, a character that hides or turns the text around it) is left out.
pub fn says(who: Who) -> String {
    voiced(who, "says")
}

/// The same of one that gave no reason: who asks, and nothing of theirs under it.
pub fn asks(who: Who) -> String {
    voiced(who, "asks")
}

fn voiced(who: Who, does: &str) -> String {
    let named = |name: &str| {
        let fits = |c: char| {
            // Past U+0590 are the letters written from right to left, and others after them.
            c < '\u{590}' && !c.is_control() && !hidden(c) && !"\"“”«»".contains(c)
        };
        (!name.trim().is_empty() && name.chars().count() <= 60 && name.chars().all(fits))
            .then(|| name.trim().to_owned())
    };
    match who {
        Who::Agent => format!("The agent {does}"),
        Who::Bot(name) => match named(name) {
            Some(name) => format!("The bot “{name}” {does}"),
            None => format!("A bot {does}"),
        },
        Who::Session(title) => match named(title) {
            Some(title) => format!("The session “{title}” {does}"),
            None => format!("Another session {does}"),
        },
        Who::Helper(title, of) => match (named(title), named(of)) {
            (Some(title), Some(of)) => format!("The agent “{title}”, for “{of}”, {does}"),
            (Some(title), None) => format!("The agent “{title}” {does}"),
            _ => format!("An agent of a session {does}"),
        },
    }
}

/// The reason the agent gave with its call, its own words: never a part of what is stated.
pub fn reason(call: &Value) -> Option<&str> {
    ["why", "exception"]
        .iter()
        .find_map(|key| call[key].as_str())
        .map(str::trim)
        .filter(|why| !why.is_empty())
}

/// A name a call acts on (a file, a package, a workspace) as a title may say it: ASCII letters and
/// digits, `.`, `_`, `-`, `+`, `@` and `/`, 60 at most. Any other could read as a sentence of the
/// agent's, or as another name, and is not said: the call under the title has it whole.
pub fn plain(name: &str) -> Option<&str> {
    let fits = |c: char| c.is_ascii_alphanumeric() || "._-+@/".contains(c);
    (!name.is_empty() && name.len() <= 60 && name.chars().all(fits)).then_some(name)
}

/// What a push does to the remote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Push {
    Add,
    Overwrite,
    Remove,
}

/// How many files a deletion takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Counted {
    Unknown,
    Files(u64),
    MoreThan(u64),
}

/// What a held call does.
#[derive(Clone, Debug, PartialEq)]
pub struct Deed {
    pub code: &'static str,
    pub values: Map<String, Value>,
    pub title: String,
    pub does: String,
    /// The button that lets it be done: the action, never "Allow".
    pub button: &'static str,
    /// Only when it is certain.
    pub undone: bool,
}

impl Deed {
    pub fn new(
        code: &'static str,
        title: impl Into<String>,
        does: impl Into<String>,
        button: &'static str,
    ) -> Deed {
        Deed {
            code,
            values: Map::new(),
            title: title.into(),
            does: does.into(),
            button,
            undone: false,
        }
    }

    pub fn with(mut self, name: &str, value: impl Into<Value>) -> Deed {
        self.values.insert(name.to_owned(), value.into());
        self
    }

    /// One more sentence of its effect.
    pub fn and(mut self, sentence: &str) -> Deed {
        self.does = format!("{} {sentence}", self.does);
        self
    }

    /// What a bot starts, on a model its user did not give it: the model first, and `what` it is for,
    /// then the `usual` one of `whose`. `model`: `None` for one that cannot be said.
    pub fn on_other_model(
        mut self,
        model: Option<&str>,
        what: &str,
        whose: &str,
        usual: &str,
    ) -> Deed {
        self.title = match model {
            Some(model) => format!("Use {model} for {what}?"),
            None => format!("Use another model for {what}?"),
        };
        self.does = format!(
            "It is not in the models you gave this bot: the usual one of {whose} is {usual}. {}",
            self.does
        );
        self
    }

    /// `{"code", …values, "undone", "says": {"title", "does", "button"}}`.
    pub fn to_json(&self) -> Value {
        let mut deed = self.values.clone();
        deed.insert("code".into(), self.code.into());
        deed.insert("undone".into(), self.undone.into());
        deed.insert(
            "says".into(),
            json!({"title": self.title, "does": self.does, "button": self.button}),
        );
        Value::Object(deed)
    }

    /// A command of no known kind.
    pub fn unknown_command() -> Deed {
        Deed::new(
            "unknown",
            "Run a command Flottille does not know?",
            UNKNOWN,
            "Run it",
        )
    }

    /// Any other call of no known kind.
    pub fn unknown_call() -> Deed {
        Deed::new(
            "unknown",
            "Make a call Flottille does not know?",
            UNKNOWN,
            "Do it",
        )
    }

    pub fn put_online(push: Push) -> Deed {
        match push {
            Push::Add => Deed::new(
                "put_online",
                "Put this work online?",
                "It goes to the repository the project is shared on, where others may see it.",
                "Put it online",
            )
            .with("push", "add"),
            Push::Overwrite => Deed::new(
                "put_online",
                "Overwrite what is online?",
                "It can rewrite or remove what others put in the repository the project is shared on.",
                "Overwrite it",
            )
            .with("push", "overwrite"),
            Push::Remove => Deed::new(
                "put_online",
                "Remove a branch or a tag online?",
                "What it names is removed from the repository the project is shared on, for everyone.",
                "Remove it",
            )
            .with("push", "remove"),
        }
    }

    pub fn publish() -> Deed {
        Deed::new(
            "publish",
            "Publish a package?",
            "It goes on a registry, where others can install it. The project's own scripts can run.",
            "Publish it",
        )
    }

    pub fn commit() -> Deed {
        Deed::new(
            "commit",
            "Save this work in Git?",
            "It makes a commit in the repository on this computer. Nothing goes online.",
            "Save it",
        )
    }

    /// `packages` that the project then depends on, by their names; none for those it already asks
    /// for.
    pub fn install(packages: &[&str]) -> Deed {
        match packages {
            [] => Deed::new(
                "install",
                "Install the project's packages?",
                "They are downloaded into the project. The packages and the project's own scripts \
                 can run code.",
                "Install them",
            ),
            [name] => Deed::new(
                "install",
                format!("Add “{name}” to the project?"),
                "It is downloaded, and the project then depends on it. The package and the \
                 project's own scripts can run code.",
                "Add it",
            )
            .with("package", *name),
            many => Deed::new(
                "install",
                format!("Add {} packages to the project?", many.len()),
                "They are downloaded, and the project then depends on them. The packages and the \
                 project's own scripts can run code.",
                "Add them",
            ),
        }
        .with("packages", packages.len())
        .with("into", "project")
    }

    /// Packages that go on the computer itself.
    pub fn install_elsewhere() -> Deed {
        Deed::new(
            "install",
            "Install packages on this computer?",
            "They are downloaded, and may be used outside the project. A package can run code of its \
             own.",
            "Install them",
        )
        .with("into", "computer")
    }

    pub fn delete(files: Counted, does: impl Into<String>) -> Deed {
        let (title, button) = match files {
            Counted::Unknown => ("Delete files?".to_owned(), "Delete them"),
            Counted::Files(1) => ("Delete 1 file?".to_owned(), "Delete it"),
            Counted::Files(count) => (format!("Delete {} files?", thousands(count)), "Delete them"),
            Counted::MoreThan(count) => (
                format!("Delete more than {} files?", thousands(count)),
                "Delete them",
            ),
        };
        let deed = Deed::new("delete", title, does, button);
        match files {
            Counted::Unknown => deed,
            Counted::Files(count) => deed.with("files", count),
            Counted::MoreThan(count) => deed.with("files", count).with("more", true),
        }
    }

    /// `new`: nothing is there yet.
    pub fn change_file(name: Option<&str>, new: bool) -> Deed {
        let (title, does, button) = match (name, new) {
            (Some(name), true) => (
                format!("Make the file “{name}”?"),
                "Nothing is there yet.",
                "Make it",
            ),
            (None, true) => ("Make a file?".into(), "Nothing is there yet.", "Make it"),
            (Some(name), false) => (
                format!("Change the file “{name}”?"),
                "What is in it is replaced, whole or in part.",
                "Change it",
            ),
            (None, false) => (
                "Change a file?".into(),
                "What is in it is replaced, whole or in part.",
                "Change it",
            ),
        };
        let deed = Deed::new("change_file", title, does, button).with("new", new);
        match name {
            Some(name) => deed.with("name", name),
            None => deed,
        }
    }

    pub fn read(name: Option<&str>) -> Deed {
        let does = "The agent sees what is there. Nothing is changed.";
        match name {
            Some(name) => {
                Deed::new("read", format!("Read “{name}”?"), does, "Let it read").with("name", name)
            }
            None => Deed::new("read", "Read files?", does, "Let it read"),
        }
    }

    /// `file`: a file of the computer goes there.
    pub fn write_server(host: &str, file: bool) -> Deed {
        let (title, does) = match file {
            false => (
                format!("Send something to {host}?"),
                "Flottille sees where it goes, not what it changes there.",
            ),
            true => (
                format!("Send a file to {host}?"),
                "A file of this computer goes there. Flottille does not see what becomes of it.",
            ),
        };
        Deed::new("write_server", title, does, "Send it")
            .with("host", host)
            .with("file", file)
    }

    pub fn read_page(host: &str) -> Deed {
        Deed::new(
            "read_page",
            format!("Read a page of {host}?"),
            "The site sees the whole address, with whatever the agent put in it.",
            "Read it",
        )
        .with("host", host)
    }

    pub fn bot_in_full() -> Deed {
        Deed::new(
            "bot",
            "Make a bot in Full?",
            "It works on its own, in the projects it is given, and runs any command without asking \
             you.",
            "Make it",
        )
        .with("mode", "full")
    }

    /// A review that decides: it approves, or it blocks.
    pub fn review(approves: bool) -> Deed {
        match approves {
            true => Deed::new(
                "pull_request",
                "Approve a pull request?",
                "The approval goes online, where others can see it, and it may then be merged.",
                "Approve it",
            )
            .with("verdict", "approve"),
            false => Deed::new(
                "pull_request",
                "Ask for changes on a pull request?",
                "It goes online, where others can see it, and blocks the pull request.",
                "Ask for them",
            )
            .with("verdict", "request_changes"),
        }
        .with("action", "review")
    }

    pub fn merge_waived() -> Deed {
        Deed::new(
            "pull_request",
            "Merge a pull request in spite of what blocks it?",
            "Its checks or its review block it. Its changes go into the branch it is for, for \
             everyone.",
            "Merge it anyway",
        )
        .with("action", "merge")
        .with("waived", true)
    }

    pub fn connection(name: Option<&str>, action: Option<&str>) -> Deed {
        let does = "Flottille sees what it asks for, not what it changes there.";
        let deed = match (name, action) {
            (Some(name), Some(action)) => Deed::new(
                "connection",
                format!("Use “{action}” of the connection “{name}”?"),
                does,
                "Use it",
            ),
            _ => Deed::new("connection", "Use a connection?", does, "Use it"),
        };
        let deed = match name {
            Some(name) => deed.with("name", name),
            None => deed,
        };
        match action {
            Some(action) => deed.with("action", action),
            None => deed,
        }
    }

    pub fn remove_workspace(name: Option<&str>) -> Deed {
        let does = "Its folder goes, with its branches that hold nothing of their own. The steps \
                    the project has for a removal run first.";
        match name {
            Some(name) => Deed::new(
                "workspace",
                format!("Remove the workspace “{name}”?"),
                does,
                "Remove it",
            )
            .with("name", name),
            None => Deed::new("workspace", "Remove a workspace?", does, "Remove it"),
        }
        .with("action", "remove")
    }

    /// A call of one of Flottille's own tools, whose action it knows; `None` for any other.
    pub fn own(tool: &str, action: &str) -> Option<Deed> {
        let (_, known, code, title, does, button) = OWN
            .iter()
            .find(|(of, known, ..)| *of == tool && (*known == action || known.is_empty()))?;
        let deed = Deed::new(code, *title, *does, button);
        Some(match known.is_empty() {
            true => deed,
            false => deed.with("action", *known),
        })
    }
}

/// What a client shows of a request's `deed`: none from a machine of before, whose card is said as
/// it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stated {
    /// Its kind, of the closed list.
    pub code: String,
    pub title: String,
    pub does: String,
    pub button: String,
    pub undone: bool,
}

impl Stated {
    pub fn of(deed: &Value) -> Option<Stated> {
        let said = |key: &str| {
            deed["says"][key]
                .as_str()
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
        };
        Some(Stated {
            code: deed["code"].as_str().unwrap_or_default().to_owned(),
            title: said("title")?,
            does: said("does").unwrap_or_default(),
            button: said("button")?,
            undone: deed["undone"] == true,
        })
    }

    /// Whether what it does is to delete or to remove something: its button, of Flottille's own
    /// closed list, says so.
    pub fn deletes(&self) -> bool {
        ["Delete", "Remove"]
            .iter()
            .any(|verb| self.button.starts_with(verb))
    }
}

/// Flottille's own tools: the tool, its action (empty: any), then the code, the title, the effect
/// and the button.
type Own = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);
const TASK_RUNS: &str = "The project's agents can run it by its name.";
const SETUP: &str = "It changes what is done each time a workspace is made or removed.";
const SKILL: &str = "The project's agents read it when their work calls for it.";
const COMMAND: &str = "It is offered in the project's sessions.";
const SHARED: &str = "Every project of this computer shares it.";
const ROUTINE: &str = "A routine starts sessions by itself, with nobody there.";
const ON_FORGE: &str = "It goes online, beside the project's code, where others can see it.";
const ON_TRACKER: &str = "It goes online, in the project's tickets, where others can see it.";
const CHECKS: &str =
    "It acts on what the project runs online: its checks, or what puts it in service.";
// A line each, as a table.
#[rustfmt::skip]
const OWN: &[Own] = &[
    ("tasks", "add", "project", "Add a task to the project?", TASK_RUNS, "Add it"),
    ("tasks", "edit", "project", "Change a task of the project?", TASK_RUNS, "Change it"),
    ("tasks", "remove", "project", "Remove a task of the project?", "The project's agents can no longer run it by its name.", "Remove it"),
    ("setup", "add", "project", "Add a step to the workspaces' setup?", SETUP, "Add it"),
    ("setup", "remove", "project", "Remove a step of the workspaces' setup?", SETUP, "Remove it"),
    ("setup", "", "project", "Change the workspaces' setup?", SETUP, "Change it"),
    ("skills", "add", "project", "Add a skill to the project?", SKILL, "Add it"),
    ("skills", "edit", "project", "Change a skill of the project?", SKILL, "Change it"),
    ("skills", "remove", "project", "Remove a skill of the project?", "The project's agents no longer read it.", "Remove it"),
    ("commands", "add", "project", "Add a command to the project?", COMMAND, "Add it"),
    ("commands", "edit", "project", "Change a command of the project?", COMMAND, "Change it"),
    ("commands", "remove", "project", "Remove a command of the project?", "It is no longer offered in the project's sessions.", "Remove it"),
    ("project", "set_settings", "project", "Change the project's settings?", "They hold for all the project's sessions.", "Change them"),
    ("project", "set_rules", "project", "Change the project's rules?", "The agents started after it in this project follow them.", "Change them"),
    ("project", "set_about", "about", "Change what agents are told about you?", "Every agent started after it reads it.", "Change it"),
    ("workspace", "create", "workspace", "Make a workspace?", "The project's setup steps are done, and their commands run on this computer.", "Make it"),
    ("workspace", "prepare", "workspace", "Prepare a workspace again?", "The project's setup steps are done, and their commands run on this computer.", "Prepare it"),
    ("workspace", "link_ticket", "workspace", "Link a workspace to a ticket?", "The agents of the workspace then read the ticket.", "Link it"),
    ("workspace", "rename_branch", "workspace", "Rename the branch of a workspace?", "Its pull requests then follow the new name.", "Rename it"),
    ("services", "add", "service", "Add a service to this computer?", "A program that runs on this computer when it is needed. Every project shares it.", "Add it"),
    ("services", "edit", "service", "Change a service of this computer?", SHARED, "Change it"),
    ("services", "remove", "service", "Remove a service of this computer?", SHARED, "Remove it"),
    ("services", "start", "service", "Start a service?", "It runs on this computer until it is stopped. Every project shares it.", "Start it"),
    ("services", "stop", "service", "Stop a service?", "Every project that uses it does without it until it is started again.", "Stop it"),
    ("routine", "create", "routine", "Make a routine?", ROUTINE, "Make it"),
    ("routine", "pause", "routine", "Pause a routine?", "It starts no session until it is resumed.", "Pause it"),
    ("routine", "resume", "routine", "Resume a routine?", ROUTINE, "Resume it"),
    ("routine", "run", "routine", "Run a routine now?", ROUTINE, "Run it"),
    ("routine", "remove", "routine", "Remove a routine?", "It starts no session any more.", "Remove it"),
    ("routine", "edit", "routine", "Change a routine?", ROUTINE, "Change it"),
    ("agent_launch", "", "session", "Start a session?", "An agent starts to work, with the tools of its project.", "Start it"),
    ("agent_stop", "", "session", "End a session?", "Its agents and what they run stop.", "End it"),
    ("bot_create", "", "bot", "Make a bot?", "It works on its own, in the projects it is given.", "Make it"),
    ("session_send", "", "send", "Write to another session?", "The agent of that session reads it as a message, and may act on it.", "Send it"),
    ("session_read", "", "read_session", "Read another session's conversation?", "The agent sees what was said there. Nothing is changed.", "Let it read"),
    ("connections", "remove", "connections", "Remove a connection?", "No agent of any project has it any more.", "Remove it"),
    ("connections", "off", "connections", "Turn a connection off?", "No agent of any project has it until it is turned on.", "Turn it off"),
    ("connections", "", "connections", "Change this computer's connections?", "What a connection can do is open to the agents of every project.", "Change them"),
    ("forge", "create", "pull_request", "Open a pull request?", ON_FORGE, "Open it"),
    ("forge", "comment", "pull_request", "Write on a pull request?", ON_FORGE, "Send it"),
    ("forge", "reply", "pull_request", "Answer on a pull request?", ON_FORGE, "Send it"),
    ("forge", "review", "pull_request", "Review a pull request?", ON_FORGE, "Send it"),
    ("forge", "resolve", "pull_request", "Settle or reopen a remark on a pull request?", ON_FORGE, "Do it"),
    ("forge", "edit", "pull_request", "Change a pull request?", ON_FORGE, "Change it"),
    ("forge", "merge", "pull_request", "Merge a pull request?", "Its changes go into the branch it is for, for everyone.", "Merge it"),
    ("forge", "close", "pull_request", "Close a pull request?", ON_FORGE, "Close it"),
    ("forge", "reopen", "pull_request", "Reopen a pull request?", ON_FORGE, "Reopen it"),
    ("forge", "rerun", "checks", "Run checks again?", CHECKS, "Run them"),
    ("forge", "run", "checks", "Start a pipeline?", CHECKS, "Start it"),
    ("forge", "stop", "checks", "Stop a pipeline?", CHECKS, "Stop it"),
    ("forge", "step", "checks", "Start a step of a pipeline?", CHECKS, "Start it"),
    ("tickets", "create", "ticket", "Open a ticket?", ON_TRACKER, "Open it"),
    ("tickets", "comment", "ticket", "Write on a ticket?", ON_TRACKER, "Send it"),
    ("tickets", "reply", "ticket", "Answer on a ticket?", ON_TRACKER, "Send it"),
    ("tickets", "edit", "ticket", "Change a ticket?", ON_TRACKER, "Change it"),
    ("tickets", "status", "ticket", "Move a ticket?", ON_TRACKER, "Move it"),
    ("tickets", "close", "ticket", "Close a ticket?", ON_TRACKER, "Close it"),
    ("tickets", "reopen", "ticket", "Reopen a ticket?", ON_TRACKER, "Reopen it"),
    ("tickets", "link", "ticket", "Link two tickets?", ON_TRACKER, "Link them"),
    ("tickets", "unlink", "ticket", "Remove a link between tickets?", ON_TRACKER, "Remove it"),
    ("tickets", "comment_edit", "ticket", "Change a comment of a ticket?", ON_TRACKER, "Change it"),
    ("tickets", "comment_delete", "ticket", "Delete a comment of a ticket?", "It is removed online, for everyone.", "Delete it"),
    ("tickets", "milestone_create", "ticket", "Make a milestone?", ON_TRACKER, "Make it"),
    ("tickets", "milestone_edit", "ticket", "Change a milestone?", ON_TRACKER, "Change it"),
    ("tickets", "log_time", "ticket", "Log time on a ticket?", ON_TRACKER, "Log it"),
    ("tickets", "worklog_edit", "ticket", "Change time logged on a ticket?", ON_TRACKER, "Change it"),
    ("tickets", "worklog_delete", "ticket", "Delete time logged on a ticket?", "What is deleted cannot be got back.", "Delete it"),
];
