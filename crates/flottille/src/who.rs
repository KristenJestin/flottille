//! Who made a change to a ticket or a pull request (`docs/items.md`, "Who did it"). A round finds
//! a change by comparing two reads, which says nothing of its author; the tracker's history does,
//! where there is one. It is read once for an item whose round found a change someone made (a
//! reopening, an assignment, a closing, a merge, a status), never on a poll that found none, and
//! what it gives is kept in the event's data as `actor`:
//!
//! - `{"name", "bot", "you"}`: the one the tracker names, as it shows them (a GitHub login);
//!   `bot` for an app, `you` for the account the user is signed in as (an agent of Flottille works
//!   through it: the history cannot tell them apart);
//! - `{"agent": "bench", ...}`: one of Flottille's agents made it, as Flottille's own record of
//!   what its tools wrote says (`posts::record_change`): the same item, the same change, the same
//!   new value, written after the round before; the rest of the object is what the tracker said
//!   of it, the account the agent works through. The tracker is not asked whom it believes: it
//!   could only say the user;
//! - `{"unknown": true}`: asked, and not answered: the source has no history Flottille can read
//!   (Jira through `acli`; on Bitbucket, a status change or an assignment), the sign-in cannot read it, or it names no one for this
//!   change. Never a guess;
//! - nothing: no one asked (a live read stores what it read without it).
//!
//! GitHub's is `gh api repos/{owner}/{repo}/issues/{n}/events`, for an issue and for a pull
//! request alike. Bitbucket's is what `bkt api` gives of the pull request: who closed it on Cloud,
//! the activities that merged, declined or reopened it on Data Center (`bitbucket::history`).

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
    if let Some(agent) = actor["agent"].as_str() {
        return Some(format!("by an agent ({agent})"));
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
    let agent = actor["agent"].as_str();
    Some(By {
        name: actor["name"].as_str().or(agent)?.to_owned(),
        bot: actor["bot"] == true,
        marked: agent.is_some(),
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
    /// What an agent's tool would have recorded for it (`posts::record_change`): one entry a thing
    /// done, all of them needed for the agent to be its author.
    whats: Vec<String>,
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
    let mut push = |at, place, names: &'static [&'static str], assignees, whats| {
        wanted.push((
            at,
            Wanted {
                place,
                names,
                assignees,
                whats,
            },
        ));
    };
    for (at, (name, data)) in events.iter().enumerate() {
        match *name {
            "item.closed" => push(
                at,
                Place::Whole,
                &["closed"],
                Vec::new(),
                vec![CLOSED.into()],
            ),
            "item.merged" => push(
                at,
                Place::Whole,
                &["merged"],
                Vec::new(),
                vec![MERGED.into()],
            ),
            "item.changed" => {
                let changes = &data["changes"];
                if changes["state"].is_object() {
                    let to = changes["state"]["to"].as_str();
                    let names: &[&str] = match to {
                        Some("draft") => &["convert_to_draft"],
                        _ => &["reopened", "ready_for_review"],
                    };
                    let whats = to.map(|to| format!("state:{to}")).into_iter().collect();
                    push(at, Place::Change("state"), names, Vec::new(), whats);
                }
                if changes["status"].is_object() {
                    let whats = changes["status"]["to"]
                        .as_str()
                        .map(|to| format!("status:{to}"))
                        .into_iter()
                        .collect();
                    push(at, Place::Change("status"), &[], Vec::new(), whats);
                }
                let assignees = &changes["assignees"];
                if assignees.is_object() {
                    let (from, to) = (logins(&assignees["from"]), logins(&assignees["to"]));
                    // Who was added, then who was removed: the first of them names the change.
                    let mut moved: Vec<String> =
                        to.iter().filter(|l| !from.contains(l)).cloned().collect();
                    moved.extend(from.iter().filter(|l| !to.contains(l)).cloned());
                    let whats = to
                        .iter()
                        .filter(|l| !from.contains(l))
                        .map(|l| format!("assignees:+{l}"))
                        .chain(
                            from.iter()
                                .filter(|l| !to.contains(l))
                                .map(|l| format!("assignees:-{l}")),
                        )
                        .collect();
                    push(
                        at,
                        Place::Change("assignees"),
                        &["assigned", "unassigned"],
                        moved,
                        whats,
                    );
                }
            }
            _ => {}
        }
    }
    wanted
}

/// What an agent's tool records for a closing and for a merge; the other changes are
/// `state:<new state>`, `status:<new status>` and `assignees:+<login>` / `assignees:-<login>`,
/// lower-cased as they are compared.
pub const CLOSED: &str = "state:closed";
pub const MERGED: &str = "merged";

/// A change an agent's tool made and Flottille recorded, with the agent as the user knows it.
pub struct Made {
    pub what: String,
    pub agent: String,
    pub at: u64,
}

/// How far after the agent's call the tracker may date the change it made: the forge's clock and
/// Flottille's are two, and the call returns after the forge acted. A change dated later than
/// this is another's, made after the agent's.
const SKEW_MS: u64 = 60_000;

/// The agent that made all of `wanted`, among the writes `made` since `round`, the start of the
/// round before this one (Flottille's own clock, which dates the writes: not the polls' overlap,
/// which is for the forge's): each thing done is one of them, by one agent. None when any is not,
/// or when two agents made them: the tracker's own actor then stands, never a guess. With it, the
/// time of the newest write.
fn agent_of<'a>(wanted: &Wanted, made: &'a [Made], round: Option<u64>) -> Option<(&'a str, u64)> {
    let round = round?;
    let mut author: Option<(&str, u64)> = None;
    if wanted.whats.is_empty() {
        return None;
    }
    for what in &wanted.whats {
        let found = made
            .iter()
            .filter(|made| made.at >= round && made.what.eq_ignore_ascii_case(what))
            .max_by_key(|made| made.at)?;
        if author.is_some_and(|(agent, _)| agent != found.agent) {
            return None;
        }
        let at = author.map_or(found.at, |(_, at)| at.max(found.at));
        author = Some((&found.agent, at));
    }
    author
}

