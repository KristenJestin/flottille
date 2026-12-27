//! A list of the daemon read whole, page by page (`docs/protocol.md`, "What one answer holds"):
//! the same for the window, the phone and the command line, on any machine.

use serde_json::{Value, json};

/// What a list read by pages holds so far, and what to ask next.
pub struct Pages {
    method: String,
    params: Value,
    read: Value,
}

impl Pages {
    pub fn new(method: &str, mut params: Value) -> Pages {
        // The one list whose first answer, as a client of before is given it, is in an order that
        // moves when a session ends: its pages are asked for from the first on.
        if method == "agent.list" {
            params["cursor"] = json!("");
        }
        Pages {
            method: method.to_owned(),
            params,
            read: Value::Null,
        }
    }

    /// The parameters of the next request.
    pub fn params(&self) -> Value {
        self.params.clone()
    }

    /// Takes an answer: whether another page is to be asked for.
    pub fn add(&mut self, mut answer: Value) -> bool {
        let cursor = answer
            .as_object_mut()
            .and_then(|answer| answer.remove("cursor"))
            .filter(|cursor| cursor.is_string() && *cursor != self.params["cursor"]);
        let before = std::mem::take(&mut self.read);
        if let (Some(answer), Value::Object(before)) = (answer.as_object_mut(), before) {
            for (key, list) in before {
                let (Value::Array(mut list), Some(Value::Array(page))) =
                    (list, answer.get_mut(&key))
                else {
                    continue;
                };
                // The notifications come the newest page first, each oldest first.
                if self.method == "notifications.list" {
                    page.append(&mut list);
                } else {
                    list.append(page);
                    *page = list;
                }
            }
        }
        self.read = answer;
        match cursor {
            Some(cursor) if self.read["more"] == true => {
                self.params["cursor"] = cursor;
                true
            }
            _ => false,
        }
    }

    /// Takes a refusal: whether to ask again, as a daemon of a version before the pages is asked.
    pub fn refused(&mut self, why: &str) -> bool {
        self.read.is_null()
            && why.contains("unknown field `cursor`")
            && self
                .params
                .as_object_mut()
                .is_some_and(|params| params.remove("cursor").is_some())
    }

    /// Whether a page was read: a list that then fails is a part of what there is.
    pub fn begun(&self) -> bool {
        !self.read.is_null()
    }

    /// What was read: its `more` is true when the daemon could not give the rest.
    pub fn read(self) -> Value {
        self.read
    }
}

/// What a list holds, in a person's words.
pub fn named(method: &str) -> &'static str {
    match method {
        "project.list" => "projects",
        "workspace.list" => "workspaces",
        "agent.list" => "sessions",
        "approval.list" => "requests that wait for you",
        "vault.asks" => "vault entries asked of you",
        "run.list" => "running commands",
        "subscription.list" => "things the sessions wait for",
        "notifications.list" => "notifications",
        "bot.list" => "bots",
        "routine.list" => "routines",
        "document.list" => "documents",
        "agent.trees" => "sessions that need you",
        _ => "sessions' first messages",
    }
}

/// What is missing of a list whose rest its daemon cannot give, and what to do. Which ones it left
/// out depends on what it was asked: not said.
pub fn cut(method: &str) -> String {
    format!(
        "Some {} are not shown: the Flottille of that machine is too old to give them all. Update \
         it there to see them.",
        named(method)
    )
}

/// What is missing when a list could not be read, for `why`.
pub fn not_read(method: &str, why: &str) -> String {
    let why = why
        .strip_prefix(method)
        .and_then(|why| why.strip_prefix(": "))
        .unwrap_or(why);
    format!("The {} could not be read: {why}", named(method))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pages_of_a_list_are_put_together_in_their_order() {
        let mut pages = Pages::new("run.list", json!({}));
        assert_eq!(pages.params(), json!({}));
        assert!(pages.add(json!({"commands": [1, 2], "more": true, "cursor": "b"})));
        assert_eq!(pages.params(), json!({"cursor": "b"}));
        assert!(!pages.add(json!({"commands": [3], "more": false})));
        assert_eq!(pages.read(), json!({"commands": [1, 2, 3], "more": false}));

        let mut pages = Pages::new("notifications.list", json!({"limit": 9}));
        assert!(pages.add(json!({"notifications": [3, 4], "more": true, "cursor": "3"})));
        assert!(!pages.add(json!({"notifications": [1, 2], "more": false})));
        assert_eq!(pages.read()["notifications"], json!([1, 2, 3, 4]));
    }

    #[test]
    fn a_daemon_of_before_is_asked_once_more_and_its_list_stays_cut() {
        let mut pages = Pages::new("agent.list", json!({"live": true}));
        assert_eq!(pages.params(), json!({"live": true, "cursor": ""}));
        assert!(!pages.refused("the store is busy"));
        assert!(pages.refused("unknown field `cursor`, expected `project`"));
        assert_eq!(pages.params(), json!({"live": true}));
        assert!(!pages.refused("unknown field `cursor`"), "once");
        assert!(!pages.add(json!({"agents": [1], "more": true})));
        assert_eq!(pages.read(), json!({"agents": [1], "more": true}));
    }

    #[test]
    fn what_is_missing_names_no_method() {
        for method in ["agent.list", "run.list", "agent.show"] {
            assert!(!cut(method).contains(method));
            let said = not_read(method, &format!("{method}: its answer is too long"));
            assert!(!said.contains(method), "{said}");
        }
    }
}
