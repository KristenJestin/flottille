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

use std::collections::BTreeSet;
use std::sync::Mutex;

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

/// What of the history is kept, one object an event, so that a long history is not carried whole:
/// the events that say who made a change, with the fields `actor_of` reads.
const KEEP: &str = r#".[] | select(.event == "closed" or .event == "reopened" or .event == "merged" or .event == "assigned" or .event == "unassigned" or .event == "ready_for_review" or .event == "convert_to_draft") | {event, created_at, actor: {login: .actor.login, type: .actor.type}, assignee: {login: .assignee.login}}"#;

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
        "--jq",
        KEEP,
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

/// The login of the actor of an event of the history.
fn login_of(event: &Value) -> Option<&str> {
    event["actor"]["login"].as_str()
}

/// Whether `event` is of the change found now: at or after `since`. One with no time cannot be
/// told from last year's, so it is not.
fn recent(event: &Value, since: Option<u64>) -> bool {
    since.is_none_or(|since| {
        event["created_at"]
            .as_str()
            .and_then(crate::session_read::form)
            .is_some_and(|at| at >= since)
    })
}

/// The actor of the newest event of `history` that says what `wanted` is and is of the change
/// found now (`since`), `me` being the account the user is signed in as. A change of several
/// assignees is one person's or no one's: when two made it, no author is named.
fn actor_of(history: &[Value], wanted: &Wanted, me: Option<&str>, since: Option<u64>) -> Value {
    let saying = |event: &&Value| {
        let name = event["event"].as_str().unwrap_or_default();
        wanted.names.contains(&name) && recent(event, since)
    };
    let newest = |assignee: Option<&str>| {
        history
            .iter()
            .rev()
            .filter(saying)
            .find(|event| match assignee {
                Some(login) => event["assignee"]["login"]
                    .as_str()
                    .is_some_and(|got| got.eq_ignore_ascii_case(login)),
                None => true,
            })
    };
    let found: Vec<Option<&Value>> = match wanted.assignees.is_empty() {
        true => vec![newest(None)],
        false => wanted
            .assignees
            .iter()
            .map(|login| newest(Some(login)))
            .collect(),
    };
    let mut logins = found.iter().map(|event| event.and_then(|e| login_of(e)));
    let Some(Some(login)) = logins.next() else {
        return unknown();
    };
    if logins.any(|other| other.is_none_or(|other| !other.eq_ignore_ascii_case(login))) {
        return unknown();
    }
    let bot =
        found[0].is_some_and(|event| event["actor"]["type"] == "Bot") || login.ends_with("[bot]");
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

/// Whether `why` was not yet said for `repository`: a failed read is said once per repository and
/// reason, not at every round (as `forge::closing` says its own).
fn first_time(repository: &str, why: &str) -> bool {
    static SAID: Mutex<BTreeSet<(String, String)>> = Mutex::new(BTreeSet::new());
    SAID.lock()
        .unwrap()
        .insert((repository.to_owned(), why.to_owned()))
}

/// Says who made each change of `events`, the events a round found of one item (`read`): one read
/// of its history when some change is someone's and the forge's own read did not say it.
pub async fn attribute(read: Read<'_>, events: &mut [(&'static str, Value)]) {
    let Read {
        forge,
        number,
        me,
        since,
        merged_by,
    } = read;
    let wanted = wanted(events);
    // `gh pr view` names the merger, as the events would: no read for a merge alone.
    let merger = merged_by.map(|login| match login.strip_prefix("app/") {
        Some(app) => named(&format!("{app}[bot]"), true, me),
        None => named(login, login.ends_with("[bot]"), me),
    });
    let said_by_forge = |wanted: &Wanted| merger.is_some() && wanted.names == ["merged"];
    if wanted.iter().all(|(_, wanted)| said_by_forge(wanted)) {
        // Nothing to read: none changed, or the merge is all that did.
    } else if let Some(forge @ Forge::GitHub { .. }) = forge {
        match history(forge, number).await {
            Ok(history) => {
                return write(
                    wanted,
                    events,
                    |wanted| actor_of(&history, wanted, me, since),
                    merger,
                );
            }
            Err(why) => {
                if first_time(&forge.slug(), &why) {
                    eprintln!("flottille daemon: items: who changed #{number} not read: {why}");
                }
            }
        }
    }
    // Jira through `acli` and Bitbucket give no history: no read, said so.
    write(wanted, events, |_| unknown(), merger);
}

/// Puts the actor of each wanted change in its event: the merger the forge named for a merge,
/// else what `actor` says.
fn write(
    wanted: Vec<(usize, Wanted)>,
    events: &mut [(&'static str, Value)],
    actor: impl Fn(&Wanted) -> Value,
    merger: Option<Value>,
) {
    for (at, wanted) in wanted {
        let actor = match &merger {
            Some(merger) if wanted.names == ["merged"] => merger.clone(),
            _ => actor(&wanted),
        };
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