/// `actor`, the tracker's answer, with the agent that made the change when one did (`agent`, and
/// the time of its write). The tracker refutes it, the agent working through the user's account
/// and no other, when it names a bot, or another account than the user's own (when that is known:
/// without it a named teammate cannot be told from the user), or dates the change it names
/// (`seen`) clearly later than the write: another's, made after.
fn credited(
    actor: Value,
    agent: Option<(&str, u64)>,
    seen: Option<u64>,
    me: Option<&str>,
) -> Value {
    let Some((agent, wrote)) = agent else {
        return actor;
    };
    let named = actor["name"].as_str().is_some();
    let teammate = named && actor["you"] != true && me.is_some();
    let later = seen.is_some_and(|seen| seen > wrote + SKEW_MS);
    if actor["bot"] == true || teammate || later {
        return actor;
    }
    let mut credited = actor;
    if let Some(map) = credited.as_object_mut() {
        map.remove("unknown");
    }
    credited["agent"] = agent.into();
    credited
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

/// The history of an item of GitHub or of a Bitbucket pull request, oldest first.
async fn history(forge: &Forge, number: &str) -> Result<Vec<Value>, String> {
    let Forge::GitHub { owner, name } = forge else {
        return forge::bitbucket_history(forge, number).await;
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
            Err(forge::masked_cut(said, 300))
        }
        Err(_) => Err("gh could not be run".into()),
    }
}

/// Who closed the issue `number` at `at` (milliseconds), by the login its history says: the actor
/// of its last `closed` event no later than that, to the minute; none when it names no one.
/// Asked once for the daemon's life: who closed it then never changes.
pub(crate) async fn closer(forge: &Forge, number: &str, at: u64) -> Result<Option<String>, String> {
    static CLOSED: crate::done::Memo<Option<String>> = crate::done::Memo::new();
    CLOSED
        .of(&format!("{}\t{number}\t{at}", forge.slug()), async {
            Ok(history(forge, number)
                .await?
                .iter()
                .rev()
                .find(|event| {
                    event["event"] == "closed"
                        && time_of(event).is_some_and(|said| said <= at + 60_000)
                })
                .and_then(login_of)
                .map(forge::masked))
        })
        .await
}

/// The login of the actor of an event of the history.
fn login_of(event: &Value) -> Option<&str> {
    event["actor"]["login"].as_str()
}

/// The time of an event of the history: a GitHub event has it as text, a Bitbucket one in
/// milliseconds. None for one with no time.
fn time_of(event: &Value) -> Option<u64> {
    event["at"].as_u64().or_else(|| {
        event["created_at"]
            .as_str()
            .and_then(crate::session_read::form)
    })
}

/// Whether `event` is of the change found now: at or after `since`. One with no time cannot be
/// told from last year's, so it is not.
fn recent(event: &Value, since: Option<u64>) -> bool {
    since.is_none_or(|since| time_of(event).is_some_and(|at| at >= since))
}

