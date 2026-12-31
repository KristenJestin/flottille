//! The socket protocol: one JSON object per line (`docs/protocol.md`). Serde only, so that a
//! client speaks it without the store or the daemon.

pub mod accounts;
pub mod address;
pub mod attached;
pub mod came;
mod catalogue;
pub mod condition;
pub mod deeds;
pub mod hidden;
pub mod limit_bar;
pub mod listens;
pub mod makers;
pub mod memory_given;
pub mod message_times;
pub mod models;
pub mod offers;
pub mod pages;
pub mod pictures;
pub mod project_pictures;
pub mod prompt;
pub mod quote;
pub mod refs;
pub mod routines;
pub mod talk;
pub mod titles;
pub mod usage_limits;
pub mod words;
pub mod work;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use catalogue::{Class, LAUNCHES, METHODS, UPDATES, class, gone, launches, updates};

/// The protocol's version, `protocol` in `daemon.status`. Raised by any change of a method, an
/// answer or an event that an older client would misread (`docs/remote.md`, "The version"); one
/// it reads right, such as a new method, leaves it.
pub const PROTOCOL: u32 = 2;

/// A client's request. The id is the client's, opaque to the daemon, and comes back on the answer.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Request {
    pub id: String,
    pub method: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub params: Value,
}

/// What the daemon writes: the answer to a request (`id` with `result` or `error`), or an event of
/// a subscription (`event`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Message {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorBody>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<Event>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ErrorBody {
    pub code: String,
    pub message: String,
    /// What the sentence says, as data a client draws, for the codes that carry it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

/// The codes of an error answer (`docs/protocol.md`, "Answer").
pub mod code {
    /// The line is not a request object.
    pub const INVALID_REQUEST: &str = "invalid-request";
    /// The parameters do not fit the method.
    pub const INVALID_PARAMS: &str = "invalid-params";
    pub const UNKNOWN_METHOD: &str = "unknown-method";
    /// The daemon cannot do it now.
    pub const UNAVAILABLE: &str = "unavailable";
    /// Understood and cannot be done; the message is a sentence the user can act on.
    pub const REFUSED: &str = "refused";
    /// What the request names does not exist.
    pub const NOT_FOUND: &str = "not-found";
    /// A configuration file cannot be used.
    pub const INVALID_CONFIG: &str = "invalid-config";
    /// The daemon failed while answering, a defect of its own; the connection goes on.
    pub const INTERNAL: &str = "internal";
}

/// Something the daemon changed, numbered in the order it happened and stored (`docs/events.md`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub seq: u64,
    /// Milliseconds since the Unix epoch.
    pub at: u64,
    pub name: String,
    pub data: Value,
}

/// The parameters of `events.watch`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WatchParams {
    /// Send the stored events after this number first; without it, only what is new.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
    /// What the client is: `window` makes the items' rounds come at the window's rhythm while
    /// its connection is open (`docs/items.md`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
    /// A workspace to watch for its forge, `[project, name]`, as `workspace.forge {watch: true}`
    /// does for the connection: the subscription carries it, so that it lasts as long as the
    /// subscription does, on another machine too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forge: Option<[String; 2]>,
}

/// The parameters of `project.detect`, and the folder of `project.add`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectFolder {
    /// Absolute: the daemon does not know where the client stands.
    pub folder: String,
    /// The project's name; a slug of the folder's name when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `project.add` only: the repositories the user confirmed, as `project.detect` listed them.
    /// The daemon refuses to register anything else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repositories: Option<Vec<String>>,
}

/// The parameters of `project.add`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectAdd {
    #[serde(flatten)]
    pub folder: ProjectFolder,
    /// The user accepted that a folder with no repository gets one, and a first commit of what it
    /// holds.
    #[serde(default)]
    pub start: bool,
    /// The branch the work starts from in each repository, by path, where the user chose another
    /// than the main one.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub base: BTreeMap<String, String>,
    /// The user accepted the forges `project.detect` read from the addresses.
    #[serde(default)]
    pub forges: bool,
    /// The repository whose GitHub issues are the project's tickets, by path; none for none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issues: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<Author>,
}

/// Who signs the commits of a project whose Git has no name: written for that project alone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Author {
    pub name: String,
    pub email: String,
}

/// The parameters of `project.place`: a project made from nothing.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectPlace {
    /// In the user's words: its folder and the project are named by a slug of it.
    pub name: String,
    /// The folder it goes in, absolute or from `~`; the first one offered when left out.
    #[serde(default, rename = "in", skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
}

/// The parameters of `project.create`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectCreate {
    #[serde(flatten)]
    pub place: ProjectPlace,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<Author>,
}

/// The parameters of `project.show`, `project.removal` and `project.check`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectName {
    pub name: String,
}

/// The parameters of `project.remove`: with `discard`, the workspaces that would lose work are
/// removed too, as long as what they would lose is within what the user was shown.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectRemove {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discard: Option<Vec<ShownWorkspace>>,
}

