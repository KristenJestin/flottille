//! An entry of the vault (`docs/vault.md`): what the store keeps of a secret of the user's, its
//! metadata. The secret itself is the keyring's alone.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// The handle agents use: unique, a name as `project::valid_name` takes it.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Where it is used, one or more: the first is the one a list shows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub urls: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// The only project whose agents see it; every project's when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// Milliseconds since the Unix epoch.
    pub updated_at: u64,
    /// The uses that read it (`worklog:<project>`, `connection:<name>`,
    /// `file:<project>/<path>`), one or more; any feature that names it when empty.
    #[serde(default, rename = "uses", skip_serializing_if = "Vec::is_empty")]
    pub bound: Vec<String>,
    /// The machine of the user's it was shared from: a copy of that machine's entry, not kept in
    /// sync (`docs/remote.md`, "Vault entries"); `None` for this machine's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_from: Option<String>,
    /// The user's group it is listed under ("Preview accounts"), free text; none for most.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// The use of the worklog of `project`: the token its tracker logs time with.
pub fn worklog(project: &str) -> String {
    format!("worklog:{project}")
}

/// The use of the connection `name`: what its server is given.
pub fn connection(name: &str) -> String {
    format!("connection:{name}")
}

/// The use of the file `path` of the project `project`, as its setup copies it: what a launch on
/// another machine lays from the entry (`docs/remote.md`, "What travels"), and nothing else.
pub fn file_use(project: &str, path: &str) -> String {
    format!("file:{project}/{path}")
}

/// The vault entry the file `path` of the project `project` is offered as: `<project>-<path>`,
/// each `/` a `-` and each character an entry's name cannot hold a `_`, 64 at most. Two files may
/// have one name (`a/b` and `a-b`): the entry is bound to the one it was made of
/// ([`file_use`]), which alone it is laid as, and the other is refused it.
pub fn entry_for(project: &str, path: &str) -> String {
    format!("{project}-{path}")
        .chars()
        .map(|c| match c {
            '/' => '-',
            c if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') => c,
            _ => '_',
        })
        .take(64)
        .collect()
}

/// A key of one of Flottille's own features (`docs/vault.md`, "Feature keys"): set in that
/// feature's settings, kept in the keyring as an item of its own, never a vault entry, never lent
/// to an agent. The store keeps its metadata; the secret is the keyring's alone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeatureKey {
    /// The feature it is the key of: [`tracker`] of a project, and any other feature's id.
    pub feature: String,
    /// The account that goes with it (the Jira account's e-mail), when the feature signs in with
    /// one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// Milliseconds since the Unix epoch.
    pub updated_at: u64,
    /// The feature's service refused it the last time it was used; set again, it is not.
    #[serde(default)]
    pub refused: bool,
    /// The vault entry the upgrade moved into it (#1808), until the window said so once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_from: Option<String>,
    /// The vault entry the upgrade copied it from, which stays lent, until the window said so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made_from: Option<String>,
    /// The vault entries the upgrade found bound to the feature and neither moved nor copied: left
    /// in the vault, their feature's use taken away, until the window said so.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<String>,
}

/// The feature of the tracker of `project`: its key is the Jira API token its worklogs, replies,
/// mentions, fields and edits are signed with.
pub fn tracker(project: &str) -> String {
    format!("tracker:{project}")
}

/// A feature as a sentence names it, or `None` when Flottille has no such feature.
pub fn feature_said(feature: &str) -> Option<String> {
    match feature.split_once(':')? {
        ("tracker", project) if crate::project::valid_name(project) => {
            Some(format!("The tracker of the project {project}"))
        }
        ("web", "brave") => Some("The web search".to_owned()),
        _ => None,
    }
}

/// Where the setting of a feature's key is, for the link that opens it: a project's Settings, at
/// one of its parts, or Settings' own page of a feature.
pub fn feature_setting(feature: &str) -> Option<Value> {
    match feature.split_once(':')? {
        ("tracker", project) if crate::project::valid_name(project) => {
            Some(json!({"project": project, "at": "tracker"}))
        }
        // Settings, Features, Web.
        ("web", "brave") => Some(json!({"at": "web"})),
        _ => None,
    }
}

/// What the daemon says of an entry asked for a feature's use (`worklog:<project>`): a feature's
/// key is set in its settings, not in the vault.
pub fn feature_use_refused(bound: &str) -> Option<String> {
    let project = bound.strip_prefix("worklog:")?;
    Some(format!(
        "the vault holds what is lent to agents and connections, and {bound} is a feature's own: \
         the tracker's key of the project {project} is set in the project's Settings, Tracker, \
         Key"
    ))
}

impl FeatureKey {
    /// As every client shows it: its metadata and its state, never its secret.
    pub fn to_json(&self) -> Value {
        json!({"feature": self.feature, "said": feature_said(&self.feature),
            "setting": feature_setting(&self.feature), "account": self.account,
            "state": if self.refused { "refused" } else { "set" },
            "updated_at": self.updated_at, "moved_from": self.moved_from,
            "made_from": self.made_from, "left": self.left})
    }
}

