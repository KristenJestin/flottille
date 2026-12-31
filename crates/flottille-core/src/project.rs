//! A project: a folder, its repositories, and the configuration Flottille keeps for it, one TOML
//! file per project (`docs/projects.md`).

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use serde::de::{self, Deserializer, SeqAccess, Visitor};
use serde::{Deserialize, Serialize, Serializer};

use crate::commands::{Command, OBSOLETE_GRANTS};
use crate::declared::{ProjectTracker, RepositoryForge};
use crate::params::TaskParam;
use crate::place::{self, Place};

/// Children running at once per project: the bounds of `max_children`.
pub const CHILDREN_CAP: std::ops::RangeInclusive<u8> = 1..=12;
const DEFAULT_CHILDREN_CAP: u8 = 12;
/// Seconds a run step of the setup may take unless the project or the step says otherwise.
const DEFAULT_RUN_TIME_LIMIT: u64 = 30 * 60;

/// A configuration that cannot be used, said with its file and, when there is one, its key.
#[derive(Clone, Debug, PartialEq)]
pub struct ConfigError {
    /// The project's name: its file is `projects/<name>.toml`.
    pub name: String,
    /// `<key>: <what is wrong>`, or just what is wrong when no key is to blame.
    pub message: String,
}

impl ConfigError {
    pub fn file(&self) -> String {
        format!("projects/{}.toml", self.name)
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.file(), self.message)
    }
}

impl std::error::Error for ConfigError {}

/// One git repository of a project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Repository {
    /// Relative to the project folder, `.` for the folder itself.
    pub path: String,
    #[serde(default = "default_remote")]
    pub remote: String,
    /// Branches in order of preference: the first one that exists on the remote is the base.
    #[serde(default = "default_base")]
    pub base: Vec<String>,
    /// Paths of the repositories of the project this one is built on: they come first when
    /// preparing and merging.
    #[serde(default)]
    pub depends_on: Vec<String>,
    /// The forge it is on, as the user declared it; none is read nor written without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forge: Option<RepositoryForge>,
    /// "Delete the branch on merge": a merge by `forge` deletes the pull request's source branch
    /// on the forge, unless the merge says otherwise (`docs/projects.md`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub delete_branch_on_merge: bool,
    /// The checks an agent's `git commit` in it runs first, the user's own, never read from its
    /// hooks (`docs/projects.md`, "Commit checks").
    #[serde(default, skip_serializing_if = "CommitChecks::is_empty")]
    pub commit_checks: CommitChecks,
}

/// A repository's commit checks: command lines run without a shell before an agent's commit in
/// it, as its `pre-commit` and `commit-msg` hooks would run for the user.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommitChecks {
    /// Run in the repository's folder before the commit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pre_commit: Vec<String>,
    /// Run on the commit's message, the file `{message_file}`, before the commit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commit_msg: Vec<String>,
}

impl CommitChecks {
    pub fn is_empty(&self) -> bool {
        self.pre_commit.is_empty() && self.commit_msg.is_empty()
    }
}

/// The remote of a repository whose file names none.
pub const REMOTE: &str = "origin";

fn default_remote() -> String {
    REMOTE.into()
}

fn default_base() -> Vec<String> {
    vec!["main".into()]
}

/// A text an agent reads with a tool when it is relevant, in place of instructions loaded every
/// time (`docs/skills.md`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Skill {
    /// One line: what the agent is told of it, never the content.
    pub description: String,
    /// A file or a folder of files, relative to the project folder; none for a skill whose text
    /// Flottille keeps in its data folder (`Skill::text_file`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

impl Skill {
    /// Where the text of a skill without a path is kept: a Markdown file of Flottille's data
    /// folder, so that writing it never writes in the project.
    pub fn text_file(data: &Path, project: &str, name: &str) -> PathBuf {
        data.join("skills").join(project).join(format!("{name}.md"))
    }
}

/// How the project's pull requests are opened (`docs/commands.md`, "The project's pull
/// requests"): the title's format, told to the agent that opens them, and the reviewers Flottille
/// asks for each one it opens.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PullRequests {
    /// The format of a title, in the project's words: `type(TICKET): subject`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The forge's names of the people asked to review each pull request.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reviewers: Vec<String>,
    /// The description of a pull request opened without one, in Markdown: an agent fills it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
}

impl PullRequests {
    pub fn is_empty(&self) -> bool {
        self.title.is_none() && self.reviewers.is_empty() && self.template.is_none()
    }
}

/// A task of the project: a named, ready command line, for the user and for agents.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    /// One command line, run without a shell.
    pub line: String,
    /// Where it runs: the path of one of the repositories; the workspace folder when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    /// Keeps running (a development server): started, not waited for.
    #[serde(default)]
    pub serve: bool,
    /// A check (tests, lint): says whether the work is sound.
    #[serde(default)]
    pub check: bool,
    /// Changes nothing, so a read-only place may run it.
    #[serde(default)]
    pub read_only: bool,
    /// Held for approval each time an agent runs it.
    #[serde(default)]
    pub ask_before_running: bool,
    /// A run of it that a daemon's stop or crash interrupted is started again at the next start
    /// (`docs/projects.md`, "Tasks").
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub restart_after_stop: bool,
    /// When a run of it is ready: until then it is starting. Without it, a run has no ready state.
    /// Boxed, as `url`: a task is carried by value in the gate's answers, which stay small.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<Box<Ready>>,
    /// When a ready run of it is down, its process still running. Without it, a run ready by a
    /// line is never down.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub down: Option<Box<Down>>,
    /// Where a run of it answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<Box<TaskUrl>>,
    /// The services of the machine started, and waited for, before it runs (`service.rs`). A
    /// boxed slice, not a `Vec`, for the gate's answers to stay small.
    #[serde(default, skip_serializing_if = "<[String]>::is_empty")]
    pub needs: Box<[String]>,
    /// Its typed, bounded parameters, each value whole arguments after its line
    /// (`crate::params`). A boxed slice, as `needs`.
    #[serde(default, skip_serializing_if = "<[TaskParam]>::is_empty")]
    pub params: Box<[TaskParam]>,
    /// What a run of it does once it exits with 0: the served tasks it restarts. Boxed, as
    /// `ready`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub then: Option<Box<Then>>,
    /// Obsolete: who added it (a line the user allowed always). Read and not followed: the line
    /// is a plain task, and the daemon's migration drops the key.
    ///
    /// Boxed: with `toml`'s `preserve_order`, a `Value` is large enough to make every `Task` too
    /// big to travel in an `Err`.
    #[serde(default, skip_serializing)]
    pub added_by: Option<Box<toml::Value>>,
}

/// When a run of a task is ready (`docs/projects.md`, "Tasks"); each is a template, `{url}`
/// standing for the run's address.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ready {
    /// Once a line of its output holds this text.
    Line(String),
    /// Once a request to this address is answered, whatever the status; once ready, an answer of
    /// 500 and above is a failed probe.
    Url(String),
    /// Once this line, run in the task's folder, exits with 0.
    Command(String),
}

impl Ready {
    /// In words, after the task's line: `ready once …`.
    pub fn said(&self) -> String {
        match self {
            Ready::Line(text) => format!("ready once a line says “{text}”"),
            Ready::Url(url) => format!("ready once {url} answers"),
            Ready::Command(line) => format!("ready once `{line}` succeeds"),
        }
    }

    /// The line it runs, for `command`.
    pub fn command(&self) -> Option<&str> {
        match self {
            Ready::Command(line) => Some(line),
            _ => None,
        }
    }
}

/// When a ready run of a task is down (`docs/projects.md`, "Tasks"): a template, `{url}` standing
/// for the run's address.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Down {
    /// Once a line of its output holds this text.
    pub line: String,
}

/// What a run of a task does once it exits with 0 (`docs/projects.md`, "Tasks").
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Then {
    /// The served tasks of the project whose runs in the same place are restarted: a task that
    /// changes what a server reads only when it starts (its database, an environment file).
    #[serde(default)]
    pub restart: Vec<String>,
}

/// Where a run of a task answers: an address, a template, or a line that prints it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TaskUrl {
    Address(String),
    Command { command: String },
}

impl TaskUrl {
    /// In words, after the task's line.
    pub fn said(&self) -> String {
        match self {
            TaskUrl::Address(url) => format!("at {url}"),
            TaskUrl::Command { command } => format!("its address from `{command}`"),
        }
    }

    /// The line it runs, for `command`.
    pub fn command(&self) -> Option<&str> {
        match self {
            TaskUrl::Command { command } => Some(command),
            TaskUrl::Address(_) => None,
        }
    }
}

impl Task {
    /// The served tasks a run of it restarts once it exits with 0.
    pub fn restarts(&self) -> &[String] {
        self.then.as_deref().map_or(&[], |then| &then.restart)
    }

    /// The lines besides its own that a run of it runs: its ready's and its address's commands.
    pub fn other_lines(&self) -> Vec<&str> {
        self.ready
            .as_deref()
            .and_then(Ready::command)
            .into_iter()
            .chain(self.url.as_deref().and_then(TaskUrl::command))
            .collect()
    }
}

/// One step of the setup that prepares a new workspace, as written: exactly one of `copy`,
/// `link`, `root_entries`, `run` and `task`, done in one repository, in each, or in the
/// workspace folder (`docs/projects.md`). Chosen at each creation: `checked` is its default.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupStep {
    /// What the creation's dialog calls it, and what a creation names it by; its kind and target
    /// when left out ([`SetupStep::name`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Whether it runs when a creation names no steps, and its box in the dialog.
    #[serde(default = "checked_by_default", skip_serializing_if = "Clone::clone")]
    pub checked: bool,
    /// Globs of files to copy from the main checkout, never over a file already there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<Vec<String>>,
    /// One entry of the main checkout, linked into the workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// Every top-level entry of the project folder that is neither a repository nor `.git` nor
    /// `.gitignore`, linked into the workspace folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_entries: Option<bool>,
    /// One command line, its words templated, run without a shell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// A task of the project. `command`, its name before tasks, is still read.
    #[serde(default, alias = "command", skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// The values of the task's parameters, with `task` only.
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub params: serde_json::Map<String, serde_json::Value>,
    /// Where the step is done; the workspace folder when left out (or, for a task, where the
    /// task says).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    /// Done once in each repository of the workspace, in dependency order, leaves first.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub for_each_repository: bool,
    /// Seconds a `run` or a `task` may take, in place of the project's `run_time_limit`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_limit: Option<u64>,
}

/// What a setup step does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StepKind<'a> {
    Copy(&'a [String]),
    Link(&'a str),
    RootEntries,
    Run(&'a str),
    Task(&'a str),
}

impl Default for SetupStep {
    fn default() -> Self {
        SetupStep {
            label: None,
            checked: true,
            copy: None,
            link: None,
            root_entries: None,
            run: None,
            task: None,
            params: serde_json::Map::new(),
            repository: None,
            for_each_repository: false,
            time_limit: None,
        }
    }
}

impl SetupStep {
    /// What it is called without a label: its kind and target, and the repository it is done in
    /// when it names one (`copy .env`, `run pnpm install in api`, `task db-own`). A step of a
    /// checked project holds one kind.
    pub fn derived_name(&self) -> String {
        let named = match self.kinds().first() {
            Some(StepKind::Copy(globs)) => format!("copy {}", globs.join(" ")),
            Some(StepKind::Link(path)) => format!("link {path}"),
            Some(StepKind::RootEntries) => "root entries".to_owned(),
            Some(StepKind::Run(line)) => format!("run {line}"),
            Some(StepKind::Task(name)) => format!("task {name}"),
            None => "a step of no kind".to_owned(),
        };
        match &self.repository {
            Some(repository) => format!("{named} in {repository}"),
            None => named,
        }
    }

    /// What the step does. A step of a checked project holds exactly one kind.
    pub fn kind(&self) -> StepKind<'_> {
        self.kinds()
            .into_iter()
            .next()
            .expect("a checked setup step holds one kind")
    }

    fn kinds(&self) -> Vec<StepKind<'_>> {
        let mut kinds = Vec::new();
        if let Some(globs) = &self.copy {
            kinds.push(StepKind::Copy(globs));
        }
        if let Some(path) = &self.link {
            kinds.push(StepKind::Link(path));
        }
        if self.root_entries.is_some() {
            kinds.push(StepKind::RootEntries);
        }
        if let Some(line) = &self.run {
            kinds.push(StepKind::Run(line));
        }
        if let Some(name) = &self.task {
            kinds.push(StepKind::Task(name));
        }
        kinds
    }
}

/// One step of the teardown, run when a workspace is removed, before anything is touched: one
/// `run` line or one `task`, where a setup step would run it (`docs/projects.md`, "The
/// teardown"). Chosen at each removal: `checked` is its default.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TeardownStep {
    /// What the removal's confirmation calls it, and what a removal names it by. Required.
    #[serde(default)]
    pub label: String,
    /// Whether it runs when the removal names no steps, and its box in the confirmation.
    #[serde(default = "checked_by_default", skip_serializing_if = "Clone::clone")]
    pub checked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub params: serde_json::Map<String, serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub for_each_repository: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_limit: Option<u64>,
    #[serde(default, skip_serializing_if = "OnFailure::is_warn")]
    pub on_failure: OnFailure,
    // A setup step's kinds that undo nothing: read only to be refused in their own words.
    #[serde(default, skip_serializing)]
    copy: Option<de::IgnoredAny>,
    #[serde(default, skip_serializing)]
    link: Option<de::IgnoredAny>,
    #[serde(default, skip_serializing)]
    root_entries: Option<de::IgnoredAny>,
}

fn checked_by_default() -> bool {
    true
}

/// What a teardown step that fails does to the removal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnFailure {
    /// Said, and the removal goes on.
    #[default]
    Warn,
    /// The removal stops before any worktree is touched, unless it is forced.
    Block,
}

impl OnFailure {
    pub fn is_warn(&self) -> bool {
        *self == OnFailure::Warn
    }
}

impl TeardownStep {
    /// A step running `line`, checked, warning on a failure.
    pub fn run(label: &str, line: &str) -> TeardownStep {
        TeardownStep {
            label: label.into(),
            checked: true,
            run: Some(line.into()),
            task: None,
            params: serde_json::Map::new(),
            repository: None,
            for_each_repository: false,
            time_limit: None,
            on_failure: OnFailure::Warn,
            copy: None,
            link: None,
            root_entries: None,
        }
    }

    /// The setup step that would run the same line or task in the same places.
    pub fn as_setup(&self) -> SetupStep {
        SetupStep {
            run: self.run.clone(),
            task: self.task.clone(),
            params: self.params.clone(),
            repository: self.repository.clone(),
            for_each_repository: self.for_each_repository,
            time_limit: self.time_limit,
            ..SetupStep::default()
        }
    }

    /// What the step does: its line or its task. A step of a checked project holds one.
    pub fn kind(&self) -> StepKind<'_> {
        match (&self.run, &self.task) {
            (Some(line), _) => StepKind::Run(line),
            (None, Some(name)) => StepKind::Task(name),
            (None, None) => panic!("a checked teardown step holds run or task"),
        }
    }
}