/// A workspace as `project.removal` showed it: what removing it would lose, then, and its
/// `digest`, the state it was read in, as given.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShownWorkspace {
    pub name: String,
    #[serde(default)]
    pub losses: Vec<String>,
    pub digest: String,
}

/// The parameters of `project.add_repository` and `project.remove_repository`: a repository's
/// path, relative to the project's folder.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectRepository {
    pub name: String,
    pub path: String,
}

/// The parameters of `project.ticket`: a ticket of the project's tracker, read before any
/// workspace is linked to it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectTicket {
    pub project: String,
    pub ticket: String,
}

/// The parameters of `project.set_message_checks`: every check of the project, in order; none
/// removes them.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MessageChecks {
    pub name: String,
    pub checks: Vec<String>,
}

/// The parameters of `project.set_commit_checks`: every commit check of one repository of the
/// project, by its hook, in order; none removes them.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommitChecks {
    pub name: String,
    /// Its path in the project, `.` for the project's folder.
    pub repository: String,
    #[serde(default)]
    pub pre_commit: Vec<String>,
    #[serde(default)]
    pub commit_msg: Vec<String>,
}

/// The parameters of `project.set_conventions`: the project's branch format, pull request
/// template and title rule, each kept when left out and removed when empty.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Conventions {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch_format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_request_template: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_rule: Option<String>,
}

/// The parameters of `workspace.create`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceCreate {
    pub project: String,
    pub name: String,
    /// The repositories it takes; the project's default set when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repositories: Option<Vec<String>>,
    /// `<branch prefix>/<name>` when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// The base branch chosen for a repository it takes, by path, in place of the repository's
    /// rule; the rule for the others.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bases: BTreeMap<String, String>,
    /// Fetch nothing: base the branches on the tracking refs as they are.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub offline: bool,
    /// The ticket it is linked to: `#123` or a Jira key (`docs/tickets.md`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket: Option<String>,
    /// The labels of the setup steps to run; the steps checked by default when left out, none
    /// when empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<Vec<String>>,
}

/// The parameters of `workspace.link_ticket`: `ticket` is none to unlink.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceTicket {
    pub project: String,
    pub name: String,
    #[serde(default)]
    pub ticket: Option<String>,
}

/// The parameters of `workspace.show` and `workspace.prepare`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceName {
    pub project: String,
    pub name: String,
}

/// The parameters of `workspace.remove`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceRemove {
    pub project: String,
    pub name: String,
    /// The labels of the teardown steps to run; the steps checked by default when left out, none
    /// when empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steps: Option<Vec<String>>,
}

/// The parameters of `workspace.rename_branch`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceRenameBranch {
    pub project: String,
    pub name: String,
    /// The new name of the branch.
    pub branch: String,
    /// Only this repository's; every repository of the workspace when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
}

/// The parameters of `workspace.forge`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceForge {
    pub project: String,
    pub name: String,
    /// The connection watches the workspace: its forge state is read again about once a minute
    /// for as long as the connection stays open.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub watch: bool,
}

/// The parameters of `workspace.list`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceList {
    /// Only this project's; every workspace when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The page after this place, as the answer before gave it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
}

/// The parameters of `agent.start` (once `agent.run`).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentRun {
    pub project: String,
    /// The workspace it works in; the project folder itself when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    /// The provider it runs on, for life; the project's when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// The account of its provider it starts on, by the name it is shown by or its first one; the
    /// active one when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// The project's, else the provider's default, when left out; never replaced by another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// The session's mode, `ask`, `auto` or `full` (`auto` when left out): the root's before its
    /// first message is given. Not `mode`, which is a provider's permission mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate_mode: Option<String>,
    /// `lead` when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// Its first message.
    pub message: String,
    /// Pasted or dropped images, sent with the first message.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImageUpload>,
    /// Large pasted texts, sent as files with the first message.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub texts: Vec<TextUpload>,
    /// The other files attached, sent with the first message.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileUpload>,
    /// The upload whose files are its pictures, texts and files, sent in chunks before it (`agent.upload`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upload: Option<String>,
}

/// The parameters of `agent.send`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentSend {
    pub agent: String,
    pub message: String,
    /// Pasted or dropped images, sent with the message.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImageUpload>,
    /// Large pasted texts, written as files the message names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub texts: Vec<TextUpload>,
    /// The other files attached, written as files the message names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileUpload>,
    /// The upload whose files are its pictures, texts and files, sent in chunks before it (`agent.upload`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upload: Option<String>,
    /// When the agent's cache expired: compact it first (true) or send to its session as it is
    /// (false), whatever the setting; the setting decides when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compact: Option<bool>,
    /// The passages of the conversation the message quotes, each with the user's answer, in the
    /// order they were added: the agent reads each as a block quote followed by its answer, then
    /// the message.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quotes: Vec<Quote>,
    /// The id its delivery takes (`user-` and hexadecimal digits), chosen by the client: a
    /// message written while its machine was off, sent again when it is back, is stored once, and
    /// the client knows its record when it comes (`docs/remote.md`, "Machines are one").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery: Option<String>,
    /// The asks (their `agent.asked` events) whose card was in front of the user as they sent it:
    /// the message answers those, and leaves every other open. Left out when the client does not
    /// know: the agent then says whether it answers. A bot's answers none (#2219).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<Vec<u64>>,
}

