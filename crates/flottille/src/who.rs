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
        Ok((true, stdout, _)) => {
            // `--paginate` prints one array per page.
            let mut events = Vec::new();
            for page in serde_json::Deserializer::from_str(&stdout).into_iter::<Value>() {
                let page = page.map_err(|error| error.to_string())?;
                events.extend(page.as_array().cloned().unwrap_or_default());
            }
            Ok(events)
        }
        Ok((false, _, stderr)) => {
            let said = stderr.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
            Err(forge::masked(&said.chars().take(300).collect::<String>()))
        }
        Err(_) => Err("gh could not be run".into()),
    }
}

/// The actor of the newest event of `history` that says what `wanted` is, `me` being the account
/// the user is signed in as.
fn actor_of(history: &[Value], wanted: &Wanted, me: Option<&str>) -> Value {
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

/// Says who made each change of `events`, the events a round found of one item `number` of
/// `forge` (none when its source has no history to read): one read when some change is someone's.
pub async fn attribute(
    forge: Option<&Forge>,
    number: &str,
    me: Option<&str>,
    events: &mut [(&'static str, Value)],
) {
    let wanted = wanted(events);
    if wanted.is_empty() {
        return;
    }
    // Jira through `acli` and Bitbucket give none: no read, said so.
    let history = match forge {
        Some(forge @ Forge::GitHub { .. }) => match history(forge, number).await {
            Ok(history) => history,
            Err(why) => {
                eprintln!("flottille daemon: items: who changed #{number} not read: {why}");
                Vec::new()
            }
        },
        _ => Vec::new(),
    };
    for (at, wanted) in wanted {
        let actor = actor_of(&history, &wanted, me);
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

    fn event(name: &str, login: &str, kind: &str) -> Value {
        json!({"event": name, "actor": {"login": login, "type": kind}})
    }

    #[test]
    fn the_newest_event_that_says_the_change_names_its_actor() {
        let history = [
            event("closed", "alice", "User"),
            event("reopened", "bob", "User"),
            event("closed", "stale[bot]", "Bot"),
        ];
        let closing = wanted(&[("item.closed", json!({}))]);
        let actor = actor_of(&history, &closing[0].1, Some("ALICE"));
        assert_eq!(actor["name"], "stale[bot]");
        assert_eq!(actor["bot"], true);
        assert_eq!(actor["you"], false);
        assert_eq!(said(&actor, "forge").unwrap(), "by stale[bot] (a bot)");
    }

    #[test]
    fn an_assignment_is_the_event_that_names_the_one_assigned() {
        let mut assigned = event("assigned", "maya", "User");
        assigned["assignee"] = json!({"login": "alice"});
        let mut other = event("assigned", "zed", "User");
        other["assignee"] = json!({"login": "carol"});
        let history = [assigned, other];
        let change = wanted(&[(
            "item.changed",
            json!({"changes": {"assignees": {"from": [], "to": ["Alice"]}}}),
        )]);
        let actor = actor_of(&history, &change[0].1, None);
        assert_eq!(actor["name"], "maya");
    }

    #[test]
    fn no_event_that_says_it_is_no_one() {
        let closing = wanted(&[("item.closed", json!({}))]);
        let actor = actor_of(&[event("labeled", "zed", "User")], &closing[0].1, None);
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
}