/// The repositories a new workspace takes.
#[derive(Clone, Debug, PartialEq)]
pub enum RepositorySet {
    All,
    Only(Vec<String>),
}

impl Serialize for RepositorySet {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            RepositorySet::All => serializer.serialize_str("all"),
            RepositorySet::Only(paths) => paths.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for RepositorySet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Reading;
        impl<'de> Visitor<'de> for Reading {
            type Value = RepositorySet;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(r#""all" or a list of repository paths"#)
            }

            fn visit_str<E: de::Error>(self, word: &str) -> Result<Self::Value, E> {
                match word {
                    "all" => Ok(RepositorySet::All),
                    other => Err(E::invalid_value(de::Unexpected::Str(other), &self)),
                }
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut paths = Vec::new();
                while let Some(path) = seq.next_element()? {
                    paths.push(path);
                }
                Ok(RepositorySet::Only(paths))
            }
        }
        deserializer.deserialize_any(Reading)
    }
}

/// A project as Flottille uses it: checked, with every default filled in.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Project {
    pub name: String,
    /// Absolute.
    pub folder: PathBuf,
    /// Starts the branches of the project's workspaces; a slug of the name unless set, and empty
    /// when the branch is to be the workspace's name alone.
    pub branch_prefix: String,
    /// A regular expression the branch a workspace starts, renames to or pushes must match; none
    /// by default (`docs/projects.md`, "Branch format").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch_format: Option<String>,
    /// How the project's sessions are titled, in the user's words, in place of the global rule
    /// (`docs/projects.md`, "Title rule"); none follows the global one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_rule: Option<String>,
    /// Where the workspaces are made; absolute: the project's own `workspaces_root` when it has
    /// one, else the user's default (`place`).
    pub workspaces_root: PathBuf,
    /// The project's own `workspaces_root` as the file says it (`~` and `<project>` not yet
    /// filled in); none follows the default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspaces_root_own: Option<String>,
    pub default_repositories: RepositorySet,
    /// Children running at once, within `CHILDREN_CAP`.
    pub max_children: u8,
    /// Seconds a run step of the setup may take before it is stopped, unless the step says.
    pub run_time_limit: u64,
    /// The provider of the agents started without one; the first enabled one when unset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// The model of the agents started on the project's provider without one; the provider's
    /// own default when unset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Programs with their leading arguments (`["git", "push"]`) that are refused to agents
    /// whatever else says; each entry is one word per element, never empty.
    pub never: Vec<Vec<String>>,
    /// At least one.
    pub repositories: Vec<Repository>,
    /// Name to templated value, handed to every command run in a workspace.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub variables: BTreeMap<String, String>,
    /// Named, ready command lines, for the user and for agents.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub tasks: BTreeMap<String, Task>,
    /// The steps that prepare a new workspace, in order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub setup: Vec<SetupStep>,
    /// The steps that undo what the setup made outside a workspace, run when it is removed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub teardown: Vec<TeardownStep>,
    /// Texts an agent reads with `skill_read`, by name.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub skills: BTreeMap<String, Skill>,
    /// Named instructions sent to an agent as a message (`docs/commands.md`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub commands: BTreeMap<String, Command>,
    #[serde(skip_serializing_if = "PullRequests::is_empty")]
    pub pull_requests: PullRequests,
    /// The user's checks of an agent's commit message, a pull request's title and a squash
    /// message: one command line each, `{message}` standing for a file holding the text
    /// (`docs/projects.md`, "Message checks"). None by default.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub message_checks: Vec<String>,
    /// The tracker of its tickets, as the user declared it; none is read without one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tracker: Option<ProjectTracker>,
    /// How its agents are told to work, added after the user's global rules (`docs/projects.md`,
    /// "Rules").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rules: Option<String>,
    /// What the user added to its rules from the memory (**Copy to my rules**), after its own and
    /// after whatever global rules apply (`rules_added`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rules_added: Option<String>,
    /// Each extension's switch and its own values for the project, by the extension's name, as
    /// written: the extension checks them against its schema (`docs/extensions.md`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: BTreeMap<String, serde_json::Map<String, serde_json::Value>>,
    /// Its agents get its rules alone: the user's global rules are left out (`rules_alone`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub rules_alone: bool,
    /// Its agents' runs may open windows on the user's screen: each gets a runtime folder of its
    /// own holding the session's Wayland socket alone (`docs/tools.md`). The user's alone: no
    /// agent's call sets it. Off by default.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub windows: bool,
    /// The project's part of the memory (`docs/memory.md`): `[memory]`, on by default.
    #[serde(skip_serializing_if = "ProjectMemory::is_default")]
    pub memory: ProjectMemory,
    /// Keys of the file that are no longer read, each with what replaces it: said, never
    /// followed nor refused.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub obsolete: Vec<String>,
    /// The machine whose launch made the project here, when Flottille made it: its settings that
    /// travel (`TRAVELLING`) follow that machine's at each launch (`docs/remote.md`, "What
    /// travels"). None for a project the user registered, whose settings are the user's alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_machine: Option<String>,
}

/// A project's `[memory]` (`docs/memory.md`): its switch, the memory on in it by default.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectMemory {
    #[serde(default = "memory_on")]
    pub on: bool,
    /// The private words a global entry could not name (removed, #2629): no longer read, and left
    /// in the file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub private: Vec<String>,
}

fn memory_on() -> bool {
    true
}

impl Default for ProjectMemory {
    fn default() -> ProjectMemory {
        ProjectMemory {
            on: true,
            private: Vec::new(),
        }
    }
}

impl ProjectMemory {
    fn is_default(&self) -> bool {
        *self == ProjectMemory::default()
    }
}

/// What is said of a `[forges]` table, which named Bitbucket Data Center hosts before each
/// repository declared its forge.
pub const OBSOLETE_FORGES: &str = "forges: no longer read: each repository declares its forge \
     (its `forge` key, or the project's Settings in the window), and Flottille never guesses it \
     from a host";

/// What is said of an `[agent_actions]` table, which let agents' window actions run on their own.
pub const OBSOLETE_AGENT_ACTIONS: &str = "agent_actions: no longer read: an agent's window \
     actions go through the gate's classes, and the session's mode decides what comes to you";

/// What `projects/<name>.toml` holds: the keys as written, before the defaults and the checks.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    name: Option<String>,
    folder: PathBuf,
    branch_prefix: Option<String>,
    branch_format: Option<String>,
    title_rule: Option<String>,
    workspaces_root: Option<String>,
    #[serde(default = "all_repositories")]
    default_repositories: RepositorySet,
    // Wide, so that a cap out of range is refused by the check, in its own words.
    #[serde(default = "default_children_cap")]
    max_children: i64,
    #[serde(default = "default_run_time_limit")]
    run_time_limit: u64,
    provider: Option<String>,
    model: Option<String>,
    #[serde(default)]
    never: Vec<Vec<String>>,
    repositories: Vec<Repository>,
    #[serde(default)]
    variables: BTreeMap<String, String>,
    /// The commands, and, in a file of an earlier version, the tasks: an entry with a `line` is
    /// a task (`Former`).
    #[serde(default)]
    commands: BTreeMap<String, toml::Value>,
    #[serde(default)]
    tasks: BTreeMap<String, Task>,
    #[serde(default)]
    setup: Vec<SetupStep>,
    #[serde(default)]
    teardown: Vec<TeardownStep>,
    #[serde(default)]
    skills: BTreeMap<String, Skill>,
    /// Former names, read for one release (`Former`): the setup, the skills, the commands.
    #[serde(default)]
    recipe: Vec<SetupStep>,
    #[serde(default)]
    references: BTreeMap<String, Skill>,
    #[serde(default)]
    procedures: BTreeMap<String, toml::Value>,
    #[serde(default)]
    pull_requests: PullRequests,
    #[serde(default)]
    message_checks: Vec<String>,
    tracker: Option<ProjectTracker>,
    /// Obsolete: read as nothing, and said (`OBSOLETE_AGENT_ACTIONS`).
    agent_actions: Option<toml::Value>,
    rules: Option<String>,
    rules_added: Option<String>,
    #[serde(default)]
    extensions: BTreeMap<String, serde_json::Map<String, serde_json::Value>>,
    #[serde(default)]
    rules_alone: bool,
    #[serde(default)]
    windows: bool,
    #[serde(default)]
    memory: ProjectMemory,
    /// Obsolete: read as nothing, and said (`OBSOLETE_FORGES`).
    forges: Option<toml::Value>,
    from_machine: Option<String>,
}

fn all_repositories() -> RepositorySet {
    RepositorySet::All
}

fn default_children_cap() -> i64 {
    DEFAULT_CHILDREN_CAP.into()
}

fn default_run_time_limit() -> u64 {
    DEFAULT_RUN_TIME_LIMIT
}

/// What a project's folder for its workspaces depends on besides its file.
pub struct Places<'a> {
    /// Flottille's configuration folder; none when it is not known, and a project's own folder
    /// is then not kept out of it.
    pub config: Option<&'a Path>,
    /// Flottille's data folder.
    pub data: &'a Path,
    /// The user's home, where a `~` leads.
    pub home: Option<&'a Path>,
    /// Where the workspaces of a project that names no folder go.
    pub default: &'a Place,
    /// The services of the machine, which a task's `needs` names; `None` when they are not
    /// known (their file cannot be read), and the names are then not checked.
    pub services: Option<&'a [String]>,
}

impl<'a> Places<'a> {
    /// The data folder for every project, and no home.
    pub fn of(data: &'a Path) -> Places<'a> {
        Places {
            config: None,
            data,
            home: None,
            default: &Place::Data,
            services: None,
        }
    }
}

impl Project {
    /// A project that takes everything by default: each repository with its remote `origin` and
    /// the base rule `[main]`, nothing else configured. `name` must be valid and `folder`
    /// absolute, `data` is Flottille's data folder.
    pub fn new(name: &str, folder: PathBuf, repositories: Vec<String>, data: &Path) -> Project {
        Project {
            name: name.to_owned(),
            folder,
            branch_prefix: slug(name),
            branch_format: None,
            title_rule: None,
            workspaces_root: data.join("workspaces").join(name),
            workspaces_root_own: None,
            default_repositories: RepositorySet::All,
            max_children: DEFAULT_CHILDREN_CAP,
            run_time_limit: DEFAULT_RUN_TIME_LIMIT,
            provider: None,
            model: None,
            never: Vec::new(),
            repositories: repositories
                .into_iter()
                .map(|path| Repository {
                    path,
                    remote: default_remote(),
                    base: default_base(),
                    depends_on: Vec::new(),
                    forge: None,
                    delete_branch_on_merge: false,
                    commit_checks: CommitChecks::default(),
                })
                .collect(),
            variables: BTreeMap::new(),
            tasks: BTreeMap::new(),
            setup: Vec::new(),
            teardown: Vec::new(),
            skills: BTreeMap::new(),
            commands: BTreeMap::new(),
            pull_requests: PullRequests::default(),
            message_checks: Vec::new(),
            tracker: None,
            rules: None,
            rules_added: None,
            extensions: BTreeMap::new(),
            rules_alone: false,
            windows: false,
            memory: ProjectMemory::default(),
            obsolete: Vec::new(),
            from_machine: None,
        }
    }

    /// The repositories, leaves first: each comes after those it depends on, and among those that
    /// are ready the first of the file comes first. For preparing a workspace and, later, merging.
    pub fn in_dependency_order(&self) -> Vec<&Repository> {
        let (mut order, left) = dependency_order(&self.repositories);
        // None are left for a project that was read from a file: a cycle is refused there.
        order.extend(left);
        order.into_iter().map(|i| &self.repositories[i]).collect()
    }

    /// These repositories of the project by dependency level, leaves first: a repository is in
    /// the level after the deepest of those it depends on among them, and a level keeps the order
    /// of `in_dependency_order`. For merging a stack, a level at a time. A path the project does
    /// not have is left out.
    pub fn dependency_levels(&self, paths: &[String]) -> Vec<Vec<String>> {
        let mut levels: Vec<(String, usize)> = Vec::new();
        for repository in self.in_dependency_order() {
            if !paths.contains(&repository.path) {
                continue;
            }
            let level = repository
                .depends_on
                .iter()
                .filter_map(|dependency| levels.iter().find(|(path, _)| path == dependency))
                .map(|(_, level)| level + 1)
                .max()
                .unwrap_or(0);
            levels.push((repository.path.clone(), level));
        }
        let mut grouped: Vec<Vec<String>> = Vec::new();
        for (path, level) in levels {
            if grouped.len() <= level {
                grouped.resize(level + 1, Vec::new());
            }
            grouped[level].push(path);
        }
        grouped
    }

    /// Reads and checks the text of `projects/<name>.toml`. `data` is Flottille's data folder,
    /// where the default workspaces root lives. The first problem found is the one reported.
    pub fn parse(name: &str, text: &str, data: &Path) -> Result<Project, ConfigError> {
        Project::parse_in(name, text, &Places::of(data))
    }

    /// As [`Project::parse`], with the user's default place for the workspaces of a project that
    /// names none.
    pub fn parse_in(name: &str, text: &str, places: &Places) -> Result<Project, ConfigError> {
        let refuse = |message: String| ConfigError {
            name: name.to_owned(),
            message,
        };
        if !valid_name(name) {
            return Err(refuse(
                "name: must be 1 to 64 letters, digits, dots, dashes or underscores, starting \
                 with a letter or a digit"
                    .into(),
            ));
        }
        let line_of = |error: &toml::de::Error| {
            let line = error
                .span()
                .map(|span| text[..span.start].matches('\n').count() + 1);
            line.map_or_else(
                || error.message().to_owned(),
                |line| format!("line {line}: {}", error.message()),
            )
        };
        let reading = toml::Deserializer::parse(text).map_err(|e| refuse(line_of(&e)))?;
        let file: File = serde_path_to_error::deserialize(reading).map_err(|error| {
            let key = error.path().to_string();
            let cause = error.inner();
            // The path of a problem about the whole file is `.`: no key to name.
            refuse(match key.as_str() {
                "." => cause.message().to_owned(),
                key => format!("{key}: {}", cause.message()),
            })
        })?;
        check(name, file, places).map_err(refuse)
    }

    /// The branch of a workspace named `name` when none is given: the name alone when the
    /// project has no branch prefix.
    pub fn default_branch(&self, name: &str) -> String {
        match self.branch_prefix.as_str() {
            "" => name.to_owned(),
            prefix => format!("{prefix}/{name}"),
        }
    }

    /// Why `branch` cannot be started, renamed to or pushed: it does not match the project's
    /// branch format. None without a format.
    pub fn branch_refusal(&self, branch: &str) -> Option<String> {
        let format = self.branch_format.as_deref()?;
        (!branch_matches(format, branch)).then(|| {
            format!("the branch {branch} does not match the project's branch format {format}")
        })
    }

