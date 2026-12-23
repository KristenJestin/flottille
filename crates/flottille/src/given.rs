//! What an edit of `forge` and `tickets` is given, told from what it leaves out (#2356,
//! `docs/tools.md`, "The forge"). A field left out, or `null`, stays as it is. One given empty is
//! done where it means something (a description emptied), else refused by its name; so is one the
//! edit does not take. None is dropped under an answer that says "was changed".

use serde_json::Value;

struct Edit {
    tool: &'static str,
    action: &'static str,
    /// What says where the edit goes, and the fields whose empty value is done, or refused in
    /// words of its own (`tickets::parts`).
    takes: &'static [&'static str],
    /// The fields that are never empty.
    filled: &'static [&'static str],
}

const EDITS: [Edit; 5] = [
    Edit {
        tool: "forge",
        action: "edit",
        takes: &[
            "workspace",
            "project",
            "repository",
            "number",
            "exception",
            "body",
            "draft",
        ],
        filled: &[
            "title",
            "base",
            "reviewers_add",
            "reviewers_remove",
            "labels_add",
            "labels_remove",
        ],
    },
    Edit {
        tool: "tickets",
        action: "edit",
        takes: &[
            "workspace",
            "in_project",
            "ticket",
            "exception",
            "body",
            "append",
            "replace",
            "with",
            "section",
            "remove_milestone",
        ],
        filled: &[
            "title",
            "labels",
            "remove_labels",
            "assignee",
            "assignees",
            "remove_assignees",
            "milestone",
            "parent",
            "sprint",
            "fields",
        ],
    },
    Edit {
        tool: "tickets",
        action: "comment_edit",
        takes: &["workspace", "in_project", "ticket", "comment"],
        filled: &["body"],
    },
    Edit {
        tool: "tickets",
        action: "milestone_edit",
        takes: &["workspace", "in_project", "milestone", "description"],
        filled: &["title", "due", "state"],
    },
    Edit {
        tool: "tickets",
        action: "worklog_edit",
        takes: &["workspace", "in_project", "ticket", "worklog"],
        filled: &["duration", "started", "comment"],
    },
];

fn edit_of(tool: &str, args: &Value) -> Option<&'static Edit> {
    EDITS
        .iter()
        .find(|edit| edit.tool == tool && args["action"] == edit.action)
}

/// The keys of `args` that say something: `null` is a key left out.
fn said(args: &Value) -> impl Iterator<Item = (&str, &Value)> {
    args.as_object()
        .into_iter()
        .flatten()
        .filter(|(key, value)| *key != "action" && !value.is_null())
        .map(|(key, value)| (key.as_str(), value))
}

fn blank(value: &Value) -> bool {
    match value {
        Value::String(text) => text.trim().is_empty(),
        // A blank name beside a real one is left out, as on a creation: it names nothing.
        Value::Array(list) => list.iter().all(blank),
        Value::Object(map) => map.is_empty(),
        _ => false,
    }
}

/// Why an edit that gives a field empty cannot be done: none for another call, and for a field
/// whose empty value is done.
pub(crate) fn empty(tool: &str, args: &Value) -> Option<String> {
    let edit = edit_of(tool, args)?;
    let (key, _) = said(args).find(|(key, value)| edit.filled.contains(key) && blank(value))?;
    Some(format!(
        "refused: {tool} {}: {key} is given empty: leave it out to keep it as it is, or say what it \
         becomes; nothing was written",
        edit.action
    ))
}

/// Why an edit given a field it does not take cannot be done: another action's, which would be
/// left aside without a word.
pub(crate) fn untaken(tool: &str, args: &Value) -> Option<String> {
    let edit = edit_of(tool, args)?;
    let (key, _) =
        said(args).find(|(key, _)| !edit.takes.contains(key) && !edit.filled.contains(key))?;
    Some(format!(
        "refused: {tool} {} takes no {key}; nothing was written",
        edit.action
    ))
}

/// How many characters of a description that was emptied are given back.
const FORMER: usize = 2_000;

/// The end of the answer of an edit that emptied a description: agents fill optional fields with
/// `""` by habit, and in Auto or Full nobody reads the card. `was` is what it held, when the call
/// had read it, so that it can be put back.
pub(crate) fn emptied(was: Option<&str>) -> String {
    let now = " Its description is empty now.";
    let Some(was) = was.map(str::trim).filter(|was| !was.is_empty()) else {
        return now.to_owned();
    };
    // Someone else's words, as those a read shows.
    crate::web::shown(was, crate::web::Source::Link);
    let was = crate::forge::masked(was);
    let cut = match was.chars().count() > FORMER {
        true => " (its first 2,000 characters)",
        false => "",
    };
    let was: String = was.chars().take(FORMER).collect();
    format!("{now} It was{cut}: {was}")
}
