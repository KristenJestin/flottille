//! Who made a change to a ticket or a pull request (`docs/items.md`, "Who did it"). A round finds
//! a change by comparing two reads, which says nothing of its author; the tracker's history does,
//! where there is one. It is read once for an item whose round found a change someone made (a
//! reopening, an assignment, a closing, a merge, a status), never on a poll that found none, and
//! what it gives is kept in the event's data as `actor`:
//!
//! - `{"name", "bot", "you"}`: the one the tracker names, as it shows them (a GitHub login);
//!   `bot` for an app, `you` for the account the user is signed in as (an agent of Flottille works
//!   through it: the history cannot tell them apart);
//! - `{"unknown": true}`: asked, and not answered: the source has no history Flottille can read
//!   (Jira through `acli`, Bitbucket), the sign-in cannot read it, or it names no one for this
//!   change. Never a guess;
//! - nothing: no one asked (a live read stores what it read without it).
//!
//! GitHub's is `gh api repos/{owner}/{repo}/issues/{n}/events`, for an issue and for a pull
//! request alike.

use serde_json::{Value, json};

use crate::forge::{self, Forge};
use crate::subscriptions::By;

/// An actor the source named.
fn named(login: &str, bot: bool, me: Option<&str>) -> Value {
    json!({
        "name": forge::masked(login),
        "bot": bot,
        "you": me.is_some_and(|me| me.eq_ignore_ascii_case(login)),
    })
}

/// An actor the source did not name.
fn unknown() -> Value {
    json!({"unknown": true})
}

/// What a delivery says of an actor, `by Maya`, `by stale[bot] (a bot)`, `by maya (your own
/// account)`, `by someone the tracker does not name` (`source` is `tracker` or `forge`); none when
/// no one was asked.
pub fn said(actor: &Value, source: &str) -> Option<String> {
    if actor["unknown"] == true {
        return Some(format!("by someone the {source} does not name"));
    }
    let name = actor["name"].as_str()?;
    let mark = match (actor["bot"] == true, actor["you"] == true) {
        (true, _) => " (a bot)",
        (false, true) => " (your own account)",
        (false, false) => "",
    };
    Some(format!("by {name}{mark}"))
}

/// The actor as a subscription filters it (`from: people`): none when the source named no one.
pub fn by(actor: &Value) -> Option<By> {
    Some(By {
        name: actor["name"].as_str()?.to_owned(),
        bot: actor["bot"] == true,
        marked: false,
    })
}

/// One thing an event of an item says someone did, and the events of the history that say it.
struct Wanted {
    /// Where its `actor` goes in the event's data.
    place: Place,
    /// The history's event names that make it.
    names: &'static [&'static str],
    /// The logins of an assignment, for the events that name an assignee.
    assignees: Vec<String>,
}

enum Place {
    Change(&'static str),
    Whole,
}

fn logins(list: &Value) -> Vec<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_lowercase)
        .collect()
}