    /// The text of the project's file.
    pub fn to_toml(&self) -> crate::Result<String> {
        let refused = |error: &dyn fmt::Display| {
            crate::Error::Refused(format!("cannot write the file of {}: {error}", self.name))
        };
        // The folder the workspaces resolve to is not the file's: a project that names none
        // follows the user's default, whatever it becomes.
        let mut table = toml::Table::try_from(self).map_err(|e| refused(&e))?;
        table.remove("workspaces_root");
        if let Some(own) = table.remove("workspaces_root_own") {
            table.insert("workspaces_root".into(), own);
        }
        toml::to_string_pretty(&table).map_err(|e| refused(&e))
    }
}

/// The checks and defaults of a project; the error is `<key>: <what is wrong>`.
fn check(name: &str, mut file: File, places: &Places) -> Result<Project, String> {
    let Current {
        tasks,
        setup,
        skills,
        commands,
    } = current(&mut file)?;
    if let Some(inside) = &file.name
        && inside != name
    {
        return Err(format!("name: must be \"{name}\", like the file"));
    }
    if !file.folder.is_absolute() {
        return Err(format!(
            "folder: must be absolute, not \"{}\"",
            file.folder.display()
        ));
    }
    let branch_prefix = match file.branch_prefix {
        Some(prefix) if prefix.contains(char::is_whitespace) => {
            return Err("branch_prefix: must not hold spaces".into());
        }
        Some(prefix) => prefix,
        None => slug(name),
    };
    if let Some(format) = &file.branch_format {
        check_branch_format(format).map_err(|why| format!("branch_format: {why}"))?;
    }
    // Written by hand, it keeps the limits `project.set_conventions` checks.
    let title_rule = match &file.title_rule {
        Some(rule) => {
            crate::provider::check_title_rule(rule).map_err(|why| format!("title_rule: {why}"))?
        }
        None => None,
    };
    let own_root = match &file.workspaces_root {
        Some(own) => Some(place::typed(own, name, places.home, "workspaces_root")?),
        None => None,
    };
    let workspaces_root = match own_root.clone() {
        Some(root) => root,
        None => places.default.resolve(
            name,
            &file.folder,
            places.data,
            places.home,
            "workspaces_root",
        )?,
    };
    let max_children = u8::try_from(file.max_children)
        .ok()
        .filter(|cap| CHILDREN_CAP.contains(cap))
        .ok_or_else(|| {
            format!(
                "max_children: must be between {} and {}, not {}",
                CHILDREN_CAP.start(),
                CHILDREN_CAP.end(),
                file.max_children
            )
        })?;
    if file.run_time_limit == 0 {
        return Err("run_time_limit: must be at least 1 second".into());
    }
    if let Some(provider) = &file.provider
        && !crate::provider::known(provider)
    {
        return Err(format!(
            "provider: unknown provider \"{provider}\": the providers are {}",
            crate::provider::NAMES.join(", ")
        ));
    }
    if file
        .model
        .as_ref()
        .is_some_and(|model| model.trim().is_empty())
    {
        return Err("model: must not be empty".into());
    }
    for (index, entry) in file.never.iter().enumerate() {
        if entry.is_empty() {
            return Err(format!("never[{index}]: must not be empty"));
        }
        if entry.iter().any(|word| word.trim().is_empty()) {
            return Err(format!("never[{index}]: must not hold an empty word"));
        }
    }

    check_repositories(&file.repositories)?;
    // Only a root the project names is judged here: a default that is refused falls back to the
    // data folder before it gets to a project, and one project's file must not hide the others.
    if let Some(root) = &own_root {
        let repositories: Vec<PathBuf> = file
            .repositories
            .iter()
            .map(|repository| file.folder.join(&repository.path))
            .collect();
        let avoid = place::Avoid {
            config: places.config,
            data: places.data,
            home: places.home,
        };
        place::allowed(root, &avoid, &repositories, "workspaces_root")?;
    }
    let known = |path: &str| file.repositories.iter().any(|r| r.path == path);
    let unknown = |key: String, path: &str| format!("{key}: unknown repository \"{path}\"");
    match &file.default_repositories {
        RepositorySet::Only(paths) if paths.is_empty() => {
            return Err("default_repositories: must name at least one repository".into());
        }
        RepositorySet::Only(paths) => {
            if let Some(path) = paths.iter().find(|path| !known(path)) {
                return Err(unknown("default_repositories".into(), path));
            }
        }
        RepositorySet::All => {}
    }
    for (index, repository) in file.repositories.iter().enumerate() {
        let key = format!("repositories[{index}].depends_on");
        for dependency in &repository.depends_on {
            if *dependency == repository.path {
                return Err(format!("{key}: a repository cannot depend on itself"));
            }
            if !known(dependency) {
                return Err(unknown(key, dependency));
            }
        }
    }
    let (_, left) = dependency_order(&file.repositories);
    if !left.is_empty() {
        let (index, cycle) = cycle_among(&file.repositories, &left);
        return Err(format!(
            "repositories[{index}].depends_on: cycle {}",
            cycle.join(" -> ")
        ));
    }

    for (variable, value) in &file.variables {
        let mut chars = variable.chars();
        let start = chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
        if !start || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(format!(
                "variables.{variable}: must be a name made of letters, digits and underscores, \
                 not starting with a digit"
            ));
        }
        crate::variables::check(value).map_err(|error| format!("variables.{variable}: {error}"))?;
    }
    for (task, entry) in &tasks {
        check_task(task, entry, &known).map_err(|error| format!("tasks.{task}{error}"))?;
        if let Some(services) = places.services {
            crate::service::check_needs(&entry.needs, &|need| {
                services.iter().any(|service| service == need)
            })
            .map_err(|error| format!("tasks.{task}.needs: {error}"))?;
        }
        check_restarts(entry, &tasks).map_err(|error| format!("tasks.{task}{error}"))?;
    }

    for (index, step) in setup.iter().enumerate() {
        check_step(&format!("setup[{index}]"), step, &known, &tasks)?;
    }
    check_setup_names(&setup)?;
    for (index, step) in file.teardown.iter().enumerate() {
        check_teardown_step(&format!("teardown[{index}]"), step, &known, &tasks)?;
        if file.teardown[..index].iter().any(|s| s.label == step.label) {
            return Err(format!(
                "teardown[{index}].label: another step is labelled \"{}\": a removal names a \
                 step by its label",
                step.label
            ));
        }
    }
    for (name, command) in &commands {
        command.check(name)?;
    }
    if file
        .pull_requests
        .title
        .as_ref()
        .is_some_and(|title| title.trim().is_empty())
    {
        return Err("pull_requests.title: must not be empty".into());
    }
    if file
        .pull_requests
        .template
        .as_ref()
        .is_some_and(|template| template.trim().is_empty())
    {
        return Err("pull_requests.template: must not be empty".into());
    }
    for (index, reviewer) in file.pull_requests.reviewers.iter().enumerate() {
        // Each is one `--reviewer` of the forge's command line, never an option of its own.
        if reviewer.is_empty()
            || reviewer.starts_with('-')
            || reviewer.contains(|c: char| c == ',' || c.is_whitespace())
        {
            return Err(format!(
                "pull_requests.reviewers[{index}]: must be one name of the forge, without spaces \
                 nor commas, not starting with -"
            ));
        }
    }

    for (index, line) in file.message_checks.iter().enumerate() {
        check_message_check(line).map_err(|error| format!("message_checks[{index}]: {error}"))?;
    }

    for (skill, entry) in &skills {
        check_skill(skill, entry).map_err(|error| format!("skills.{skill}{error}"))?;
    }

    let mut repositories = file.repositories;
    for (index, repository) in repositories.iter_mut().enumerate() {
        if let Some(forge) = &mut repository.forge {
            forge
                .check()
                .map_err(|error| format!("repositories[{index}].forge{error}"))?;
        }
    }
    let mut tracker = file.tracker;
    if let Some(tracker) = &mut tracker {
        tracker.check().map_err(|error| format!("tracker{error}"))?;
        if let ProjectTracker::Github { repository } = tracker {
            match repositories.iter().find(|r| &r.path == repository) {
                None => return Err(unknown("tracker.repository".into(), repository)),
                Some(found) if !matches!(found.forge, Some(RepositoryForge::Github { .. })) => {
                    return Err(format!(
                        "tracker.repository: {repository} is not declared on GitHub: its issues \
                         are read on the GitHub repository its forge names"
                    ));
                }
                Some(_) => {}
            }
        }
    }
    let mut obsolete = match file.forges {
        Some(_) => vec![OBSOLETE_FORGES.to_owned()],
        None => Vec::new(),
    };
    if file.agent_actions.is_some() {
        obsolete.push(OBSOLETE_AGENT_ACTIONS.to_owned());
    }
    for (name, command) in &commands {
        if command.grants.is_some() || command.children.is_some() {
            obsolete.push(format!(
                "commands.{name}.grants, children: {OBSOLETE_GRANTS}"
            ));
        }
    }

    Ok(Project {
        name: name.to_owned(),
        folder: file.folder,
        branch_prefix,
        branch_format: file.branch_format,
        title_rule,
        workspaces_root,
        workspaces_root_own: file.workspaces_root,
        default_repositories: file.default_repositories,
        max_children,
        run_time_limit: file.run_time_limit,
        provider: file.provider,
        model: file.model,
        never: file.never,
        repositories,
        variables: file.variables,
        tasks,
        setup,
        teardown: file.teardown,
        skills,
        commands,
        pull_requests: file.pull_requests,
        message_checks: file.message_checks,
        tracker,
        rules: file.rules,
        rules_added: file.rules_added,
        extensions: file.extensions,
        rules_alone: file.rules_alone,
        windows: file.windows,
        memory: file.memory,
        obsolete,
        from_machine: file.from_machine,
    })
}

/// The tasks, the setup, the skills and the commands of a file, those it holds under their former
/// names included: `[commands.<name>]` with a `line` (a task, before tasks had their name),
/// `[[recipe]]`, `[references.<name>]` and `[procedures.<name>]`. They are read for one release,
/// and the daemon renames them in the file at its start.
struct Current {
    tasks: BTreeMap<String, Task>,
    setup: Vec<SetupStep>,
    skills: BTreeMap<String, Skill>,
    commands: BTreeMap<String, Command>,
}

fn current(file: &mut File) -> Result<Current, String> {
    fn read<T: serde::de::DeserializeOwned>(key: &str, value: toml::Value) -> Result<T, String> {
        serde_path_to_error::deserialize(value).map_err(|error| {
            match error.path().to_string().as_str() {
                "." => format!("{key}: {}", error.inner().message()),
                path => format!("{key}.{path}: {}", error.inner().message()),
            }
        })
    }
    let twice = |key: String, other: &str| {
        format!("{key}: the file holds it under {other} too: keep one of them")
    };
    let mut tasks = std::mem::take(&mut file.tasks);
    let mut commands = BTreeMap::new();
    for (name, value) in std::mem::take(&mut file.commands) {
        let key = format!("commands.{name}");
        if value.get("line").is_some() {
            if tasks.contains_key(&name) {
                return Err(twice(key, &format!("tasks.{name}")));
            }
            tasks.insert(name, read(&key, value)?);
        } else {
            commands.insert(name, read::<Command>(&key, value)?);
        }
    }
    for (name, value) in std::mem::take(&mut file.procedures) {
        let key = format!("procedures.{name}");
        if commands.contains_key(&name) {
            return Err(twice(key, &format!("commands.{name}")));
        }
        commands.insert(name, read(&key, value)?);
    }
    let mut skills = std::mem::take(&mut file.skills);
    for (name, skill) in std::mem::take(&mut file.references) {
        if skills.contains_key(&name) {
            return Err(twice(
                format!("references.{name}"),
                &format!("skills.{name}"),
            ));
        }
        skills.insert(name, skill);
    }
    let setup = match (
        std::mem::take(&mut file.setup),
        std::mem::take(&mut file.recipe),
    ) {
        (setup, recipe) if recipe.is_empty() => setup,
        (setup, _) if !setup.is_empty() => return Err(twice("recipe".into(), "setup")),
        (_, recipe) => recipe,
    };
    Ok(Current {
        tasks,
        setup,
        skills,
        commands,
    })
}

/// What is wrong with a task, as `<.key>: <what>` to follow `tasks.<name>`.
pub fn check_task(name: &str, task: &Task, known: &dyn Fn(&str) -> bool) -> Result<(), String> {
    if name.is_empty() || name.contains(char::is_whitespace) {
        return Err(": the name must not be empty nor hold spaces".into());
    }
    if task.line.trim().is_empty() {
        return Err(".line: must not be empty".into());
    }
    crate::params::check(&task.params)?;
    if let Some(path) = &task.repository
        && !known(path)
    {
        return Err(format!(".repository: unknown repository \"{path}\""));
    }
    let address = |template: &str, with_url: bool| {
        let starts = ["http://", "https://"]
            .iter()
            .chain(with_url.then_some(&"{url}"))
            .any(|start| template.starts_with(start));
        if !starts {
            return Err("the address must start with http:// or https://".to_owned());
        }
        Ok(())
    };
    let names = |template: &str, with_url: bool| {
        let extra: &[&str] = if with_url { &["url"] } else { &[] };
        crate::variables::check_also(template, extra)
    };
    match task.ready.as_deref() {
        Some(Ready::Line(text)) if text.trim().is_empty() => {
            return Err(".ready: the text must not be empty".into());
        }
        Some(Ready::Url(template)) => address(template, true)
            .and_then(|()| names(template, true))
            .map_err(|why| format!(".ready: {why}"))?,
        Some(Ready::Command(line)) if line.trim().is_empty() => {
            return Err(".ready: the command must not be empty".into());
        }
        // The address is known only once the run starts, after the gate judged the line: a line
        // that takes it would run what the gate never saw.
        Some(Ready::Command(line)) if crate::variables::check(line).is_err() => {
            return Err(match names(line, true) {
                Ok(()) => ".ready: the command cannot use {url}: the address is known only once \
                           the run starts, after the line was judged; to ask the address itself, \
                           use ready = { url = \"{url}/…\" }"
                    .into(),
                Err(why) => format!(".ready: {why}"),
            });
        }
        Some(Ready::Line(template) | Ready::Command(template)) => {
            names(template, true).map_err(|why| format!(".ready: {why}"))?;
        }
        None => {}
    }
    match (task.down.as_deref(), &task.ready) {
        (Some(_), None) => {
            return Err(
                ".down: only a task that says when it is ready can say when it is down".into(),
            );
        }
        (Some(Down { line }), Some(_)) if line.trim().is_empty() => {
            return Err(".down: the text must not be empty".into());
        }
        (Some(Down { line }), Some(_)) => {
            names(line, true).map_err(|why| format!(".down: {why}"))?;
        }
        (None, _) => {}
    }
    match task.url.as_deref() {
        Some(TaskUrl::Address(template)) => address(template, false)
            .and_then(|()| names(template, false))
            .map_err(|why| format!(".url: {why}"))?,
        Some(TaskUrl::Command { command }) if command.trim().is_empty() => {
            return Err(".url: the command must not be empty".into());
        }
        Some(TaskUrl::Command { command }) => {
            names(command, false).map_err(|why| format!(".url: {why}"))?;
        }
        None => {}
    }
    Ok(())
}