/// What the daemon says when the server of a connection asks to be signed in (a `401`), and the
/// part of what it says when the authorization server refused to refresh its tokens: the window
/// knows a sign-in is what is missing by them, and offers its button instead of a command.
pub const SIGN_IN_ASKED: &str = "the server asks to be signed in";
pub const SIGNED_OUT: &str = " is signed out (";

/// What the daemon says when a connection's server answers `401` to the secrets its vault entries
/// gave (a header, a query parameter, a cookie, basic authentication): the server refused what it
/// was given, which no sign-in changes. It names where each went and the entry, never the value.
pub const REFUSED_ENTRY: &str = "the server refused the request (401) with";

/// How the daemon begins what it says of a connection whose server did not start.
pub const NOT_STARTED: &str = "the connection could not start: ";

/// Whether what the daemon said is that the server refused the vault entries its requests carried:
/// by how it begins, so that a failure that only quotes it is none.
pub fn refused_entry(said: &str) -> bool {
    said.strip_prefix(NOT_STARTED)
        .unwrap_or(said)
        .starts_with(REFUSED_ENTRY)
}

/// Whether what the daemon said of a connection's server is that a sign-in is missing.
pub fn asks_sign_in(said: &str) -> bool {
    said.contains(SIGN_IN_ASKED) || said.contains(SIGNED_OUT)
}

/// A use as a sentence names it, or `None` when it is no use Flottille knows.
pub fn use_said(bound: &str) -> Option<String> {
    match bound.split_once(':')? {
        ("worklog", project) if !project.is_empty() => {
            Some(format!("the worklog of the project {project}"))
        }
        ("connection", name) if !name.is_empty() => Some(format!("the connection {name}")),
        ("file", file) => file
            .split_once('/')
            .filter(|(project, path)| !project.is_empty() && !path.is_empty())
            .map(|(project, path)| format!("the file {path} of the project {project}")),
        _ => None,
    }
}

/// What stops working when the entry a use reads is removed while that use still names it.
pub fn use_stops(bound: &str) -> Option<String> {
    match bound.split_once(':')? {
        ("worklog", project) if !project.is_empty() => Some(format!(
            "tickets log_time can no longer log time for the project {project}"
        )),
        ("connection", name) if !name.is_empty() => {
            Some(format!("the connection {name} can no longer start"))
        }
        ("file", file) => file.split_once('/').map(|(project, path)| {
            format!("a launch on another machine can no longer lay {path} of {project}")
        }),
        _ => None,
    }
}

/// Uses as a sentence names them, each as [`use_said`] does (its text when it is no use Flottille
/// knows), the last after `and`.
pub fn uses_said(uses: &[String]) -> String {
    let said: Vec<String> = uses
        .iter()
        .map(|bound| use_said(bound).unwrap_or_else(|| bound.clone()))
        .collect();
    match said.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

impl Entry {
    /// Whether the agents of `project` see it.
    pub fn seen_by(&self, project: &str) -> bool {
        self.project.as_deref().is_none_or(|own| own == project)
    }

    /// Whether `bound`, the use asking for it, may read it: one of the uses it is bound to, or any
    /// when it is bound to none. The refusal names all its uses, never its secret.
    pub fn usable_for(&self, bound: &str) -> Result<(), String> {
        if self.bound.is_empty() || self.bound.iter().any(|own| own == bound) {
            return Ok(());
        }
        Err(format!(
            "the vault entry {} is bound to {} and serves no other use",
            self.name,
            uses_said(&self.bound)
        ))
    }

    /// The use of a file it is bound to, if any: its secret is masked line by line.
    pub fn file_use(&self) -> Option<&str> {
        self.bound
            .iter()
            .map(String::as_str)
            .find(|bound| bound.starts_with("file:"))
    }

    /// As every client and tool shows it: its metadata, each field present.
    pub fn to_json(&self) -> Value {
        json!({"name": self.name, "description": self.description, "url": self.urls.first(),
            "urls": self.urls,
            "username": self.username, "project": self.project, "for": self.bound.first(),
            "uses": self.bound, "shared_from": self.shared_from, "group": self.group})
    }
}

/// Orders `entries` as every list of the vault shows them (#1762): every project's first, then
/// each project by name; within one, by group in alphabetical order, those with none last; then
/// by name.
pub fn listed_order(entries: &mut [Entry]) {
    entries.sort_by(|a, b| {
        let key = |entry: &Entry| {
            (
                entry.project.clone(),
                entry.group.is_none(),
                entry.group.as_ref().map(|group| group.to_lowercase()),
                entry.name.clone(),
            )
        };
        key(a).cmp(&key(b))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_entry_is_recognised_by_its_prefix_only() {
        let refused = format!(
            "the connection could not start: {REFUSED_ENTRY} the header Authorization from the \
             vault entry notes-token: check the entry's value"
        );
        assert!(refused_entry(&refused));
        assert!(refused_entry(&format!(
            "{REFUSED_ENTRY} the query parameter userToken from the vault entry notes-token"
        )));
        // A failure that only quotes it is no refusal of the entries.
        assert!(!refused_entry(&format!(
            "the connection could not start: the server said \"{REFUSED_ENTRY} nothing\""
        )));
        assert!(!refused_entry(&format!("it failed: {REFUSED_ENTRY} x")));
    }
}