/// The newest event of `history` for each thing `wanted` says (one for the change, or one a
/// login assigned or unassigned) that is of the change found now (`since`).
fn found<'a>(history: &'a [Value], wanted: &Wanted, since: Option<u64>) -> Vec<Option<&'a Value>> {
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
    match wanted.assignees.is_empty() {
        true => vec![newest(None)],
        false => wanted
            .assignees
            .iter()
            .map(|login| newest(Some(login)))
            .collect(),
    }
}

/// The actor of the newest event of `history` that says what `wanted` is and is of the change
/// found now (`since`), `me` being the account the user is signed in as. A change of several
/// assignees is one person's or no one's: when two made it, no author is named.
fn actor_of(history: &[Value], wanted: &Wanted, me: Option<&str>, since: Option<u64>) -> Value {
    let found = found(history, wanted, since);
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

/// When the tracker dates the change `wanted` says: its newest event's time.
fn seen_at(history: &[Value], wanted: &Wanted, since: Option<u64>) -> Option<u64> {
    found(history, wanted, since)
        .into_iter()
        .flatten()
        .filter_map(time_of)
        .max()
}

/// The item a round found changes of, and what the round knows of who made them.
pub struct Read<'a> {
    /// The forge whose history says it; none when its source has none to read.
    pub forge: Option<&'a Forge>,
    pub number: &'a str,
    /// The account the user is signed in as.
    pub me: Option<&'a str>,
    /// The time the round before read the item, less the overlap of the polls (the forge's clock
    /// may be late): an event of the history before it is not of the change found now. None when
    /// the item is new to Flottille.
    pub since: Option<u64>,
    /// The start of the round before, with no overlap: Flottille's records are dated by its own
    /// clock, and a write before it was found by that round, not by this one.
    pub round: Option<u64>,
    /// Who merged it, when the forge's own read of it says so: its history is not read for that.
    pub merged_by: Option<&'a str>,
    /// What Flottille's agents wrote to the item through its tools (`posts::changes_of`).
    pub made: &'a [Made],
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
        round,
        merged_by,
        made,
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
    } else if let Some(forge) = forge {
        match history(forge, number).await {
            Ok(history) => {
                let actor = |wanted: &Wanted| {
                    (
                        actor_of(&history, wanted, me, since),
                        seen_at(&history, wanted, since),
                    )
                };
                return write(wanted, events, actor, merger, (made, me, round));
            }
            Err(why) => {
                if first_time(&forge.slug(), &why) {
                    eprintln!("flottille daemon: items: who changed #{number} not read: {why}");
                }
            }
        }
    }
    // Jira through `acli` gives no history: no read, said so.
    write(
        wanted,
        events,
        |_| (unknown(), None),
        merger,
        (made, me, round),
    );
}