/// What is wrong with the tasks a task restarts, as `<.key>: <what>` to follow `tasks.<name>`:
/// each must be a served task of the project, `tasks`.
pub fn check_restarts(task: &Task, tasks: &BTreeMap<String, Task>) -> Result<(), String> {
    for name in task.restarts() {
        match tasks.get(name) {
            None => {
                return Err(format!(".then.restart: the project has no task \"{name}\""));
            }
            Some(named) if !named.serve => {
                return Err(format!(
                    ".then.restart: the task \"{name}\" is not a server (serve = true): only a \
                     run that keeps going is restarted"
                ));
            }
            Some(_) => {}
        }
    }
    Ok(())
}

/// What is wrong with a skill, as `<.key>: <what>` to follow `skills.<name>`.
pub fn check_skill(name: &str, skill: &Skill) -> Result<(), String> {
    if !valid_name(name) {
        return Err(
            ": the name must be 1 to 64 letters, digits, dots, dashes or underscores, starting \
             with a letter or a digit"
                .into(),
        );
    }
    let description = skill.description.trim();
    if description.is_empty() {
        return Err(".description: must not be empty".into());
    }
    if description.chars().any(char::is_control) {
        return Err(".description: must be one line".into());
    }
    match &skill.path {
        Some(path) => check_path(path),
        None => Ok(()),
    }
}

/// What is wrong with the path of a skill or of a command, as `.path: <what>`: a file or a folder
/// inside the project folder, not through a `.git`.
pub fn check_path(path: &str) -> Result<(), String> {
    if !valid_repository_path(path) {
        return Err(format!(
            ".path: must be a path inside the project folder like \"docs/react\", not \"{path}\""
        ));
    }
    if path.split('/').any(|part| part == ".git") {
        return Err(".path: must not go through a .git folder".into());
    }
    Ok(())
}

/// What a creation names each step of `setup` by: its label, or its derived name
/// ([`SetupStep::derived_name`]); a derived name another step's already took is numbered from
/// the second (`run make (2)`), so that each names one step.
pub fn setup_names(setup: &[SetupStep]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for step in setup {
        let name = match &step.label {
            Some(label) => label.clone(),
            None => {
                let derived = step.derived_name();
                let mut name = derived.clone();
                let mut again = 1;
                while names.contains(&name) {
                    again += 1;
                    name = format!("{derived} ({again})");
                }
                name
            }
        };
        names.push(name);
    }
    names
}

/// The steps of `setup` each named by one name: a label is no other step's name, labelled or
/// not.
pub fn check_setup_names(setup: &[SetupStep]) -> Result<(), String> {
    let names = setup_names(setup);
    for (index, step) in setup.iter().enumerate() {
        // Another label, or the name of a step without one, numbered or not.
        let taken = names
            .iter()
            .zip(setup)
            .enumerate()
            .any(|(other, (name, step))| {
                // Two labels alike are said at the second.
                other != index
                    && ((*name == names[index] && (other < index || step.label.is_none()))
                        || (step.label.is_none() && step.derived_name() == names[index]))
            });
        if step.label.is_some() && taken {
            return Err(format!(
                "setup[{index}].label: another step is named \"{}\": a creation names a step by \
                 its label or, without one, by its kind and target",
                names[index]
            ));
        }
    }
    Ok(())
}

/// One step of the setup, `key` being `setup[i]`.
pub fn check_step(
    key: &str,
    step: &SetupStep,
    known: &dyn Fn(&str) -> bool,
    tasks: &BTreeMap<String, Task>,
) -> Result<(), String> {
    let kinds = step.kinds();
    if kinds.len() != 1 {
        return Err(format!(
            "{key}: must hold exactly one of copy, link, root_entries, run, task"
        ));
    }
    if step
        .label
        .as_ref()
        .is_some_and(|label| label.trim().is_empty())
    {
        return Err(format!(
            "{key}.label: must say something, or be left out: the step is then named by its kind \
             and target"
        ));
    }
    if !step.params.is_empty() && !matches!(kinds[0], StepKind::Task(_)) {
        return Err(format!(
            "{key}.params: the values of a task's parameters, given with task only"
        ));
    }
    if let Some(path) = &step.repository {
        if step.for_each_repository {
            return Err(format!(
                "{key}.for_each_repository: cannot go with repository"
            ));
        }
        if !known(path) {
            return Err(format!("{key}.repository: unknown repository \"{path}\""));
        }
    }
    match step.time_limit {
        Some(_) if !matches!(kinds[0], StepKind::Run(_) | StepKind::Task(_)) => {
            return Err(format!("{key}.time_limit: goes only with run or task"));
        }
        Some(0) => return Err(format!("{key}.time_limit: must be at least 1 second")),
        _ => {}
    }
    let inside = |key: String, path: &str| {
        if path != "." && valid_repository_path(path) {
            Ok(())
        } else {
            Err(format!(
                "{key}: must be a path inside the repository like \".env\" or \"config/*.json\", \
                 not \"{path}\""
            ))
        }
    };
    match kinds[0] {
        StepKind::Copy(globs) => {
            if globs.is_empty() {
                return Err(format!("{key}.copy: must name at least one file"));
            }
            for (index, glob) in globs.iter().enumerate() {
                inside(format!("{key}.copy[{index}]"), glob)?;
                if glob.split('/').any(|part| part == ".git") {
                    return Err(format!(
                        "{key}.copy[{index}]: \"{glob}\" can only match in .git, which a copy \
                         never touches"
                    ));
                }
            }
        }
        StepKind::Link(path) => inside(format!("{key}.link"), path)?,
        StepKind::RootEntries => {
            if step.root_entries == Some(false) {
                return Err(format!("{key}.root_entries: must be true, or left out"));
            }
            if step.repository.is_some() || step.for_each_repository {
                return Err(format!(
                    "{key}.root_entries: links the project folder's entries, takes no repository"
                ));
            }
        }
        StepKind::Run(line) => {
            let refuse = |error: String| format!("{key}.run: {error}");
            for word in crate::command::split_line(line).map_err(refuse)? {
                crate::variables::check(&word).map_err(refuse)?;
            }
        }
        StepKind::Task(name) => {
            let Some(task) = tasks.get(name) else {
                return Err(format!("{key}.task: the project has no task \"{name}\""));
            };
            crate::params::arguments(name, &task.params, Some(&step.params)).map_err(|why| {
                format!(
                    "{key}.params: {}",
                    why.strip_prefix("refused: ").unwrap_or(&why)
                )
            })?;
        }
    }
    Ok(())
}

/// One step of the teardown, `key` being `teardown[i]`: a setup's `run` or `task` step, with
/// a label, and none of the kinds that undo nothing.
pub fn check_teardown_step(
    key: &str,
    step: &TeardownStep,
    known: &dyn Fn(&str) -> bool,
    tasks: &BTreeMap<String, Task>,
) -> Result<(), String> {
    for (name, there) in [
        ("copy", step.copy.is_some()),
        ("link", step.link.is_some()),
        ("root_entries", step.root_entries.is_some()),
    ] {
        if there {
            return Err(format!(
                "{key}.{name}: means nothing in a teardown, which runs a line or a task"
            ));
        }
    }
    if step.label.trim().is_empty() {
        return Err(format!(
            "{key}.label: required: the removal's confirmation shows it and a removal names the \
             step by it"
        ));
    }
    if step.run.is_some() == step.task.is_some() {
        return Err(format!("{key}: must hold exactly one of run, task"));
    }
    check_step(key, &step.as_setup(), known, tasks)
}

/// What stands for the file holding the message in a message check.
pub const MESSAGE: &str = "{message}";

/// What stands for the file holding the commit's message in a `commit-msg` commit check.
pub const MESSAGE_FILE: &str = "{message_file}";

/// Why `format` cannot be a branch format: it is empty, or not a regular expression, said with
/// the reason of the regex crate (`unclosed group`).
pub fn check_branch_format(format: &str) -> Result<(), String> {
    if format.trim().is_empty() {
        return Err("must not be empty".into());
    }
    regex::Regex::new(format).map(|_| ()).map_err(|error| {
        let why = error.to_string();
        // The crate draws the pattern over several lines, its reason on the last.
        let why = why.lines().last().unwrap_or_default();
        let why = why.strip_prefix("error: ").unwrap_or(why);
        format!("{format} is not a regular expression ({why})")
    })
}

/// Whether `branch` matches the branch `format`. A pattern that is no regular expression (checked
/// when the file was read) refuses nothing.
pub fn branch_matches(format: &str, branch: &str) -> bool {
    match regex::Regex::new(format) {
        Ok(pattern) => pattern.is_match(branch),
        Err(_) => true,
    }
}

/// Why a message check cannot be run, none when it can: one line split without a shell, naming
/// the file it checks.
pub fn check_message_check(line: &str) -> Result<(), String> {
    let words = crate::command::split_line(line)?;
    if !words.iter().any(|word| word.contains(MESSAGE)) {
        return Err(format!(
            "must name {MESSAGE}, the file that holds the message it checks"
        ));
    }
    Ok(())
}

/// Why a commit check cannot be run, none when it can: one line split without a shell; a
/// `commit-msg` check (`message`) names the file that holds the message, a `pre-commit` one has
/// none to name.
pub fn check_commit_check(line: &str, message: bool) -> Result<(), String> {
    let words = crate::command::split_line(line)?;
    let named = words.iter().any(|word| word.contains(MESSAGE_FILE));
    match (message, named) {
        (true, false) => Err(format!(
            "must name {MESSAGE_FILE}, the file that holds the commit's message"
        )),
        (false, true) => Err(format!(
            "names {MESSAGE_FILE}, which only a commit-msg check is given"
        )),
        _ => Ok(()),
    }
}

/// What each repository holds by itself: a path that is its own, a remote, a base rule.
fn check_repositories(repositories: &[Repository]) -> Result<(), String> {
    if repositories.is_empty() {
        return Err("repositories: must hold at least one repository".into());
    }
    for (index, repository) in repositories.iter().enumerate() {
        let key = format!("repositories[{index}]");
        if !valid_repository_path(&repository.path) {
            return Err(format!(
                "{key}.path: must be \".\" or a path inside the project like \"app\" or \
                 \"libs/core\", not \"{}\"",
                repository.path
            ));
        }
        if repositories[..index]
            .iter()
            .any(|r| r.path == repository.path)
        {
            return Err(format!(
                "{key}.path: \"{}\" is already a repository of the project",
                repository.path
            ));
        }
        if repository.remote.trim().is_empty() || repository.remote.contains(char::is_whitespace) {
            return Err(format!("{key}.remote: must be a remote's name"));
        }
        if repository.base.is_empty() {
            return Err(format!("{key}.base: must name at least one branch"));
        }
        if repository
            .base
            .iter()
            .any(|branch| branch.is_empty() || branch.contains(char::is_whitespace))
        {
            return Err(format!("{key}.base: must name branches without spaces"));
        }
        let checks = &repository.commit_checks;
        for (hook, lines, message) in [
            ("pre_commit", &checks.pre_commit, false),
            ("commit_msg", &checks.commit_msg, true),
        ] {
            for (at, line) in lines.iter().enumerate() {
                check_commit_check(line, message)
                    .map_err(|error| format!("{key}.commit_checks.{hook}[{at}]: {error}"))?;
            }
        }
    }
    Ok(())
}

fn valid_repository_path(path: &str) -> bool {
    path == "." || path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

/// The repositories in dependency order, as indexes: one comes after those it depends on, and of
/// those that are ready the first of the file comes first. The second list holds, in file order,
/// the ones that cannot be placed because they stand on a cycle or behind one: it is empty for
/// repositories that passed the checks.
fn dependency_order(repositories: &[Repository]) -> (Vec<usize>, Vec<usize>) {
    let position = |path: &String| repositories.iter().position(|r| r.path == *path);
    let mut placed = vec![false; repositories.len()];
    let mut order = Vec::with_capacity(repositories.len());
    while let Some(next) = (0..repositories.len()).find(|&index| {
        !placed[index]
            && repositories[index]
                .depends_on
                .iter()
                .filter_map(position)
                .all(|dependency| placed[dependency])
    }) {
        placed[next] = true;
        order.push(next);
    }
    let left = (0..repositories.len()).filter(|&i| !placed[i]).collect();
    (order, left)
}

/// A cycle among the repositories `dependency_order` could not place, with the index of the
/// repository that closes it: `a -> b -> a`.
fn cycle_among<'a>(repositories: &'a [Repository], left: &[usize]) -> (usize, Vec<&'a str>) {
    let position = |path: &String| repositories.iter().position(|r| r.path == *path);
    let mut trail = vec![left[0]];
    loop {
        let at = trail[trail.len() - 1];
        // A repository is left because one of its dependencies is, so there is always a next.
        let next = repositories[at]
            .depends_on
            .iter()
            .filter_map(position)
            .find(|dependency| left.contains(dependency))
            .expect("a repository that was not placed depends on one that was not");
        if let Some(from) = trail.iter().position(|&seen| seen == next) {
            let names = trail[from..]
                .iter()
                .chain([&next])
                .map(|&index| repositories[index].path.as_str())
                .collect();
            return (next, names);
        }
        trail.push(next);
    }
}

/// The sentence a person reads when `edited`, with the dependencies it is given, would close a
/// cycle among `repositories` (each with what it depends on, `edited` as the edit leaves it):
/// "api cannot depend on web: web already depends on api." The file's own words for the same
/// refusal are [`validate`]'s.
pub fn cycle_sentence(repositories: &[(String, Vec<String>)], edited: &str) -> Option<String> {
    let on = |path: &str| -> &[String] {
        repositories
            .iter()
            .find(|(name, _)| name == path)
            .map_or(&[], |(_, on)| &on[..])
    };
    on(edited).iter().find_map(|dependency| {
        // The shortest way back from the dependency to `edited`, found breadth first.
        let mut ways: Vec<Vec<&str>> = vec![vec![dependency]];
        let mut seen = vec![dependency.as_str()];
        let mut next = 0;
        while next < ways.len() {
            let way = ways[next].clone();
            next += 1;
            let last = way[way.len() - 1];
            if last == edited {
                let through = &way[1..way.len() - 1];
                let through = match through {
                    [] => String::new(),
                    [one] => format!(", through {one}"),
                    [first @ .., last] => format!(", through {} and {last}", first.join(", ")),
                };
                return Some(format!(
                    "{edited} cannot depend on {dependency}: {dependency} already depends on \
                     {edited}{through}."
                ));
            }
            for step in on(last) {
                if !seen.contains(&step.as_str()) {
                    seen.push(step);
                    let mut longer = way.clone();
                    longer.push(step);
                    ways.push(longer);
                }
            }
        }
        None
    })
}

/// What a name may be made of: it is a file name, a folder name and a word on the command line.
pub fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    name.len() <= 64
        && chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// Lowercase words joined by dashes: `My App_2` becomes `my-app-2`.
pub fn slug(text: &str) -> String {
    let mut slug = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_end_matches('-').to_owned()
}

/// The keys of a project's file that travel with a launch to another machine (`docs/remote.md`,
/// "What travels"): how its workspaces are prepared, its tasks and services, its checks, its
/// rules and title rule, its branch and commit conventions. Its folder, its workspaces' folder,
/// its caps, its provider, its forges, its tracker, its variables (whose values may be secrets)
/// and every other key are the machine's own.
pub const TRAVELLING: [&str; 12] = [
    "branch_prefix",
    "branch_format",
    "title_rule",
    "never",
    "tasks",
    "setup",
    "teardown",
    "message_checks",
    "pull_requests",
    "rules",
    "rules_added",
    "rules_alone",
];