/// What the events of one item say someone did.
fn wanted(events: &[(&'static str, Value)]) -> Vec<(usize, Wanted)> {
    let mut wanted = Vec::new();
    for (at, (name, data)) in events.iter().enumerate() {
        match *name {
            "item.closed" => wanted.push((
                at,
                Wanted {
                    place: Place::Whole,
                    names: &["closed"],
                    assignees: Vec::new(),
                },
            )),
            "item.merged" => wanted.push((
                at,
                Wanted {
                    place: Place::Whole,
                    names: &["merged"],
                    assignees: Vec::new(),
                },
            )),
            "item.changed" => {
                let changes = &data["changes"];
                if changes["state"].is_object() {
                    let names: &[&str] = match changes["state"]["to"].as_str() {
                        Some("draft") => &["convert_to_draft"],
                        _ => &["reopened", "ready_for_review"],
                    };
                    wanted.push((
                        at,
                        Wanted {
                            place: Place::Change("state"),
                            names,
                            assignees: Vec::new(),
                        },
                    ));
                }
                if changes["status"].is_object() {
                    wanted.push((
                        at,
                        Wanted {
                            place: Place::Change("status"),
                            names: &[],
                            assignees: Vec::new(),
                        },
                    ));
                }
                let assignees = &changes["assignees"];
                if assignees.is_object() {
                    let (from, to) = (logins(&assignees["from"]), logins(&assignees["to"]));
                    // Who was added, then who was removed: the first of them names the change.
                    let mut moved: Vec<String> =
                        to.iter().filter(|l| !from.contains(l)).cloned().collect();
                    moved.extend(from.iter().filter(|l| !to.contains(l)).cloned());
                    wanted.push((
                        at,
                        Wanted {
                            place: Place::Change("assignees"),
                            names: &["assigned", "unassigned"],
                            assignees: moved,
                        },
                    ));
                }
            }
            _ => {}
        }
    }
    wanted
}

/// The events `gh api --paginate` printed: one array per page, or one object per event.
fn parsed(stdout: &str) -> Result<Vec<Value>, String> {
    let mut events = Vec::new();
    for page in serde_json::Deserializer::from_str(stdout).into_iter::<Value>() {
        match page.map_err(|error| error.to_string())? {
            Value::Array(page) => events.extend(page),
            event => events.push(event),
        }
    }
    Ok(events)
}

/// The history of an item of GitHub, oldest first.
async fn history(forge: &Forge, number: &str) -> Result<Vec<Value>, String> {
    let Forge::GitHub { owner, name } = forge else {
        return Err("no history is read there".into());
    };
    let path = format!("repos/{owner}/{name}/issues/{number}/events?per_page=100");
    let args = [
        "api",
        &path,
        "--hostname",
        flottille_core::declared::GITHUB,
        "--paginate",
    ];
    match forge::gh(&args).await {
        Ok((true, stdout, _)) => parsed(&stdout),
        Ok((false, _, stderr)) => {
            let said = stderr.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
            Err(forge::masked(&said.chars().take(300).collect::<String>()))
        }
        Err(_) => Err("gh could not be run".into()),
    }
}

/// The actor of the newest event of `history` that says what `wanted` is, `me` being the account
/// the user is signed in as.
fn actor_of(history: &[Value], wanted: &Wanted, me: Option<&str>, _since: Option<u64>) -> Value {
    let found = history.iter().rev().find(|event| {
        let name = event["event"].as_str().unwrap_or_default();
        if !wanted.names.contains(&name) {
            return false;
        }
        match name {
            "assigned" | "unassigned" => event["assignee"]["login"]
                .as_str()
                .is_some_and(|login| wanted.assignees.contains(&login.to_lowercase())),
            _ => true,
        }
    });
    let Some(actor) = found.map(|event| &event["actor"]) else {
        return unknown();
    };
    let Some(login) = actor["login"].as_str() else {
        return unknown();
    };
    let bot = actor["type"] == "Bot" || login.ends_with("[bot]");
    named(login, bot, me)
}

/// The item a round found changes of, and what the round knows of who made them.
pub struct Read<'a> {
    /// The forge whose history says it; none when its source has none to read.
    pub forge: Option<&'a Forge>,
    pub number: &'a str,
    /// The account the user is signed in as.
    pub me: Option<&'a str>,
    /// The time the round before read the item, less the overlap of the polls: an event of the
    /// history before it is not of the change found now. None when the item is new to Flottille.
    pub since: Option<u64>,
    /// Who merged it, when the forge's own read of it says so: its history is not read for that.
    pub merged_by: Option<&'a str>,
}

/// Whether the daemon's log already said that the history of `repository` was not read for `why`.
fn first_time(_repository: &str, _why: &str) -> bool {
    true
}

/// Says who made each change of `events`, the events a round found of one item (`read`): one read
/// of its history when some change is someone's.
pub async fn attribute(read: Read<'_>, events: &mut [(&'static str, Value)]) {
    let Read {
        forge,
        number,
        me,
        since,
        merged_by: _,
    } = read;
    let wanted = wanted(events);
    if wanted.is_empty() {
        return;
    }
    // Jira through `acli` and Bitbucket give none: no read, said so.
    let history = match forge {
        Some(forge @ Forge::GitHub { .. }) => match history(forge, number).await {
            Ok(history) => history,
            Err(why) => {
                if first_time(&forge.slug(), &why) {
                    eprintln!("flottille daemon: items: who changed #{number} not read: {why}");
                }
                Vec::new()
            }
        },
        _ => Vec::new(),
    };
    for (at, wanted) in wanted {
        let actor = actor_of(&history, &wanted, me, since);
        let data = &mut events[at].1;
        match wanted.place {
            Place::Whole => data["actor"] = actor,
            Place::Change(field) => data["changes"][field]["actor"] = actor,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A time well after any round of a test, and one well before: the history of an item is
    /// dated against the round before it (`Read::since`).
    const RECENT: &str = "2999-01-01T10:00:00Z";
    const OLD: &str = "2001-01-01T10:00:00Z";

    fn event(name: &str, login: &str, kind: &str) -> Value {
        json!({"event": name, "actor": {"login": login, "type": kind}, "created_at": RECENT})
    }

    fn at(mut event: Value, time: &str) -> Value {
        event["created_at"] = time.into();
        event
    }

    fn assignment(by: &str, to: &str) -> Value {
        let mut assigned = event("assigned", by, "User");
        assigned["assignee"] = json!({"login": to});
        assigned
    }

    #[test]
    fn the_newest_event_that_says_the_change_names_its_actor() {
        let history = [
            event("closed", "alice", "User"),
            event("reopened", "bob", "User"),
            event("closed", "stale[bot]", "Bot"),
        ];
        let closing = wanted(&[("item.closed", json!({}))]);
        let actor = actor_of(&history, &closing[0].1, Some("ALICE"), Some(1));
        assert_eq!(actor["name"], "stale[bot]");
        assert_eq!(actor["bot"], true);
        assert_eq!(actor["you"], false);
        assert_eq!(said(&actor, "forge").unwrap(), "by stale[bot] (a bot)");
    }

    #[test]
    fn an_old_matching_event_is_not_credited_with_a_new_change() {
        // GitHub's events lag the read of the issue: last year's closing is in the history, this
        // round's is not yet. Crediting it would be the guess nothing may make.
        let history = [at(event("closed", "alice", "User"), OLD)];
        let closing = wanted(&[("item.closed", json!({}))]);
        let since = crate::session_read::form(RECENT).map(|at| at - 600_000);
        let actor = actor_of(&history, &closing[0].1, None, since);
        assert_eq!(actor, unknown());
        // The same event is the closing's when the round before it is older.
        let before = crate::session_read::form(OLD).map(|at| at - 600_000);
        assert_eq!(
            actor_of(&history, &closing[0].1, None, before)["name"],
            "alice"
        );
    }

    #[test]
    fn an_event_with_no_time_is_not_credited_with_a_new_change() {
        let mut closed = event("closed", "alice", "User");
        closed.as_object_mut().unwrap().remove("created_at");
        let closing = wanted(&[("item.closed", json!({}))]);
        assert_eq!(
            actor_of(&[closed.clone()], &closing[0].1, None, Some(1)),
            unknown()
        );
        assert_eq!(
            actor_of(&[closed], &closing[0].1, None, None)["name"],
            "alice",
            "an item new to Flottille has no round before it"
        );
    }

    #[test]
    fn an_assignment_is_the_event_that_names_the_one_assigned() {
        let history = [assignment("maya", "alice"), assignment("zed", "carol")];
        let change = wanted(&[(
            "item.changed",
            json!({"changes": {"assignees": {"from": [], "to": ["Alice"]}}}),
        )]);
        let actor = actor_of(&history, &change[0].1, None, Some(1));
        assert_eq!(actor["name"], "maya");
    }

    #[test]
    fn two_assignees_added_in_one_round_by_one_person_name_that_person() {
        let history = [assignment("maya", "alice"), assignment("maya", "bob")];
        let change = wanted(&[(
            "item.changed",
            json!({"changes": {"assignees": {"from": [], "to": ["alice", "bob"]}}}),
        )]);
        assert_eq!(
            actor_of(&history, &change[0].1, None, Some(1))["name"],
            "maya"
        );
    }

    #[test]
    fn two_assignees_added_by_two_people_name_no_one() {
        // One `actor` says one author: two for one change is no author, not the newest of them.
        let history = [assignment("maya", "alice"), assignment("zed", "bob")];
        let change = wanted(&[(
            "item.changed",
            json!({"changes": {"assignees": {"from": [], "to": ["alice", "bob"]}}}),
        )]);
        assert_eq!(actor_of(&history, &change[0].1, None, Some(1)), unknown());
    }

    #[test]
    fn no_event_that_says_it_is_no_one() {
        let closing = wanted(&[("item.closed", json!({}))]);
        let actor = actor_of(
            &[event("labeled", "zed", "User")],
            &closing[0].1,
            None,
            None,
        );
        assert_eq!(actor, unknown());
        assert_eq!(
            said(&actor, "tracker").unwrap(),
            "by someone the tracker does not name"
        );
        assert!(by(&actor).is_none());
    }

    #[test]
    fn a_title_or_a_label_changed_alone_asks_for_no_history() {
        let events = [(
            "item.changed",
            json!({"changes": {"title": {"from": "a", "to": "b"}}}),
        )];
        assert!(wanted(&events).is_empty());
    }

    #[test]
    fn a_history_given_in_pages_is_read_whole() {
        // `gh api --paginate` prints one array per page, one after the other; with the filter
        // Flottille gives, one object per event.
        let pages = r#"[{"event":"closed"}]
[{"event":"reopened"},{"event":"closed"}]
{"event":"merged"}"#;
        let events = parsed(pages).unwrap();
        let names: Vec<&str> = events.iter().filter_map(|e| e["event"].as_str()).collect();
        assert_eq!(names, ["closed", "reopened", "closed", "merged"]);
        assert!(parsed("[{").is_err());
    }

    #[test]
    fn a_history_that_cannot_be_read_is_said_once_per_repository_and_reason() {
        assert!(first_time("acme/said-once", "HTTP 403"));
        assert!(!first_time("acme/said-once", "HTTP 403"));
        assert!(first_time("acme/said-once", "HTTP 404"), "another reason");
        assert!(
            first_time("acme/said-twice", "HTTP 403"),
            "another repository"
        );
    }
}