/// Puts the actor of each wanted change in its event: the merger the forge named for a merge,
/// else what `actor` says (with the time the tracker dates it), and the agent when one of Flottille's made the change.
fn write(
    wanted: Vec<(usize, Wanted)>,
    events: &mut [(&'static str, Value)],
    actor: impl Fn(&Wanted) -> (Value, Option<u64>),
    merger: Option<Value>,
    (made, me, round): (&[Made], Option<&str>, Option<u64>),
) {
    for (at, wanted) in wanted {
        let (actor, seen) = match &merger {
            Some(merger) if wanted.names == ["merged"] => (merger.clone(), None),
            _ => actor(&wanted),
        };
        let actor = credited(actor, agent_of(&wanted, made, round), seen, me);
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

    fn made(what: &str, agent: &str, at: u64) -> Made {
        Made {
            what: what.into(),
            agent: agent.into(),
            at,
        }
    }

    #[test]
    fn a_write_before_the_round_before_is_not_this_change_s() {
        let closing = wanted(&[("item.closed", json!({}))]);
        let writes = [made(CLOSED, "bench", 1_000)];
        assert_eq!(
            agent_of(&closing[0].1, &writes, Some(1_000)),
            Some(("bench", 1_000))
        );
        assert_eq!(agent_of(&closing[0].1, &writes, Some(1_001)), None);
        assert_eq!(
            agent_of(&closing[0].1, &writes, None),
            None,
            "no round before: nothing to measure the write against"
        );
    }

    #[test]
    fn a_write_of_another_change_or_another_value_is_not_this_one_s() {
        let closing = wanted(&[("item.closed", json!({}))]);
        let merge = wanted(&[("item.merged", json!({}))]);
        let status = wanted(&[(
            "item.changed",
            json!({"changes": {"status": {"from": "To Do", "to": "Done"}}}),
        )]);
        let writes = [made(CLOSED, "bench", 5), made("status:blocked", "bench", 5)];
        assert_eq!(agent_of(&merge[0].1, &writes, Some(1)), None);
        assert_eq!(agent_of(&status[0].1, &writes, Some(1)), None);
        assert_eq!(
            agent_of(&closing[0].1, &writes, Some(1)),
            Some(("bench", 5))
        );
        let writes = [made("status:DONE", "bench", 5)];
        assert_eq!(
            agent_of(&status[0].1, &writes, Some(1)),
            Some(("bench", 5)),
            "a status is compared as it is said, in any case"
        );
    }

    #[test]
    fn an_assignment_is_an_agent_s_only_when_one_agent_wrote_each_login() {
        let change = wanted(&[(
            "item.changed",
            json!({"changes": {"assignees": {"from": ["carol"], "to": ["Alice", "bob"]}}}),
        )]);
        let all = [
            made("assignees:+alice", "bench", 5),
            made("assignees:+bob", "bench", 6),
            made("assignees:-carol", "bench", 7),
        ];
        assert_eq!(agent_of(&change[0].1, &all, Some(1)), Some(("bench", 7)));
        let missing = &all[..2];
        assert_eq!(agent_of(&change[0].1, missing, Some(1)), None);
        let two = [
            made("assignees:+alice", "bench", 5),
            made("assignees:+bob", "other", 6),
            made("assignees:-carol", "bench", 7),
        ];
        assert_eq!(agent_of(&change[0].1, &two, Some(1)), None);
    }

    #[test]
    fn the_agent_is_credited_through_the_user_s_account_and_no_other() {
        let you = named("maya", false, Some("maya"));
        let credited_you = credited(you, Some(("bench", 5)), None, Some("maya"));
        assert_eq!(said(&credited_you, "forge").unwrap(), "by an agent (bench)");
        assert_eq!(credited_you["name"], "maya");

        let other = named("zed", false, Some("maya"));
        assert_eq!(
            credited(other.clone(), Some(("bench", 5)), None, Some("maya")),
            other,
            "another account made it"
        );
        let bot = named("stale[bot]", true, Some("maya"));
        assert_eq!(
            credited(bot.clone(), Some(("bench", 5)), None, Some("maya")),
            bot
        );

        // Where the tracker names no one, or the user's account is not known, the record stands.
        let unnamed = credited(unknown(), Some(("bench", 5)), None, Some("maya"));
        assert_eq!(said(&unnamed, "tracker").unwrap(), "by an agent (bench)");
        let unsure = credited(named("zed", false, None), Some(("bench", 5)), None, None);
        assert_eq!(unsure["agent"], "bench");
        assert_eq!(credited(unknown(), None, None, None), unknown());
    }

    #[test]
    fn a_bot_refutes_an_agent_s_change_whether_or_not_the_user_is_known() {
        // Bitbucket Data Center gives no account of the user's: a bot is still not the agent's
        // account, though a named teammate cannot be told from it there.
        let bot = named("stale[bot]", true, None);
        assert_eq!(credited(bot.clone(), Some(("bench", 5)), None, None), bot);
        let teammate = named("zed", false, None);
        assert_eq!(
            credited(teammate, Some(("bench", 5)), None, None)["agent"],
            "bench",
            "without the user's account a named teammate does not refute"
        );
    }

    #[test]
    fn a_change_the_tracker_dates_clearly_after_the_write_is_not_the_agent_s() {
        let you = named("maya", false, Some("maya"));
        let wrote = 1_000_000;
        let credit = |seen| credited(you.clone(), Some(("bench", wrote)), seen, Some("maya"));
        assert_eq!(credit(Some(wrote - 5_000))["agent"], "bench");
        assert_eq!(credit(Some(wrote + SKEW_MS))["agent"], "bench");
        assert_eq!(credit(Some(wrote + SKEW_MS + 1)), you);
        assert_eq!(credit(None)["agent"], "bench", "no time, no refutation");
    }

    #[test]
    fn an_agent_s_change_is_marked_for_a_subscription_for_people_only() {
        let actor = credited(unknown(), Some(("bench", 5)), None, None);
        let by = by(&actor).unwrap();
        assert!(by.marked && !by.bot);
        assert_eq!(by.name, "bench");
    }
}