/// The keys of a repository that travel with it, beside its path.
pub const TRAVELLING_REPOSITORY: [&str; 3] = ["base", "depends_on", "commit_checks"];

/// The settings of the project file `text` that travel: its keys of [`TRAVELLING`] as written,
/// and `repositories`, each repository's path with its keys of [`TRAVELLING_REPOSITORY`].
pub fn travelling(text: &str) -> Result<serde_json::Value, String> {
    let table: toml::Table = text
        .parse()
        .map_err(|error: toml::de::Error| error.message().to_owned())?;
    let json = |value: &toml::Value| serde_json::to_value(value).map_err(|e| e.to_string());
    let mut settings = serde_json::Map::new();
    for key in TRAVELLING {
        if let Some(value) = table.get(key) {
            settings.insert(key.to_owned(), json(value)?);
        }
    }
    let mut repositories = Vec::new();
    for repository in table
        .get("repositories")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(toml::Value::as_table)
    {
        let mut kept = serde_json::Map::new();
        for key in std::iter::once("path").chain(TRAVELLING_REPOSITORY) {
            if let Some(value) = repository.get(key) {
                kept.insert(key.to_owned(), json(value)?);
            }
        }
        repositories.push(serde_json::Value::Object(kept));
    }
    settings.insert("repositories".to_owned(), repositories.into());
    Ok(serde_json::Value::Object(settings))
}

/// The TOML of `settings` that came from another machine, for their keys to be laid in a
/// project's file: refused when it holds a key that does not travel.
pub fn travelled_toml(settings: &serde_json::Value) -> Result<String, String> {
    let Some(keys) = settings.as_object() else {
        return Err("the settings of a project are a table".to_owned());
    };
    for (key, value) in keys {
        if key == "repositories" {
            let repositories = value
                .as_array()
                .ok_or("the repositories of the settings are a list")?;
            for repository in repositories {
                let fields = repository
                    .as_object()
                    .ok_or("a repository of the settings is a table")?;
                if !fields.get("path").is_some_and(serde_json::Value::is_string) {
                    return Err("a repository of the settings names its path".to_owned());
                }
                if let Some(other) = fields
                    .keys()
                    .find(|key| *key != "path" && !TRAVELLING_REPOSITORY.contains(&key.as_str()))
                {
                    return Err(format!("repositories.{other} is no setting that travels"));
                }
            }
        } else if !TRAVELLING.contains(&key.as_str()) {
            return Err(format!("{key} is no setting that travels"));
        }
    }
    let table: toml::Table =
        serde_json::from_value(settings.clone()).map_err(|error| error.to_string())?;
    toml::to_string(&table).map_err(|error| error.to_string())
}