/// One passage a message quotes, and what the user answers to it (empty: the quote goes alone).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Quote {
    pub text: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub answer: String,
    /// Where it was written, for the window alone: never in the agent's prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<QuoteSource>,
}

/// Where a quoted passage was written: the event of the conversation that holds it, and the agent
/// whose conversation it is (the session's root, or one of its agents).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuoteSource {
    pub agent: String,
    pub seq: u64,
}

/// An image sent with a message: its MIME type and its bytes in base64.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageUpload {
    pub mime: String,
    pub data: String,
}

/// A large pasted text sent with a message: its name and its text. The daemon masks it and writes
/// it in the agent's folder, and the message says where.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextUpload {
    pub name: String,
    pub text: String,
}

/// A file sent with a message that is neither a picture nor a pasted text: its name and its bytes
/// in base64. The daemon writes it in the agent's folder, and the message says where ([`attached`]).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileUpload {
    pub name: String,
    pub data: String,
}

/// The parameters of `agent.upload`: one chunk of a picture, a pasted text or a file of a message,
/// which names the upload (`docs/remote.md`, "Pictures sent to another machine").
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentUpload {
    /// The sender's name of the upload: 1 to 64 letters, digits, `_` or `-`.
    pub upload: String,
    /// Its number among the message's pictures, its texts or its files, from 1.
    pub file: u32,
    pub kind: UploadKind,
    /// A picture's type, as `agent.send` takes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
    /// The name of a file (`kind` `file`), as `agent.send` takes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The whole file's size, in bytes.
    pub size: u64,
    /// Where this chunk starts in the file: where the chunks before it ended.
    pub offset: u64,
    /// The chunk's bytes, in base64.
    pub data: String,
}

/// What a file of an upload is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UploadKind {
    Image,
    Text,
    File,
}

/// The parameters of `agent.image`: an image of the agent's folder, by the name an event gave.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentImage {
    pub agent: String,
    pub name: String,
}

/// The parameters of `agent.file`: a chunk of a picture or a video the agent showed
/// (`web` `show_link`), named by the event that showed it, or of a file the user attached to a
/// message, named as its marker does; never by a path. One of `shown` and `name`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentFile {
    pub agent: String,
    /// The number of the `agent.link_shown` or `agent.picture_shown` event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown: Option<u64>,
    /// The name of an attached file in the agent's folder ([`attached::file_name`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default)]
    pub offset: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<u64>,
}

/// The parameters of `agent.trees`: a page of root agents with their trees, newest first, or with
/// `needs_user` the sessions of the live trees that need the user, by their ids alone.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentTrees {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// Also the roots that ended or failed; the live ones only when left out.
    #[serde(default)]
    pub ended: bool,
    /// Read on: only the roots created before this one (a root id, the last of the page before).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// Only the ids of the sessions that need the user (#2485), what an open window reads again at
    /// each event. Left out when false: a released daemon does not know it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_user: bool,
    /// As [`AgentRead::to_agent`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub to_agent: bool,
}

/// The parameters of `agent.show`, `agent.cancel` and `agent.stop`, and all the user's own clients
/// send of [`AgentRead`].
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentName {
    pub agent: String,
    /// `agent.show` and `agent.read` only: its events numbered after this one; all of them when left
    /// out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
}

/// The parameters of `agent.read`, `agent.status` and `agent.tree`: those of [`AgentName`], and who
/// reads the answer.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentRead {
    pub agent: String,
    /// `agent.read` only, as [`AgentName::after`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
    /// An agent outside Flottille reads it (`flottille mcp`), not the user: the secrets of the
    /// agent's place are masked in it too (#2541). Left out when false: a released daemon does not
    /// know it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub to_agent: bool,
}

/// The parameters of `agent.rename`: the user names a session.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentRename {
    pub agent: String,
    pub title: String,
}

impl Message {
    pub fn result(id: String, result: Value) -> Message {
        Message {
            id: Some(id),
            result: Some(result),
            ..Message::default()
        }
    }

    pub fn error(id: Option<String>, code: &str, message: impl Into<String>) -> Message {
        Message::error_with(id, code, message, None)
    }

    /// [`Message::error`], with what its sentence says as data.
    pub fn error_with(
        id: Option<String>,
        code: &str,
        message: impl Into<String>,
        data: Option<Value>,
    ) -> Message {
        Message {
            id,
            error: Some(ErrorBody {
                code: code.into(),
                message: message.into(),
                data,
            }),
            ..Message::default()
        }
    }

    pub fn event(event: Event) -> Message {
        Message {
            event: Some(event),
            ..Message::default()
        }
    }
}
