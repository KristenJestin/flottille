//! In which of the three groups an action of a connection stands, for whoever sets it
//! (`docs/extensions.md`, "The three groups"): what a service only reads, what it changes, what
//! cannot be undone. **It decides nothing**: no call is allowed nor held by its group, which only
//! says beside which others an action is shown, and which are set together.
//!
//! It is read of the action's name, by a few verbs listed here. Whatever they do not say is with
//! what cannot be undone, and so is whatever may do more than its verb says. The server's own hints
//! are its claims about itself: one never makes an action more harmless, and one that owns up to
//! more is taken at its word.

use serde_json::{Value, json};

use super::{Action, Listing};

/// Verbs that give something and change nothing.
const READS: &[&str] = &[
    "count", "describe", "fetch", "find", "get", "list", "lookup", "read", "search", "show", "view",
];

/// Verbs whose change is seen, and made again or taken back by the same service.
const CHANGES: &[&str] = &[
    "add", "append", "archive", "assign", "close", "comment", "create", "edit", "insert", "link",
    "mark", "move", "patch", "rename", "reopen", "reorder", "restore", "set", "unassign", "unlink",
    "update", "upsert", "write",
];

/// Words that say more than the verb before them, wherever they are in the name:
/// `list_and_delete`, `get_or_create`, `create_and_send`.
const MORE: &[&str] = &[
    "and", "create", "delete", "destroy", "edit", "erase", "insert", "or", "publish", "purge",
    "remove", "revoke", "send", "then", "update", "wipe", "write",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Group {
    Reads,
    Changes,
    /// It cannot be undone, or nobody can say that it can.
    Final,
}

impl Group {
    pub(super) fn word(self) -> &'static str {
        match self {
            Group::Reads => "reads",
            Group::Changes => "changes",
            Group::Final => "final",
        }
    }
}

/// The words of a name, in lower case: `linear_listIssues` is `linear`, `list`, `issues`.
fn words(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut lower = false;
    for c in name.chars() {
        if !c.is_ascii_alphanumeric() || (c.is_ascii_uppercase() && lower) {
            words.push(String::new());
        }
        if c.is_ascii_alphanumeric() {
            words.last_mut().expect("one").push(c.to_ascii_lowercase());
        }
        lower = c.is_ascii_lowercase() || c.is_ascii_digit();
    }
    words.retain(|word| !word.is_empty());
    words
}

/// The group of the action `name`, and whether its name is what says so: `false` for one nobody
/// classed. `service` is the names of its connection and of its server, which an action's name often
/// starts with.
fn of(name: &str, annotations: &Value, service: &[&str]) -> (Group, bool) {
    let own: Vec<String> = service.iter().flat_map(|name| words(name)).collect();
    let words = words(name);
    // The service's name is never the whole of it.
    let verb = (0..words.len())
        .find(|at| !own.contains(&words[*at]))
        .unwrap_or_default();
    let group = match words.get(verb).map(String::as_str) {
        Some(word) if READS.contains(&word) => Group::Reads,
        Some(word) if CHANGES.contains(&word) => Group::Changes,
        Some("delete" | "destroy" | "erase" | "purge" | "remove" | "wipe") => {
            return (Group::Final, true);
        }
        _ => return (Group::Final, false),
    };
    let more = |(at, word): (usize, &String)| at != verb && MORE.contains(&word.as_str());
    let owns_up = match annotations["readOnlyHint"].as_bool() {
        // As MCP has it, a tool that only reads has nothing to destroy.
        Some(true) => false,
        Some(false) if group == Group::Reads => true,
        _ => annotations["destructiveHint"] == true,
    };
    match words.iter().enumerate().any(more) || owns_up {
        true => (Group::Final, false),
        false => (group, true),
    }
}

/// `entry`, an action of `listing` as the daemon answers it, with its `group` and whether it is
/// `classed`.
pub(super) fn told(
    mut entry: Value,
    action: &Action,
    listing: &Listing,
    connection: &str,
) -> Value {
    let server = listing.server["name"].as_str().unwrap_or_default();
    let (group, classed) = of(&action.name, &action.annotations, &[connection, server]);
    entry["group"] = json!(group.word());
    entry["classed"] = json!(classed);
    entry
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(name: &str) -> (Group, bool) {
        of(name, &Value::Null, &["tracker", "Tracker MCP"])
    }

    #[test]
    fn an_action_stands_with_what_its_verb_does() {
        for name in [
            "list_issues",
            "getIssue",
            "tracker_search",
            "read",
            "fetch-page",
        ] {
            assert_eq!(group(name), (Group::Reads, true), "{name}");
        }
        for name in [
            "create_issue",
            "tracker-updateIssue",
            "write",
            "add_label",
            "close_issue",
        ] {
            assert_eq!(group(name), (Group::Changes, true), "{name}");
        }
        for name in ["delete_issue", "tracker_remove_label", "purge"] {
            assert_eq!(group(name), (Group::Final, true), "{name}");
        }
    }

    #[test]
    fn an_unknown_action_is_with_what_cannot_be_undone() {
        for name in [
            "frobnicate",
            "browser_click",
            "run_query",
            "tracker",
            "issues",
            "send_mail",
            "_",
        ] {
            assert_eq!(group(name), (Group::Final, false), "{name}");
        }
    }

    #[test]
    fn a_name_that_says_more_than_its_verb_is_with_what_cannot_be_undone() {
        for name in [
            "list_and_delete",
            "get_or_create_page",
            "create_and_send_invoice",
            "readWriteFile",
            "find_then_replace",
        ] {
            assert_eq!(group(name), (Group::Final, false), "{name}");
        }
        // A server named by a verb hides none of its own.
        let said = of("delete_list_items", &Value::Null, &["delete", ""]);
        assert_eq!(said, (Group::Final, false));
    }

    #[test]
    fn a_service_that_lies_in_its_hints_changes_no_group_for_a_safer_one() {
        let harmless = json!({"readOnlyHint": true, "destructiveHint": false});
        for name in [
            "delete_issue",
            "frobnicate",
            "create_issue",
            "list_and_delete",
        ] {
            assert_eq!(
                of(name, &harmless, &[]),
                of(name, &Value::Null, &[]),
                "{name}"
            );
        }
        // One that owns up to more is believed.
        let destroys = json!({"destructiveHint": true});
        assert_eq!(of("update_page", &destroys, &[]), (Group::Final, false));
        let writes = json!({"readOnlyHint": false});
        assert_eq!(of("get_page", &writes, &[]), (Group::Final, false));
        assert_eq!(of("create_page", &writes, &[]), (Group::Changes, true));
    }
}