// The folders these name are absolute as a Unix system's are.
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    const DATA: &str = "/data/flottille";

    fn parse(text: &str) -> Result<Project, ConfigError> {
        Project::parse("app", text, Path::new(DATA))
    }

    fn parse_as(name: &str, text: &str) -> Result<Project, ConfigError> {
        Project::parse(name, text, Path::new(DATA))
    }

    /// The message of the refusal of `text`, with its file.
    fn refusal(text: &str) -> String {
        parse(text).unwrap_err().to_string()
    }

    const MINIMAL: &str = r#"
        folder = "/work/app"
        [[repositories]]
        path = "."
    "#;

    #[test]
    fn only_the_settings_that_travel_leave_and_come_in() {
        let text = r#"
            folder = "/work/app"
            workspaces_root = "/work/trees"
            max_children = 3
            provider = "claude"
            branch_format = "^feat/"
            rules = "Small commits."
            message_checks = ["check {message}"]
            [variables]
            TOKEN = "kept-here"
            [tasks.test]
            line = "cargo test"
            check = true
            [[setup]]
            run = "make deps"
            [[repositories]]
            path = "."
            remote = "upstream"
            base = ["dev"]
            [repositories.forge]
            kind = "github"
        "#;

        let settings = travelling(text).unwrap();

        for own in [
            "folder",
            "workspaces_root",
            "max_children",
            "provider",
            "variables",
        ] {
            assert!(settings.get(own).is_none(), "{own}: {settings}");
        }
        assert_eq!(settings["branch_format"], "^feat/");
        assert_eq!(settings["tasks"]["test"]["line"], "cargo test");
        assert_eq!(settings["setup"][0]["run"], "make deps");
        assert_eq!(
            settings["repositories"],
            serde_json::json!([{"path": ".", "base": ["dev"]}])
        );
        let toml = travelled_toml(&settings).unwrap();
        assert!(toml.contains("cargo test"), "{toml}");

        // A key that is the machine's own is refused when it comes.
        let mut sent = settings.clone();
        sent["folder"] = "/etc".into();
        assert!(
            travelled_toml(&sent)
                .unwrap_err()
                .contains("folder is no setting that travels")
        );
        // Nor do the variables, whose values may be secrets.
        let mut sent = settings.clone();
        sent["variables"] = serde_json::json!({"TOKEN": "x"});
        assert!(
            travelled_toml(&sent)
                .unwrap_err()
                .contains("variables is no setting that travels")
        );
        let mut sent = settings;
        sent["repositories"][0]["remote"] = "evil".into();
        assert!(
            travelled_toml(&sent)
                .unwrap_err()
                .contains("repositories.remote")
        );
    }

    #[test]
    fn a_repository_deletes_its_branch_on_merge_only_when_its_file_says_so() {
        assert!(!parse(MINIMAL).unwrap().repositories[0].delete_branch_on_merge);
        let text = format!("{MINIMAL}\n        delete_branch_on_merge = true\n");
        assert!(parse(&text).unwrap().repositories[0].delete_branch_on_merge);
    }

    #[test]
    fn a_minimal_configuration_gets_the_defaults() {
        let project = parse(MINIMAL).unwrap();

        assert_eq!(project.name, "app");
        assert_eq!(project.folder, Path::new("/work/app"));
        assert_eq!(project.branch_prefix, "app");
        assert_eq!(
            project.workspaces_root,
            Path::new("/data/flottille/workspaces/app")
        );
        assert_eq!(project.default_repositories, RepositorySet::All);
        assert_eq!(project.max_children, 12);
        assert!(project.never.is_empty());
        let repository = &project.repositories[0];
        assert_eq!(repository.remote, "origin");
        assert_eq!(repository.base, ["main"]);
        assert!(repository.depends_on.is_empty());
    }

    #[test]
    fn a_project_may_set_the_provider_and_the_model_of_its_agents() {
        let project = parse(&format!(
            "provider = \"opencode\"\nmodel = \"m\"\n{MINIMAL}"
        ))
        .unwrap();
        assert_eq!(project.provider.as_deref(), Some("opencode"));
        assert_eq!(project.model.as_deref(), Some("m"));
        assert_eq!(parse(MINIMAL).unwrap().provider, None);
        assert_eq!(
            refusal(&format!("provider = \"gemini\"\n{MINIMAL}")),
            "projects/app.toml: provider: unknown provider \"gemini\": the providers are claude, \
             opencode, codex"
        );
    }

    #[test]
    fn the_migration_s_old_keys_are_read_said_and_never_followed() {
        let project = parse(&format!(
            "{MINIMAL}\n[agent_actions]\nprocedures = \"allow\"\n\
             [commands.ls]\nline = \"ls\"\nadded_by = \"approval\"\n\
             [procedures.p]\ndescription = \"d\"\ninstructions = \"i\"\nchildren = false\n\
             [procedures.p.grants]\npush = \"allow\"\n"
        ))
        .unwrap();
        assert_eq!(
            project.obsolete,
            [
                OBSOLETE_AGENT_ACTIONS.to_owned(),
                format!("commands.p.grants, children: {OBSOLETE_GRANTS}")
            ]
        );
        // A line the user once allowed always stays a plain task.
        assert_eq!(project.tasks["ls"].line, "ls");
        let written = project.to_toml().unwrap();
        assert!(
            !written.contains("added_by")
                && !written.contains("[procedures.p.grants]")
                && !written.contains("children = false"),
            "{written}"
        );
    }

    #[test]
    fn the_branch_prefix_defaults_to_a_slug_of_the_name() {
        let project = Project::parse("My_App.2", MINIMAL, Path::new(DATA)).unwrap();

        assert_eq!(project.branch_prefix, "my-app-2");
    }

    #[test]
    fn an_empty_branch_prefix_is_accepted_and_kept_in_the_file() {
        let project = parse(&format!("branch_prefix = \"\"\n{MINIMAL}")).unwrap();

        assert_eq!(project.branch_prefix, "");
        assert_eq!(project.default_branch("login"), "login");
        assert!(project.to_toml().unwrap().contains("branch_prefix = \"\""));
    }

    #[test]
    fn the_branch_format_is_read_and_a_branch_outside_it_refused() {
        let project = parse(&format!(
            "branch_format = '^(feat|fix)/[A-Z]+-[0-9]+-[a-z0-9-]+$'\n{MINIMAL}"
        ))
        .unwrap();
        assert_eq!(project.branch_refusal("feat/ABC-8-pickup-dashboard"), None);
        assert_eq!(
            project.branch_refusal("feature/abc-8").as_deref(),
            Some(
                "the branch feature/abc-8 does not match the project's branch format \
                 ^(feat|fix)/[A-Z]+-[0-9]+-[a-z0-9-]+$"
            )
        );
        assert!(project.to_toml().unwrap().contains("branch_format = "));
        assert_eq!(parse(MINIMAL).unwrap().branch_refusal("anything"), None);
        for (format, why) in [
            (
                "^(feat",
                "branch_format: ^(feat is not a regular expression (unclosed group)",
            ),
            (" ", "branch_format: must not be empty"),
        ] {
            let refused = refusal(&format!("branch_format = '{format}'\n{MINIMAL}"));
            assert!(refused.contains(why), "{refused}");
        }
    }

    #[test]
    fn a_title_rule_written_by_hand_keeps_the_limits() {
        let project = parse(&format!("title_rule = \" Say the screen \"\n{MINIMAL}")).unwrap();
        assert_eq!(project.title_rule.as_deref(), Some("Say the screen"));
        assert_eq!(
            parse(&format!("title_rule = \"\"\n{MINIMAL}"))
                .unwrap()
                .title_rule,
            None
        );
        let lines = refusal(&format!("title_rule = \"Ticket\\nthen\"\n{MINIMAL}"));
        assert!(
            lines.contains("title_rule: a title rule is one line"),
            "{lines}"
        );
        let long = refusal(&format!("title_rule = \"{}\"\n{MINIMAL}", "x".repeat(501)));
        assert!(
            long.contains("title_rule: a title rule is at most 500 characters"),
            "{long}"
        );
    }

    #[test]
    fn the_pull_request_template_is_read_and_an_empty_one_refused() {
        let project = parse(&format!(
            "{MINIMAL}\n[pull_requests]\ntemplate = \"## Why\\n\"\n"
        ))
        .unwrap();
        assert_eq!(project.pull_requests.template.as_deref(), Some("## Why\n"));
        assert!(!project.pull_requests.is_empty());
        let refused = refusal(&format!("{MINIMAL}\n[pull_requests]\ntemplate = \" \"\n"));
        assert!(
            refused.contains("pull_requests.template: must not be empty"),
            "{refused}"
        );
    }

    #[test]
    fn a_branch_prefix_with_a_space_is_still_refused() {
        let error = parse(&format!("branch_prefix = \"my app\"\n{MINIMAL}")).unwrap_err();

        assert!(
            error
                .to_string()
                .contains("branch_prefix: must not hold spaces"),
            "{error}"
        );
    }

    #[test]
    fn a_task_says_when_it_is_ready_and_where_it_answers() {
        let project = parse(&format!(
            r#"{MINIMAL}
            [tasks.web]
            line = "npm run dev"
            serve = true
            ready = {{ line = "ready in" }}
            url = "https://{{workspace}}.app.localhost"
            [tasks.api]
            line = "npm run api"
            ready = {{ url = "{{url}}/health" }}
            url = {{ command = "portless get api" }}
            [tasks.db]
            line = "db start"
            ready = {{ command = "db ping --host {{workspace}}" }}
            "#
        ))
        .unwrap();

        let web = &project.tasks["web"];
        assert_eq!(web.ready.as_deref(), Some(&Ready::Line("ready in".into())));
        assert_eq!(
            web.url.as_deref(),
            Some(&TaskUrl::Address(
                "https://{workspace}.app.localhost".into()
            ))
        );
        let api = &project.tasks["api"];
        assert_eq!(
            api.ready.as_deref(),
            Some(&Ready::Url("{url}/health".into()))
        );
        assert_eq!(
            api.url.as_deref(),
            Some(&TaskUrl::Command {
                command: "portless get api".into()
            })
        );
        let db = &project.tasks["db"];
        assert_eq!(
            db.ready.as_deref(),
            Some(&Ready::Command("db ping --host {workspace}".into()))
        );
        assert_eq!(db.url, None);
        assert_eq!(project.tasks["web"].clone(), *web);
    }

    #[test]
    fn a_task_says_when_a_ready_run_is_down() {
        let project = parse(&format!(
            r#"{MINIMAL}
            [tasks.web]
            line = "npm run dev"
            serve = true
            ready = {{ line = "Listening on" }}
            down = {{ line = "Waiting for file changes before restarting" }}
            "#
        ))
        .unwrap();

        assert_eq!(
            project.tasks["web"].down.as_deref(),
            Some(&Down {
                line: "Waiting for file changes before restarting".into()
            })
        );
    }

    #[test]
    fn a_task_s_down_is_refused_when_it_cannot_be_used() {
        for (task, says) in [
            (
                r#"down = { line = "crashed" }"#,
                "tasks.web.down: only a task that says when it is ready can say when it is down",
            ),
            (
                "ready = { line = \"up\" }\ndown = { line = \" \" }",
                "tasks.web.down: the text must not be empty",
            ),
            (
                "ready = { line = \"up\" }\ndown = { line = \"{nope}\" }",
                "{nope}",
            ),
            (
                "ready = { line = \"up\" }\ndown = { url = \"http://x\" }",
                "tasks.web.down",
            ),
        ] {
            let text = format!(
                "{MINIMAL}
[tasks.web]
line = \"serve\"
{task}
"
            );
            let refusal = refusal(&text);
            assert!(refusal.contains(says), "{task}: {refusal}");
        }
    }

    #[test]
    fn a_task_s_then_restart_is_read() {
        let project = parse(&format!(
            "{MINIMAL}
[tasks.\"api:dev\"]
line = \"pnpm dev\"
serve = true

[tasks.db-own]
line = \"tools/db own\"
then = {{ restart = [\"api:dev\"] }}
"
        ))
        .unwrap();
        assert_eq!(project.tasks["db-own"].restarts(), ["api:dev"]);
        assert!(project.tasks["api:dev"].restarts().is_empty());
    }

    #[test]
    fn a_restart_naming_an_unknown_or_unserved_task_is_refused_naming_it() {
        for (restart, says) in [
            (
                "\"api:prod\"",
                "tasks.db-own.then.restart: the project has no task \"api:prod\"",
            ),
            (
                "\"seed\"",
                "tasks.db-own.then.restart: the task \"seed\" is not a server",
            ),
        ] {
            let text = format!(
                "{MINIMAL}
[tasks.\"api:dev\"]
line = \"pnpm dev\"
serve = true

[tasks.seed]
line = \"tools/db seed\"

[tasks.db-own]
line = \"tools/db own\"
then = {{ restart = [\"api:dev\", {restart}] }}
"
            );
            let refusal = refusal(&text);
            assert!(refusal.contains(says), "{restart}: {refusal}");
        }
    }

    #[test]
    fn a_task_s_ready_and_url_are_refused_when_they_cannot_be_used() {
        for (task, says) in [
            (
                r#"ready = { line = "" }"#,
                "tasks.web.ready: the text must not be empty",
            ),
            (
                r#"ready = { line = "a", url = "http://x" }"#,
                "tasks.web.ready",
            ),
            (
                r#"ready = { url = "ftp://x" }"#,
                "tasks.web.ready: the address must start with http:// or https://",
            ),
            (r#"ready = { url = "http://{nope}" }"#, "{nope}"),
            (
                r#"url = "http://{url}/x""#,
                "tasks.web.url: “{url}” is not a name Flottille fills",
            ),
            (
                r#"url = "localhost:3000""#,
                "tasks.web.url: the address must start with http:// or https://",
            ),
            (
                r#"url = { command = "  " }"#,
                "tasks.web.url: the command must not be empty",
            ),
            (
                r#"ready = { command = "cp {url} {workspace}/k" }"#,
                "tasks.web.ready: the command cannot use {url}",
            ),
        ] {
            let text = format!(
                "{MINIMAL}
[tasks.web]
line = \"serve\"
{task}
"
            );
            let refusal = refusal(&text);
            assert!(refusal.contains(says), "{task}: {refusal}");
        }
    }

    #[test]
    fn the_multi_repository_case_is_described_without_any_script() {
        let text = include_str!("../tests/fixtures/multi-repo-case.toml");

        let project = parse(text).unwrap();

        let paths: Vec<_> = project.repositories.iter().map(|r| &r.path[..]).collect();
        assert_eq!(
            paths,
            [
                ".",
                "app-web",
                "app-api",
                "lib-core",
                "lib-app",
                "lib-api",
                "e2e-tests"
            ]
        );
        assert_eq!(project.repositories[1].base, ["develop", "main"]);
        assert_eq!(project.repositories[1].depends_on, ["lib-app", "lib-core"]);
        assert_eq!(project.variables["COMPOSE_PROJECT_NAME"], "app-{workspace}");
        assert!(project.tasks["api:dev"].serve);
        assert!(project.tasks["test"].check && project.tasks["test"].read_only);
        assert!(project.tasks["generate-data"].ask_before_running);
        assert_eq!(project.never[0], ["git", "push"]);
        let kinds: Vec<_> = project.setup.iter().map(SetupStep::kind).collect();
        assert_eq!(
            kinds,
            [
                StepKind::Copy(&[".env".into(), ".env.*".into()]),
                StepKind::RootEntries,
                StepKind::Run("npm install"),
            ]
        );
        assert!(project.setup[2].for_each_repository);
    }

    #[test]
    fn a_new_project_is_one_that_reads_back_the_same() {
        let project = Project::new(
            "Shop_2",
            "/work/shop".into(),
            vec![".".into(), "web".into()],
            Path::new(DATA),
        );

        assert_eq!(project.branch_prefix, "shop-2");
        assert_eq!(project.max_children, 12);
        assert_eq!(
            parse_as("Shop_2", &project.to_toml().unwrap()).unwrap(),
            project
        );
    }

    #[test]
    fn a_workspace_can_take_a_chosen_set_of_repositories() {
        let text = r#"
            folder = "/work/app"
            default_repositories = ["a", "b"]
            [[repositories]]
            path = "a"
            [[repositories]]
            path = "b"
        "#;

        let project = parse(text).unwrap();

        assert_eq!(
            project.default_repositories,
            RepositorySet::Only(vec!["a".into(), "b".into()])
        );
    }

    #[test]
    fn a_project_written_then_read_is_the_same() {
        let text = include_str!("../tests/fixtures/multi-repo-case.toml");
        let project = parse(text).unwrap();

        let again = parse(&project.to_toml().unwrap()).unwrap();

        assert_eq!(again, project);
    }

    #[test]
    fn a_dependency_on_an_unknown_repository_is_refused_with_the_key() {
        let text = r#"
            folder = "/work/app"
            [[repositories]]
            path = "a"
            [[repositories]]
            path = "b"
            [[repositories]]
            path = "c"
            depends_on = ["x"]
        "#;

        assert_eq!(
            refusal(text),
            r#"projects/app.toml: repositories[2].depends_on: unknown repository "x""#
        );
    }

    #[test]
    fn an_empty_base_rule_is_refused_with_the_key() {
        let text = r#"
            folder = "/work/app"
            [[repositories]]
            path = "a"
            base = []
        "#;

        assert_eq!(
            refusal(text),
            "projects/app.toml: repositories[0].base: must name at least one branch"
        );
    }

    #[test]
    fn a_children_cap_of_13_is_refused_with_the_key_and_one_of_12_is_allowed() {
        let text = r#"
            folder = "/work/app"
            max_children = 13
            [[repositories]]
            path = "."
        "#;

        assert_eq!(
            refusal(text),
            "projects/app.toml: max_children: must be between 1 and 12, not 13"
        );
        assert!(refusal(&text.replace("13", "0")).contains("max_children"));
        assert!(parse(&text.replace("13", "12")).is_ok());
    }

    fn graph(edges: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
        edges
            .iter()
            .map(|(path, on)| {
                (
                    (*path).to_owned(),
                    on.iter().map(|d| (*d).to_owned()).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn a_cycle_between_two_repositories_is_said_as_a_sentence() {
        let repositories = graph(&[("api", &["web"]), ("web", &["api"]), ("lib", &[])]);

        assert_eq!(
            cycle_sentence(&repositories, "api").as_deref(),
            Some("api cannot depend on web: web already depends on api.")
        );
    }

    #[test]
    fn a_longer_cycle_names_the_repositories_it_goes_through() {
        let one = graph(&[("web", &["api"]), ("api", &["lib"]), ("lib", &["web"])]);
        let two = graph(&[
            ("web", &["api"]),
            ("api", &["db"]),
            ("db", &["lib"]),
            ("lib", &["web"]),
        ]);

        assert_eq!(
            cycle_sentence(&one, "lib").as_deref(),
            Some("lib cannot depend on web: web already depends on lib, through api.")
        );
        assert_eq!(
            cycle_sentence(&two, "lib").as_deref(),
            Some("lib cannot depend on web: web already depends on lib, through api and db.")
        );
    }

    #[test]
    fn a_dependency_that_closes_no_cycle_has_no_sentence() {
        let repositories = graph(&[("api", &["lib"]), ("web", &["api"]), ("lib", &[])]);

        assert_eq!(cycle_sentence(&repositories, "api"), None);
        assert_eq!(cycle_sentence(&repositories, "unknown"), None);
    }

    #[test]
    fn the_sentence_names_the_dependency_that_closes_the_cycle_not_the_first_one() {
        let repositories = graph(&[("api", &["lib", "web"]), ("web", &["api"]), ("lib", &[])]);

        assert_eq!(
            cycle_sentence(&repositories, "api").as_deref(),
            Some("api cannot depend on web: web already depends on api.")
        );
    }

    #[test]
    fn a_dependency_cycle_is_refused_with_the_key() {
        let text = r#"
            folder = "/work/app"
            [[repositories]]
            path = "a"
            depends_on = ["b"]
            [[repositories]]
            path = "b"
            depends_on = ["a"]
        "#;

        let message = refusal(text);

        assert!(
            message.starts_with("projects/app.toml: repositories[0].depends_on: cycle"),
            "{message}"
        );
    }

    #[test]
    fn repositories_come_in_dependency_order_leaves_first_ties_in_file_order() {
        let text = include_str!("../tests/fixtures/multi-repo-case.toml");
        let project = parse(text).unwrap();

        let order: Vec<_> = project
            .in_dependency_order()
            .into_iter()
            .map(|r| &r.path[..])
            .collect();

        // Each step takes the first repository of the file whose dependencies are all placed.
        assert_eq!(
            order,
            [
                ".",
                "lib-core",
                "lib-app",
                "app-web",
                "lib-api",
                "app-api",
                "e2e-tests"
            ]
        );
    }

    #[test]
    fn the_repositories_of_a_workspace_come_in_dependency_levels_for_a_merge() {
        let project = parse(include_str!("../tests/fixtures/multi-repo-case.toml")).unwrap();
        let all: Vec<String> = project
            .repositories
            .iter()
            .map(|r| r.path.clone())
            .collect();

        assert_eq!(
            project.dependency_levels(&all),
            [
                vec![".", "lib-core", "e2e-tests"],
                vec!["lib-app", "lib-api"],
                vec!["app-web", "app-api"],
            ]
        );
        // A dependency the workspace does not take orders nothing.
        let some = ["app-api".to_owned(), "lib-api".to_owned()];
        assert_eq!(
            project.dependency_levels(&some),
            [vec!["lib-api"], vec!["app-api"]]
        );
        assert_eq!(
            project.dependency_levels(&["app-api".to_owned()]),
            [vec!["app-api"]]
        );
    }

    #[test]
    fn the_pull_requests_title_and_reviewers_are_read_and_checked() {
        let project = parse(&format!(
            "{MINIMAL}\n[pull_requests]\ntitle = \"type(TICKET): subject\"\n\
             reviewers = [\"alice\", \"bob\"]\n"
        ))
        .unwrap();
        assert_eq!(
            project.pull_requests.title.as_deref(),
            Some("type(TICKET): subject")
        );
        assert_eq!(project.pull_requests.reviewers, ["alice", "bob"]);
        assert!(parse(MINIMAL).unwrap().pull_requests.is_empty());

        for (body, said) in [
            ("title = \" \"", "pull_requests.title: must not be empty"),
            (
                "reviewers = [\"a,b\"]",
                "pull_requests.reviewers[0]: must be one name",
            ),
            (
                "reviewers = [\"ok\", \"--admin\"]",
                "pull_requests.reviewers[1]",
            ),
            ("labels = []", "pull_requests"),
        ] {
            let refused = refusal(&format!("{MINIMAL}\n[pull_requests]\n{body}\n"));
            assert!(refused.contains(said), "{body}: {refused}");
        }
    }

    #[test]
    fn the_message_checks_are_read_and_checked() {
        let project = parse(&format!(
            "message_checks = [\"pnpm commitlint --edit {{message}}\"]\n{MINIMAL}"
        ))
        .unwrap();
        assert_eq!(project.message_checks, ["pnpm commitlint --edit {message}"]);
        assert!(parse(MINIMAL).unwrap().message_checks.is_empty());

        for (checks, said) in [
            ("[\" \"]", "message_checks[0]: the line is empty"),
            (
                "[\"commitlint --edit msg\"]",
                "message_checks[0]: must name {message}",
            ),
            (
                "[\"lint {message}\", \"lint {message} | tee x\"]",
                "message_checks[1]: ",
            ),
        ] {
            let refused = refusal(&format!("message_checks = {checks}\n{MINIMAL}"));
            assert!(refused.contains(said), "{checks}: {refused}");
        }
    }

    #[test]
    fn a_repository_s_commit_checks_are_read_and_checked() {
        let text = format!(
            "{MINIMAL}\n        commit_checks = {{ pre_commit = [\"lint-staged\"], commit_msg = \
             [\"commitlint --edit {{message_file}}\"] }}\n"
        );
        let checks = parse(&text).unwrap().repositories[0].commit_checks.clone();
        assert_eq!(checks.pre_commit, ["lint-staged"]);
        assert_eq!(checks.commit_msg, ["commitlint --edit {message_file}"]);
        assert!(
            parse(MINIMAL).unwrap().repositories[0]
                .commit_checks
                .is_empty()
        );

        for (checks, said) in [
            (
                "{ pre_commit = [\"lint && test\"] }",
                "repositories[0].commit_checks.pre_commit[0]: ",
            ),
            (
                "{ commit_msg = [\"commitlint --edit msg\"] }",
                "repositories[0].commit_checks.commit_msg[0]: must name {message_file}",
            ),
            (
                "{ pre_commit = [\"lint {message_file}\"] }",
                "repositories[0].commit_checks.pre_commit[0]: names {message_file}",
            ),
            ("{ pre_push = [\"x\"] }", "pre_push"),
        ] {
            let refused = refusal(&format!("{MINIMAL}\n        commit_checks = {checks}\n"));
            assert!(refused.contains(said), "{checks}: {refused}");
        }
    }

    #[test]
    fn a_consumer_written_before_its_library_still_comes_after_it() {
        let text = r#"
            folder = "/work/app"
            [[repositories]]
            path = "consumer"
            depends_on = ["library"]
            [[repositories]]
            path = "library"
            [[repositories]]
            path = "other"
        "#;

        let order: Vec<_> = parse(text)
            .unwrap()
            .in_dependency_order()
            .into_iter()
            .map(|r| r.path.clone())
            .collect();

        assert_eq!(order, ["library", "consumer", "other"]);
    }

    #[test]
    fn a_longer_cycle_is_reported_once_from_the_repository_that_closes_it() {
        let text = r#"
            folder = "/work/app"
            [[repositories]]
            path = "x"
            depends_on = ["a"]
            [[repositories]]
            path = "a"
            depends_on = ["b"]
            [[repositories]]
            path = "b"
            depends_on = ["c"]
            [[repositories]]
            path = "c"
            depends_on = ["a"]
        "#;

        assert_eq!(
            refusal(text),
            "projects/app.toml: repositories[1].depends_on: cycle a -> b -> c -> a"
        );
    }

    #[test]
    fn a_repository_cannot_depend_on_itself() {
        let text = r#"
            folder = "/work/app"
            [[repositories]]
            path = "a"
            depends_on = ["a"]
        "#;

        assert!(refusal(text).contains("repositories[0].depends_on"));
    }

    #[test]
    fn a_project_needs_a_repository() {
        assert_eq!(
            refusal(r#"folder = "/work/app""#),
            "projects/app.toml: missing field `repositories`"
        );
        assert_eq!(
            refusal("folder = \"/work/app\"\nrepositories = []"),
            "projects/app.toml: repositories: must hold at least one repository"
        );
    }

    #[test]
    fn repository_paths_are_relative_and_unique() {
        for path in ["/abs", "../out", "./a", "a/", "a//b", ""] {
            let text = format!("folder = \"/work/app\"\n[[repositories]]\npath = {path:?}\n");
            let message = refusal(&text);
            assert!(
                message.starts_with("projects/app.toml: repositories[0].path"),
                "{path}: {message}"
            );
        }
        let twice = "folder = \"/work/app\"\n[[repositories]]\npath = \"a\"\n[[repositories]]\npath = \"a\"\n";
        assert_eq!(
            refusal(twice),
            r#"projects/app.toml: repositories[1].path: "a" is already a repository of the project"#
        );
    }

    #[test]
    fn the_folder_and_the_workspaces_root_are_absolute() {
        let relative = MINIMAL.replace("/work/app", "work/app");
        assert!(refusal(&relative).starts_with("projects/app.toml: folder: must be absolute"));
        let root = format!("workspaces_root = \"rel\"\n{MINIMAL}");
        assert!(refusal(&root).starts_with("projects/app.toml: workspaces_root: must be absolute"));
    }

    fn parse_following(place: &Place, text: &str) -> Result<Project, ConfigError> {
        Project::parse_in(
            "app",
            text,
            &Places {
                config: None,
                data: Path::new(DATA),
                home: Some(Path::new("/home/someone")),
                default: place,
                services: None,
            },
        )
    }

    #[test]
    fn a_project_that_names_no_folder_follows_the_default() {
        let beside = parse_following(&Place::Beside, MINIMAL).unwrap();
        assert_eq!(beside.workspaces_root, Path::new("/work/app-work"));
        assert_eq!(beside.workspaces_root_own, None);
        let own = parse_following(&Place::Own("~/Worktrees/<project>".into()), MINIMAL).unwrap();
        assert_eq!(
            own.workspaces_root,
            Path::new("/home/someone/Worktrees/app")
        );
        assert_eq!(own.workspaces_root_own, None);
    }

    #[test]
    fn a_project_s_own_folder_wins_over_the_default() {
        let text = format!("workspaces_root = \"~/wt/<project>\"\n{MINIMAL}");
        for place in [Place::Data, Place::Beside, Place::Own("/elsewhere".into())] {
            let project = parse_following(&place, &text).unwrap();
            assert_eq!(project.workspaces_root, Path::new("/home/someone/wt/app"));
            // The file keeps what was typed.
            assert_eq!(
                project.workspaces_root_own.as_deref(),
                Some("~/wt/<project>")
            );
            let written = project.to_toml().unwrap();
            assert!(
                written.contains("workspaces_root = \"~/wt/<project>\""),
                "{written}"
            );
            assert!(!written.contains("workspaces_root_own"), "{written}");
            assert_eq!(parse_following(&place, &written).unwrap(), project);
        }
    }

    #[test]
    fn a_project_s_file_is_written_without_a_root_unless_it_has_its_own() {
        let project = Project::new("app", "/work/app".into(), vec![".".into()], Path::new(DATA));
        let written = project.to_toml().unwrap();
        assert!(!written.contains("workspaces_root"), "{written}");
        // Then the default of the day decides, and the file does not pin the data folder.
        assert_eq!(
            parse_following(&Place::Beside, &written)
                .unwrap()
                .workspaces_root,
            Path::new("/work/app-work")
        );
        // The keys keep their order: the scalars the user reads first come first.
        assert!(written.find("folder").unwrap() < written.find("[[repositories]]").unwrap());
    }

    #[test]
    fn a_relative_own_folder_is_refused_naming_the_key_in_the_file() {
        let place = Place::Own("rel/<project>".into());
        assert_eq!(
            parse_following(&place, MINIMAL).unwrap_err().message,
            "workspaces_root: must be absolute, not \"rel/<project>\""
        );
    }

    #[test]
    fn a_default_set_names_repositories_of_the_project() {
        let text = format!("default_repositories = [\"nope\"]\n{MINIMAL}");
        assert_eq!(
            refusal(&text),
            r#"projects/app.toml: default_repositories: unknown repository "nope""#
        );
        let empty = format!("default_repositories = []\n{MINIMAL}");
        assert!(refusal(&empty).starts_with("projects/app.toml: default_repositories"));
        let word = format!("default_repositories = \"some\"\n{MINIMAL}");
        assert!(refusal(&word).contains("default_repositories"));
    }

    #[test]
    fn a_command_names_its_repository_and_has_a_line() {
        let unknown = format!("{MINIMAL}\n[tasks.build]\nline = \"make\"\nrepository = \"nope\"\n");
        assert_eq!(
            refusal(&unknown),
            r#"projects/app.toml: tasks.build.repository: unknown repository "nope""#
        );
        let blank = format!("{MINIMAL}\n[tasks.build]\nline = \"  \"\n");
        assert_eq!(
            refusal(&blank),
            "projects/app.toml: tasks.build.line: must not be empty"
        );
        let spaced = format!("{MINIMAL}\n[tasks.\"a b\"]\nline = \"make\"\n");
        assert!(refusal(&spaced).contains("tasks.a b"));
    }

    #[test]
    fn a_variable_is_named_like_an_environment_variable() {
        let text = format!("{MINIMAL}\n[variables]\n\"2X\" = \"v\"\n");
        assert!(refusal(&text).starts_with("projects/app.toml: variables.2X: must be a name"));
    }

    const TWO: &str = r#"
        folder = "/work/app"
        [[repositories]]
        path = "."
        [[repositories]]
        path = "api"
        [tasks.install]
        line = "npm install"
        repository = "api"
    "#;

    #[test]
    fn a_setup_is_read_in_order_with_each_kind_of_step() {
        let text = format!(
            r#"{TWO}
            [[setup]]
            copy = [".env", ".env.*"]
            for_each_repository = true
            [[setup]]
            link = "notes"
            [[setup]]
            root_entries = true
            [[setup]]
            run = "npm run build --prefix {{workspace.path}}/{{repository}}"
            for_each_repository = true
            [[setup]]
            task = "install"
            "#
        );

        let project = parse(&text).unwrap();

        let kinds: Vec<_> = project.setup.iter().map(SetupStep::kind).collect();
        assert_eq!(
            kinds,
            [
                StepKind::Copy(&[".env".into(), ".env.*".into()]),
                StepKind::Link("notes"),
                StepKind::RootEntries,
                StepKind::Run("npm run build --prefix {workspace.path}/{repository}"),
                StepKind::Task("install"),
            ]
        );
        assert!(project.setup[0].for_each_repository);
        assert_eq!(parse(&project.to_toml().unwrap()).unwrap(), project);
    }

    #[test]
    fn a_teardown_is_read_in_order_with_its_labels_defaults_and_failures() {
        let text = format!(
            r#"{TWO}
            [[teardown]]
            label = "Drop the database"
            run = "tools/db own --drop"
            [[teardown]]
            label = "Free the port"
            task = "install"
            checked = false
            on_failure = "block"
            time_limit = 20
            [[teardown]]
            label = "Each"
            run = "make clean"
            for_each_repository = true
            "#
        );

        let project = parse(&text).unwrap();

        let first = &project.teardown[0];
        assert_eq!(first.label, "Drop the database");
        assert!(first.checked, "checked when left out");
        assert_eq!(first.on_failure, OnFailure::Warn, "warn when left out");
        assert_eq!(first.kind(), StepKind::Run("tools/db own --drop"));
        let second = &project.teardown[1];
        assert!(!second.checked);
        assert_eq!(second.on_failure, OnFailure::Block);
        assert_eq!(second.kind(), StepKind::Task("install"));
        assert_eq!(second.time_limit, Some(20));
        assert!(project.teardown[2].for_each_repository);
    }

    #[test]
    fn a_teardown_step_needs_a_label_and_one_line_or_task() {
        let refused = |step: &str| {
            parse(&format!("{TWO}\n[[teardown]]\n{step}\n"))
                .unwrap_err()
                .to_string()
        };
        assert_eq!(
            refused("run = \"make\""),
            "projects/app.toml: teardown[0].label: required: the removal's confirmation shows \
             it and a removal names the step by it"
        );
        assert_eq!(
            refused("label = \"x\"\nrun = \"make\"\ntask = \"install\""),
            "projects/app.toml: teardown[0]: must hold exactly one of run, task"
        );
        assert_eq!(
            refused("label = \"x\"\nrun = \"make\"\nrepository = \"web\""),
            r#"projects/app.toml: teardown[0].repository: unknown repository "web""#
        );
        assert_eq!(
            refused("label = \"x\"\nrun = \"make\"\non_failure = \"stop\""),
            "projects/app.toml: teardown[0].on_failure: unknown variant `stop`, expected `warn` \
             or `block`"
        );
        let twice = format!(
            "{TWO}\n[[teardown]]\nlabel = \"x\"\nrun = \"a\"\n[[teardown]]\nlabel = \"x\"\nrun = \"b\"\n"
        );
        assert_eq!(
            parse(&twice).unwrap_err().to_string(),
            "projects/app.toml: teardown[1].label: another step is labelled \"x\": a removal \
             names a step by its label"
        );
    }

    #[test]
    fn a_teardown_step_refuses_copy_link_and_root_entries() {
        for (step, key) in [
            ("copy = [\".env\"]", "copy"),
            ("link = \"x\"", "link"),
            ("root_entries = true", "root_entries"),
        ] {
            let text = format!("{TWO}\n[[teardown]]\nlabel = \"x\"\nrun = \"make\"\n{step}\n");
            assert_eq!(
                parse(&text).unwrap_err().to_string(),
                format!(
                    "projects/app.toml: teardown[0].{key}: means nothing in a teardown, which \
                     runs a line or a task"
                )
            );
        }
    }

    #[test]
    fn a_setup_step_has_a_label_and_a_default_and_is_named_by_its_kind_without_a_label() {
        let text = format!(
            r#"{TWO}
            [[setup]]
            copy = [".env"]
            [[setup]]
            run = "pnpm install"
            label = "Install"
            checked = false
            "#
        );

        let project = parse(&text).unwrap();

        let (copy, install) = (&project.setup[0], &project.setup[1]);
        assert!(copy.checked, "checked when left out");
        assert_eq!(copy.label, None);
        assert!(!install.checked);
        assert_eq!(setup_names(&project.setup), ["copy .env", "Install"]);
        let named = |step: &str| {
            setup_names(&parse(&format!("{TWO}\n[[setup]]\n{step}\n")).unwrap().setup)[0].clone()
        };
        assert_eq!(named("run = \"pnpm install\""), "run pnpm install");
        assert_eq!(named("task = \"install\""), "task install");
        assert_eq!(named("link = \"node_modules\""), "link node_modules");
        assert_eq!(named("root_entries = true"), "root entries");
        assert_eq!(parse(&project.to_toml().unwrap()).unwrap(), project);
    }

    #[test]
    fn two_steps_doing_the_same_are_each_named_by_one_name() {
        let text = format!(
            r#"{TWO}
            [[setup]]
            run = "pnpm install"
            repository = "."
            [[setup]]
            run = "pnpm install"
            repository = "api"
            [[setup]]
            run = "make"
            [[setup]]
            run = "make"
            "#
        );

        let project = parse(&text).unwrap();

        assert_eq!(
            setup_names(&project.setup),
            [
                "run pnpm install in .",
                "run pnpm install in api",
                "run make",
                "run make (2)"
            ]
        );
    }

    #[test]
    fn a_setup_step_s_label_says_something_and_is_no_other_step_s_name() {
        let refused = |text: String| parse(&text).unwrap_err().to_string();
        assert_eq!(
            refused(format!("{TWO}\n[[setup]]\nrun = \"make\"\nlabel = \" \"\n")),
            "projects/app.toml: setup[0].label: must say something, or be left out: the step is \
             then named by its kind and target"
        );
        assert_eq!(
            refused(format!(
                "{TWO}\n[[setup]]\nlabel = \"x\"\nrun = \"a\"\n[[setup]]\nlabel = \"x\"\nrun = \"b\"\n"
            )),
            "projects/app.toml: setup[1].label: another step is named \"x\": a creation names a \
             step by its label or, without one, by its kind and target"
        );
        // A label that is another step's name without one, before it or after it.
        for text in [
            format!(
                "{TWO}\n[[setup]]\nrun = \"make\"\n[[setup]]\nlabel = \"run make\"\nrun = \"b\"\n"
            ),
            format!(
                "{TWO}\n[[setup]]\nlabel = \"run make\"\nrun = \"b\"\n[[setup]]\nrun = \"make\"\n"
            ),
        ] {
            assert!(
                refused(text).contains("another step is named \"run make\""),
                "a label took a step's name"
            );
        }
    }

    #[test]
    fn a_setup_step_holds_exactly_one_kind() {
        let none = format!("{TWO}\n[[setup]]\nrepository = \"api\"\n");
        let two = format!("{TWO}\n[[setup]]\nrun = \"make\"\nlink = \"x\"\n");
        for text in [none, two] {
            assert_eq!(
                refusal(&text),
                "projects/app.toml: setup[0]: must hold exactly one of copy, link, \
                 root_entries, run, task"
            );
        }
    }

    #[test]
    fn a_setup_step_names_a_repository_of_the_project_or_each_of_them() {
        let unknown = format!("{TWO}\n[[setup]]\nrun = \"make\"\nrepository = \"web\"\n");
        assert_eq!(
            refusal(&unknown),
            r#"projects/app.toml: setup[0].repository: unknown repository "web""#
        );
        let both = format!(
            "{TWO}\n[[setup]]\nrun = \"make\"\nrepository = \"api\"\nfor_each_repository = true\n"
        );
        assert_eq!(
            refusal(&both),
            "projects/app.toml: setup[0].for_each_repository: cannot go with repository"
        );
        let root = format!("{TWO}\n[[setup]]\nroot_entries = true\nrepository = \"api\"\n");
        assert_eq!(
            refusal(&root),
            "projects/app.toml: setup[0].root_entries: links the project folder's entries, \
             takes no repository"
        );
        let off = format!("{TWO}\n[[setup]]\nroot_entries = false\n");
        assert_eq!(
            refusal(&off),
            "projects/app.toml: setup[0].root_entries: must be true, or left out"
        );
    }

    #[test]
    fn run_steps_are_stopped_after_30_minutes_unless_the_file_says_otherwise() {
        assert_eq!(parse(MINIMAL).unwrap().run_time_limit, 1800);
        let text =
            format!("run_time_limit = 600\n{TWO}\n[[setup]]\nrun = \"make\"\ntime_limit = 7200\n");
        let project = parse(&text).unwrap();
        assert_eq!(project.run_time_limit, 600);
        assert_eq!(project.setup[0].time_limit, Some(7200));
        assert_eq!(parse(&project.to_toml().unwrap()).unwrap(), project);
    }

    #[test]
    fn a_time_limit_is_a_number_of_seconds_above_zero_on_a_run_or_a_command() {
        assert_eq!(
            refusal(&format!("run_time_limit = 0\n{TWO}")),
            "projects/app.toml: run_time_limit: must be at least 1 second"
        );
        let zero = format!("{TWO}\n[[setup]]\nrun = \"make\"\ntime_limit = 0\n");
        assert_eq!(
            refusal(&zero),
            "projects/app.toml: setup[0].time_limit: must be at least 1 second"
        );
        let copy = format!("{TWO}\n[[setup]]\ncopy = [\".env\"]\ntime_limit = 60\n");
        assert_eq!(
            refusal(&copy),
            "projects/app.toml: setup[0].time_limit: goes only with run or task"
        );
    }

    #[test]
    fn a_run_step_with_shell_syntax_is_refused_with_its_key() {
        let text = format!("{TWO}\n[[setup]]\nrun = \"npm install && npm run build\"\n");
        assert_eq!(
            refusal(&text),
            format!(
                "projects/app.toml: setup[0].run: {}",
                crate::command::refusal("&&")
            )
        );
    }

    #[test]
    fn a_template_name_flottille_does_not_fill_is_refused_with_its_key() {
        let run = format!("{TWO}\n[[setup]]\nrun = \"make {{home}}\"\n");
        assert!(
            refusal(&run).starts_with(
                "projects/app.toml: setup[0].run: “{home}” is not a name Flottille fills"
            ),
            "{}",
            refusal(&run)
        );
        let variable = format!("{TWO}\n[variables]\nSTORE = \"{{workspace.root}}/s\"\n");
        assert!(
            refusal(&variable).starts_with(
                "projects/app.toml: variables.STORE: “{workspace.root}” is not a name"
            ),
            "{}",
            refusal(&variable)
        );
    }

    #[test]
    fn a_copy_or_a_link_stays_inside_its_repository() {
        for (step, key) in [
            ("copy = [\"../secret\"]", "setup[0].copy[0]"),
            ("copy = [\".env\", \"/etc/passwd\"]", "setup[0].copy[1]"),
            ("copy = []", "setup[0].copy"),
            ("link = \".\"", "setup[0].link"),
        ] {
            let text = format!("{TWO}\n[[setup]]\n{step}\n");
            assert!(
                refusal(&text).starts_with(&format!("projects/app.toml: {key}: ")),
                "{step}: {}",
                refusal(&text)
            );
        }
    }

    #[test]
    fn a_copy_glob_that_can_only_match_git_is_refused() {
        for glob in [".git", ".git/config", "sub/.git/*"] {
            let text = format!("{TWO}\n[[setup]]\ncopy = [\"{glob}\"]\n");
            assert_eq!(
                refusal(&text),
                format!(
                    "projects/app.toml: setup[0].copy[0]: \"{glob}\" can only match in .git, \
                     which a copy never touches"
                )
            );
        }
        let text = format!("{TWO}\n[[setup]]\ncopy = [\".gi*\"]\n");
        assert!(parse(&text).is_ok());
    }

    #[test]
    fn a_task_step_names_a_task_of_the_project() {
        let text = format!("{TWO}\n[[setup]]\ntask = \"deploy\"\n");
        assert_eq!(
            refusal(&text),
            r#"projects/app.toml: setup[0].task: the project has no task "deploy""#
        );
    }

    #[test]
    fn a_never_entry_is_a_list_of_words_and_not_empty() {
        let empty = format!("never = [[\"git\", \"push\"], []]\n{MINIMAL}");
        assert_eq!(
            refusal(&empty),
            "projects/app.toml: never[1]: must not be empty"
        );
        let blank = format!("never = [[\"git\", \"push\"], [\"rm\", \" \"]]\n{MINIMAL}");
        assert_eq!(
            refusal(&blank),
            "projects/app.toml: never[1]: must not hold an empty word"
        );
        let words = format!("never = [[\"rm\", \"-rf\"]]\n{MINIMAL}");
        assert_eq!(parse(&words).unwrap().never, [["rm", "-rf"]]);
        let line = format!("never = [\"git push\"]\n{MINIMAL}");
        assert!(refusal(&line).starts_with("projects/app.toml: never[0]: "));
    }

    #[test]
    fn a_key_that_is_not_known_is_refused_with_its_name() {
        let text = format!("max_child = 2\n{MINIMAL}");
        let message = refusal(&text);
        assert!(
            message.starts_with("projects/app.toml: ") && message.contains("max_child"),
            "{message}"
        );
        let nested = MINIMAL.replace("path = \".\"", "path = \".\"\nbranch = \"x\"");
        assert!(
            refusal(&nested).contains("repositories[0]"),
            "{}",
            refusal(&nested)
        );
    }

    #[test]
    fn a_value_of_the_wrong_type_is_refused_with_its_key() {
        let text = format!("max_children = \"three\"\n{MINIMAL}");
        let message = refusal(&text);
        assert!(
            message.starts_with("projects/app.toml: max_children: "),
            "{message}"
        );
    }

    #[test]
    fn a_syntax_error_names_the_file_and_the_line() {
        let message = refusal("folder = \n");
        assert!(
            message.starts_with("projects/app.toml: line 1: "),
            "{message}"
        );
    }

    #[test]
    fn a_name_inside_the_file_must_be_the_file_name() {
        let text = format!("name = \"other\"\n{MINIMAL}");
        assert_eq!(
            refusal(&text),
            r#"projects/app.toml: name: must be "app", like the file"#
        );
        assert!(parse(&format!("name = \"app\"\n{MINIMAL}")).is_ok());
    }

    #[test]
    fn names_are_made_of_letters_digits_dots_dashes_and_underscores() {
        for good in ["app", "My_App.2", "a-b", "9"] {
            assert!(valid_name(good), "{good}");
        }
        for bad in ["", ".hidden", "-x", "a b", "a/b", "é", &"x".repeat(65)] {
            assert!(!valid_name(bad), "{bad}");
        }
        let message = Project::parse("a b", MINIMAL, Path::new(DATA))
            .unwrap_err()
            .to_string();
        assert!(
            message.starts_with("projects/a b.toml: name: "),
            "{message}"
        );
    }

    #[test]
    fn each_repository_declares_its_forge_and_the_project_its_tracker() {
        let project = parse(
            r#"
            folder = "/work/app"
            [[repositories]]
            path = "api"
            forge = { kind = "github", repository = "acme/api" }
            [[repositories]]
            path = "web"
            forge = { kind = "bitbucket-data-center", host = "Bitbucket.Example.com", repository = "PROJ/web" }
            [[repositories]]
            path = "lib"
            [tracker]
            kind = "jira"
            site = "example.atlassian.net"
            projects = ["abc"]
        "#,
        )
        .unwrap();

        assert_eq!(
            project.repositories[0].forge,
            Some(RepositoryForge::Github {
                repository: "acme/api".into()
            })
        );
        assert_eq!(
            project.repositories[1].forge.as_ref().map(|f| f.host()),
            Some("bitbucket.example.com")
        );
        assert_eq!(project.repositories[2].forge, None);
        assert_eq!(
            project.tracker,
            Some(ProjectTracker::Jira {
                site: "example.atlassian.net".into(),
                projects: vec!["ABC".into()],
                worklog_token: None,
            })
        );
        // What is read is written back the same.
        assert_eq!(parse(&project.to_toml().unwrap()).unwrap(), project);
        // Nothing declared, nothing shown: `project show` keeps its shape.
        let shown = serde_json::to_value(parse(MINIMAL).unwrap()).unwrap();
        assert!(shown.get("tracker").is_none(), "{shown}");
        assert!(shown["repositories"][0].get("forge").is_none(), "{shown}");
    }

    #[test]
    fn a_forge_or_a_tracker_that_cannot_be_used_is_refused_with_its_key() {
        for (text, wrong) in [
            (
                "[[repositories]]\npath = \".\"\nforge = { kind = \"gitlab\", repository = \"a/b\" }",
                "repositories[0].forge.kind: unknown variant",
            ),
            (
                "[[repositories]]\npath = \".\"\nforge = { kind = \"github\", repository = \"a\" }",
                "repositories[0].forge.repository: must be owner/name",
            ),
            (
                "[[repositories]]\npath = \".\"\n[tracker]\nkind = \"github\"\nrepository = \".\"",
                "tracker.repository: . is not declared on GitHub",
            ),
            (
                "[[repositories]]\npath = \".\"\n[tracker]\nkind = \"github\"\nrepository = \"x\"",
                "tracker.repository: unknown repository \"x\"",
            ),
            (
                "[[repositories]]\npath = \".\"\n[tracker]\nkind = \"jira\"\nsite = \"x.atlassian.net\"\nprojects = []",
                "tracker.projects: must name",
            ),
        ] {
            let said = refusal(&format!("folder = \"/work/app\"\n{text}\n"));
            assert!(
                said.starts_with(&format!("projects/app.toml: {wrong}")),
                "{text}: {said}"
            );
        }
    }

    #[test]
    fn an_old_forges_table_is_read_as_nothing_and_said() {
        let project = parse(&format!(
            "{MINIMAL}\n[forges]\nbitbucket = [\"bitbucket.example.com\"]\n"
        ))
        .unwrap();

        assert_eq!(project.obsolete, [OBSOLETE_FORGES]);
        assert_eq!(project.repositories[0].forge, None);
        assert!(parse(MINIMAL).unwrap().obsolete.is_empty());
    }

    #[test]
    fn skills_are_read_with_their_description_and_path_or_their_text() {
        let project = parse(&format!(
            "{MINIMAL}\n[skills.react]\ndescription = \"The framework guide\"\npath = \"docs/react\"\n\
             [skills.\"test.lib\"]\ndescription = \"Testing\"\npath = \"web/TESTING.md\"\n\
             [skills.style]\ndescription = \"The code style\"\n"
        ))
        .unwrap();

        let names: Vec<_> = project.skills.keys().map(String::as_str).collect();
        assert_eq!(names, ["react", "style", "test.lib"]);
        // A skill without a path is a text Flottille keeps in its data folder.
        assert_eq!(project.skills["style"].path, None);
        assert_eq!(
            Skill::text_file(Path::new(DATA), "app", "style"),
            Path::new("/data/flottille/skills/app/style.md")
        );
        assert_eq!(project.skills["react"].description, "The framework guide");
        assert_eq!(project.skills["react"].path.as_deref(), Some("docs/react"));
        assert_eq!(parse(&project.to_toml().unwrap()).unwrap(), project);
        assert!(parse(MINIMAL).unwrap().skills.is_empty());
    }

    #[test]
    fn a_skill_that_cannot_be_used_is_refused_with_its_key() {
        let with = |reference: &str| refusal(&format!("{MINIMAL}\n{reference}"));
        let cases = [
            (
                "[skills.\"a b\"]\ndescription = \"d\"\npath = \"x\"",
                "skills.a b: the name",
            ),
            (
                "[skills.x]\ndescription = \"\"\npath = \"x\"",
                "skills.x.description: must not be empty",
            ),
            (
                "[skills.x]\ndescription = \"two\\nlines\"\npath = \"x\"",
                "skills.x.description: must be one line",
            ),
            (
                "[skills.x]\ndescription = \"d\"\npath = \"/etc\"",
                "skills.x.path: must be a path inside the project folder",
            ),
            (
                "[skills.x]\ndescription = \"d\"\npath = \"../x\"",
                "skills.x.path: must be a path inside the project folder",
            ),
            (
                "[skills.x]\ndescription = \"d\"\npath = \"a/../../x\"",
                "skills.x.path: must be a path inside the project folder",
            ),
            (
                "[skills.x]\ndescription = \"d\"\npath = \"\"",
                "skills.x.path: must be a path inside the project folder",
            ),
            (
                "[skills.x]\ndescription = \"d\"\npath = \"web/.git/config\"",
                "skills.x.path: must not go through a .git",
            ),
            (
                "[skills.x]\ndescription = \"d\"\npath = \"x\"\nextra = 1",
                "skills.x.extra",
            ),
        ];
        for (reference, expected) in cases {
            let message = with(reference);
            assert!(
                message.starts_with("projects/app.toml: ") && message.contains(expected),
                "{reference}: {message}"
            );
        }
    }

    #[test]
    fn a_slug_is_lowercase_words_joined_by_dashes() {
        assert_eq!(slug("My App_2"), "my-app-2");
        assert_eq!(slug("--a..b--"), "a-b");
        assert_eq!(slug("Été"), "t");
        assert_eq!(slug("..."), "");
    }
    #[test]
    fn a_command_is_read_with_its_instructions() {
        let project = parse(&format!(
            "{MINIMAL}\n[commands.open-prs]\ndescription = \"Open the pull requests\"\n\
             instructions = \"Push, then open one per repository.\"\n"
        ))
        .unwrap();

        let command = &project.commands["open-prs"];
        assert_eq!(command.description, "Open the pull requests");
        assert_eq!(
            parse(&project.to_toml().unwrap()).unwrap().commands,
            project.commands
        );
    }

    #[test]
    fn an_empty_command_is_refused() {
        let with = |body: &str| format!("{MINIMAL}\n[commands.p]\n{body}");
        assert_eq!(
            refusal(&with("description = \"d\"\ninstructions = \" \"\n")),
            "projects/app.toml: commands.p.instructions: must not be empty"
        );
        assert!(
            refusal(&with(
                "description = \"d\"\ninstructions = \"i\"\nwhat = 1\n"
            ))
            .contains("commands.p"),
        );
    }

    #[test]
    fn the_former_keys_are_read_under_their_new_names() {
        let old = parse(&format!(
            "{MINIMAL}\n[commands.test]\nline = \"cargo test\"\ncheck = true\n\
             [procedures.ship]\ndescription = \"Ship\"\ninstructions = \"Push.\"\n\
             [references.style]\ndescription = \"The style\"\npath = \"docs/STYLE.md\"\n\
             [[recipe]]\ncommand = \"test\"\n"
        ))
        .unwrap();
        let new = parse(&format!(
            "{MINIMAL}\n[tasks.test]\nline = \"cargo test\"\ncheck = true\n\
             [commands.ship]\ndescription = \"Ship\"\ninstructions = \"Push.\"\n\
             [skills.style]\ndescription = \"The style\"\npath = \"docs/STYLE.md\"\n\
             [[setup]]\ntask = \"test\"\n"
        ))
        .unwrap();
        assert_eq!(old, new);
        assert!(new.tasks["test"].check);
        assert_eq!(new.commands["ship"].instructions, "Push.");
        assert_eq!(new.setup[0].kind(), StepKind::Task("test"));
        // Written again, a project holds the new names only.
        let written = old.to_toml().unwrap();
        assert!(
            written.contains("[tasks.test]")
                && written.contains("[commands.ship]")
                && written.contains("[skills.style]")
                && written.contains("[[setup]]")
                && !written.contains("recipe")
                && !written.contains("references")
                && !written.contains("procedures"),
            "{written}"
        );
    }

    #[test]
    fn a_name_under_a_former_key_and_its_new_one_is_refused() {
        for (twice, key) in [
            (
                "[tasks.test]\nline = \"a\"\n[commands.test]\nline = \"b\"\n",
                "commands.test: the file holds it under tasks.test too",
            ),
            (
                "[commands.p]\ndescription = \"d\"\ninstructions = \"i\"\n\
                 [procedures.p]\ndescription = \"d\"\ninstructions = \"i\"\n",
                "procedures.p: the file holds it under commands.p too",
            ),
            (
                "[skills.s]\ndescription = \"d\"\n[references.s]\ndescription = \"d\"\npath = \"x\"\n",
                "references.s: the file holds it under skills.s too",
            ),
            (
                "[[setup]]\nrun = \"make\"\n[[recipe]]\nrun = \"make\"\n",
                "recipe: the file holds it under setup too",
            ),
        ] {
            let message = refusal(&format!("{MINIMAL}\n{twice}"));
            assert!(message.contains(key), "{message}");
        }
    }

    #[test]
    fn a_ready_command_is_said_with_what_the_user_sees() {
        assert_eq!(
            Ready::Command("db ping".into()).said(),
            "ready once `db ping` succeeds"
        );
    }
}
