//! What a project's routines hold for the user (#1893, `docs/design.md`, "Routines"): its runs
//! under way and its results not opened, and whether a session is a routine's run. One function
//! for every client, the window and the phone alike, from what the daemon answers.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What a project's routines hold for the user (#1893): its runs under way, and its results with
/// something to say that were not opened. The sidebar's and the phone's group of the project
/// says it while there is one of either, in these words, one function for every client.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waiting {
    pub running: u64,
    pub results: u64,
}

impl Waiting {
    /// `Routines · 1 running · 2 results`; none when nothing runs and every result was opened:
    /// no group then, and never a "0".
    pub fn said(&self) -> Option<String> {
        let mut parts = vec!["Routines".to_owned()];
        if self.running > 0 {
            parts.push(format!("{} running", self.running));
        }
        match self.results {
            0 => {}
            1 => parts.push("1 result".to_owned()),
            n => parts.push(format!("{n} results")),
        }
        (parts.len() > 1).then(|| parts.join(" · "))
    }

    pub fn is_empty(&self) -> bool {
        self.running == 0 && self.results == 0
    }
}

/// What the routines of each project hold, from `routine.list`'s answer (`{"routines"}`, each
/// with its `project`, `running` and `unread`), by project: one whose routines hold nothing is not
/// in it. One run of a routine is under way at a time: `running` is the daemon's word for it,
/// never the outcome of the last run, which a skip during a run replaces.
pub fn waiting(list: &Value) -> std::collections::BTreeMap<String, Waiting> {
    let mut by_project = std::collections::BTreeMap::<String, Waiting>::new();
    for routine in list["routines"].as_array().into_iter().flatten() {
        let Some(project) = routine["project"].as_str() else {
            continue;
        };
        let held = Waiting {
            running: u64::from(routine["running"] == true),
            results: routine["unread"].as_u64().unwrap_or_default(),
        };
        if !held.is_empty() {
            let waiting = by_project.entry(project.to_owned()).or_default();
            waiting.running += held.running;
            waiting.results += held.results;
        }
    }
    by_project
}

/// Whether a session, as `agent.list` or `agent.created` gives it, is a routine's run the user
/// did not write to: it lives in its project's Routines tab, no row of the user's sessions. One
/// that needs the user is a row all the same, as any session that does (the caller knows).
pub fn is_run(agent: &Value) -> bool {
    agent["routine"]
        .as_str()
        .is_some_and(|routine| !routine.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_project_s_routines_say_what_runs_and_the_results_not_opened() {
        let list = json!({"routines": [
            {"project": "app", "unread": 1, "running": false, "last": {"outcome": "something"}},
            // A skip came after the run that still goes: the daemon says it runs.
            {"project": "app", "unread": 0, "running": true, "last": {"outcome": "skipped"}},
            {"project": "app", "unread": 2, "running": false, "last": {"outcome": "nothing"}},
            {"project": "api", "unread": 0, "running": false, "last": {"outcome": "nothing"}},
            {"project": "web", "unread": 0, "last": null},
        ]});
        let waiting = waiting(&list);
        assert_eq!(
            waiting.get("app"),
            Some(&Waiting {
                running: 1,
                results: 3
            })
        );
        assert_eq!(waiting.len(), 1, "nothing held, no group: {waiting:?}");
        assert_eq!(
            waiting["app"].said().as_deref(),
            Some("Routines · 1 running · 3 results")
        );
    }

    #[test]
    fn the_group_says_only_what_it_holds_and_is_gone_with_nothing() {
        let said = |running, results| Waiting { running, results }.said();
        assert_eq!(said(1, 0).as_deref(), Some("Routines · 1 running"));
        assert_eq!(said(0, 1).as_deref(), Some("Routines · 1 result"));
        assert_eq!(said(0, 0), None, "no empty group, no 0");
    }

    #[test]
    fn a_run_is_a_session_its_routine_holds() {
        assert!(is_run(&json!({"id": "a1", "routine": "r1"})));
        assert!(!is_run(&json!({"id": "a1", "routine": null})));
        assert!(
            !is_run(&json!({"id": "a1"})),
            "a daemon of before says none"
        );
    }
}
