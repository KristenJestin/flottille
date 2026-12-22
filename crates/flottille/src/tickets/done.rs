//! What the tracker says was done between two instants (`docs/done.md`): the tickets closed or
//! moved, and the time logged, each by whom. Read now, so that it holds for a time before Flottille
//! knew the project. A read: GitHub through the user's `gh`, Jira through its REST API with the
//! project's tracker key, since `acli` says neither who moved a work item nor the time logged.

use std::collections::HashSet;

use flottille_core::declared::ProjectTracker;
use flottille_core::project::Project;
use jiff::Timestamp;
use serde_json::Value;

use super::worklogs::{
    Site, comment_line, item_worklogs, own_account_named, signed_in, started_of,
};
use super::{github_of, jql_quoted};
use crate::daemon::Daemon;
use crate::done::people::Who;
use crate::done::{Kind, Line, Read, at_once, one};
use crate::forge::{self, masked};
use crate::session_read::{form, shown_date};

/// How many work items one search of a period reads, page after page.
const MOST_ITEMS: usize = 500;
/// How many changes of one work item are read, a page at a time.
const CHANGES: usize = 100;
const CHANGE_PAGES: usize = 10;
/// How many issues' histories are read for who closed them.
const MOST_HISTORIES: usize = 200;

const DAY: u64 = 24 * 3_600_000;

/// The tickets of the project's tracker closed or moved from `from` on and before `to`.
pub(crate) async fn tickets(
    daemon: &Daemon,
    project: &Project,
    (from, to): (u64, u64),
) -> Result<Read, String> {
    match &project.tracker {
        Some(ProjectTracker::Github { repository }) => {
            github_closed(project, repository, (from, to)).await
        }
        Some(ProjectTracker::Jira { site, projects, .. }) => {
            jira_moved(daemon, project, site, projects, (from, to)).await
        }
        None => Err(super::NO_TRACKER.to_owned()),
    }
}

/// The issues closed, each by whom: a list says when, its history who. An issue's other moves are
/// in no list of GitHub's: the caller adds those Flottille saw.
async fn github_closed(
    project: &Project,
    repository: &str,
    (from, to): (u64, u64),
) -> Result<Read, String> {
    let forge = github_of(project, repository).await?;
    forge::shared::signed_in().await?;
    let repo = forge.gh_repository();
    let search = format!("closed:{}..{}", shown_date(from), shown_date(to));
    let listed = one(forge::gh_json(&[
        "issue",
        "list",
        "-R",
        &repo,
        "--state",
        "closed",
        "--limit",
        forge::ALL,
        "--search",
        &search,
        "--json",
        "number,title,url,closedAt",
    ]))
    .await?;
    let issues: Vec<(u64, u64, Value)> = listed
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|issue| {
            let at = form(issue["closedAt"].as_str()?)?;
            Some((issue["number"].as_u64()?, at, issue.clone()))
        })
        .filter(|(_, at, _)| (from..to).contains(at))
        .collect();
    let mut read = Read::default();
    if listed
        .as_array()
        .is_some_and(|all| all.len() >= super::ALL_COUNT)
    {
        read.notes.push(format!(
            "only {} of the issues closed are read: take a shorter period",
            forge::ALL
        ));
    }
    let closers = at_once(issues.iter().take(MOST_HISTORIES).map(|(number, at, _)| {
        let (forge, number, at) = (&forge, number.to_string(), *at);
        async move { crate::who::closer(forge, &number, at).await }
    }))
    .await;
    let unread = closers.iter().filter(|closer| closer.is_err()).count()
        + issues.len().saturating_sub(MOST_HISTORIES);
    if unread > 0 {
        let why = closers
            .iter()
            .find_map(|closer| closer.as_ref().err().cloned())
            .unwrap_or_else(|| format!("{MOST_HISTORIES} are read at most"));
        read.notes.push(format!(
            "who closed {unread} of the issues could not be read ({why})"
        ));
    }
    for (index, (number, at, issue)) in issues.iter().enumerate() {
        let who = closers
            .get(index)
            .and_then(|closer| closer.as_ref().ok()?.clone())
            .map(|login| Who {
                source: "GitHub".into(),
                logins: vec![login],
                ..Who::default()
            });
        let url = masked(issue["url"].as_str().unwrap_or_default());
        read.lines.push(Line {
            id: format!("closed:{url}:{at}"),
            kind: Kind::TicketClosed,
            at: *at,
            who,
            what: masked(issue["title"].as_str().unwrap_or_default()),
            ticket: Some(format!("#{number}")),
            url: Some(url),
            ..Line::default()
        });
    }
    Ok(read)
}

/// The calls to the project's Jira, with the evidence of whose account signs them: the user's.
async fn jira<'a>(
    daemon: &'a Daemon,
    project: &Project,
    site: &'a str,
    read: &mut Read,
) -> Result<Site<'a>, String> {
    let none = "this project has no tracker key to read them with: it is set in the project's \
                Settings, Tracker, Key"
        .to_owned();
    let bare = |why: String| match why.strip_prefix("refused: ") {
        Some(why) => why.to_owned(),
        None => why,
    };
    let (jira, name, stamp) = signed_in(daemon, project, site, none).await.map_err(bare)?;
    // Whose account it is only helps to say `you`: a site that does not answer it is said by the
    // read that follows.
    if let Ok((account, name)) = own_account_named(project, &jira, (&name, stamp)).await {
        read.people.push(Who {
            name,
            source: "Jira".into(),
            ids: vec![masked(&account)],
            you: true,
            ..Who::default()
        });
    }
    Ok(jira)
}

/// A Jira account: its id, and its e-mail when the person lets it be seen.
fn account(user: &Value) -> Option<Who> {
    let text = |key: &str| masked(user[key].as_str().unwrap_or_default());
    let known = |text: String| (!text.is_empty()).then_some(text).into_iter().collect();
    let who = Who {
        name: text("displayName"),
        source: "Jira".into(),
        emails: known(text("emailAddress")),
        ids: known(text("accountId")),
        ..Who::default()
    };
    who.is_said().then_some(who)
}

/// The work items `jql` finds, by key with their titles, and whether there are more.
async fn found(jira: &Site<'_>, jql: &str) -> Result<(Vec<(String, String)>, bool), String> {
    let mut items = Vec::new();
    let mut next: Option<String> = None;
    loop {
        let mut query = vec![("jql", jql), ("fields", "summary"), ("maxResults", "100")];
        if let Some(next) = &next {
            query.push(("nextPageToken", next));
        }
        let page = one(jira.get("search/jql", &query)).await?;
        let before = items.len();
        items.extend(
            page["issues"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|item| {
                    Some((
                        masked(item["key"].as_str()?),
                        masked(item["fields"]["summary"].as_str().unwrap_or_default()),
                    ))
                }),
        );
        next = page["nextPageToken"].as_str().map(str::to_owned);
        if next.is_none() || items.len() == before {
            return Ok((items, false));
        }
        if items.len() >= MOST_ITEMS {
            return Ok((items, true));
        }
    }
}

/// The days a JQL asks for so that none of the period is missed: Jira reads them in the zone of
/// the account's profile, so one more is asked on each side, and the cut is the caller's.
fn days_around(from: u64, to: u64) -> (String, String) {
    let day = |ms: u64| shown_date(ms)[..10].to_owned();
    (day(from.saturating_sub(DAY)), day(to + DAY))
}

/// `project in ("ABC", "DEF")`.
fn in_projects(projects: &[String]) -> String {
    let projects: Vec<String> = projects.iter().map(|p| jql_quoted(p)).collect();
    format!("project in ({})", projects.join(", "))
}

/// A cut search, said.
fn cut_note() -> String {
    format!("only {MOST_ITEMS} work items are read: take a shorter period")
}

/// One change of a work item's status: when, by whom, from what to what, and whether it closed it.
#[derive(Debug, PartialEq)]
struct Move {
    at: u64,
    who: Option<Who>,
    from: String,
    to: String,
    closed: bool,
}

/// The changes of status a page of a work item's changelog holds, `done` being the ids of the
/// statuses of the done category.
fn moves(page: &Value, done: &HashSet<String>) -> Vec<Move> {
    let changes = page["values"].as_array().into_iter().flatten();
    changes
        .filter_map(|change| {
            let at = started_of(change["created"].as_str()?)?;
            let at = u64::try_from(at.as_millisecond()).ok()?;
            Some((change, at))
        })
        .flat_map(|(change, at)| {
            let items = change["items"].as_array().into_iter().flatten();
            items
                .filter(|item| item["field"] == "status")
                .map(move |item| {
                    let is_done =
                        |key: &str| item[key].as_str().is_some_and(|id| done.contains(id));
                    let text = |key: &str| masked(item[key].as_str().unwrap_or_default());
                    Move {
                        at,
                        who: account(&change["author"]),
                        from: text("fromString"),
                        to: text("toString"),
                        closed: is_done("to") && !is_done("from"),
                    }
                })
        })
        .collect()
}

/// Every change of status of the work item `key`, from its changelog, page after page.
async fn changes_of(
    jira: &Site<'_>,
    key: &str,
    done: &HashSet<String>,
) -> Result<Vec<Move>, String> {
    let mut all = Vec::new();
    let most = CHANGES.to_string();
    for page in 0..CHANGE_PAGES {
        let start = (page * CHANGES).to_string();
        let answer = jira
            .get(
                &format!("issue/{key}/changelog"),
                &[("startAt", &start), ("maxResults", &most)],
            )
            .await?;
        all.extend(moves(&answer, done));
        let total = answer["total"].as_u64().unwrap_or(0) as usize;
        if answer["isLast"] == true || (page + 1) * CHANGES >= total {
            break;
        }
    }
    Ok(all)
}

/// The work items whose status changed, from each one's changelog.
async fn jira_moved(
    daemon: &Daemon,
    project: &Project,
    site: &str,
    projects: &[String],
    (from, to): (u64, u64),
) -> Result<Read, String> {
    let mut read = Read::default();
    let jira = jira(daemon, project, site, &mut read).await?;
    let (after, before) = days_around(from, to);
    let jql = format!(
        "{} AND status CHANGED DURING ({}, {}) ORDER BY key ASC",
        in_projects(projects),
        jql_quoted(&after),
        jql_quoted(&before)
    );
    let (items, cut) = found(&jira, &jql).await?;
    if cut {
        read.notes.push(cut_note());
    }
    if items.is_empty() {
        return Ok(read);
    }
    let done: HashSet<String> = jira
        .get("status", &[])
        .await?
        .as_array()
        .into_iter()
        .flatten()
        .filter(|status| status["statusCategory"]["key"] == "done")
        .filter_map(|status| status["id"].as_str().map(str::to_owned))
        .collect();
    let changed = at_once(
        items
            .iter()
            .map(|(key, _)| one(changes_of(&jira, key, &done))),
    )
    .await;
    for ((key, title), moves) in items.iter().zip(changed) {
        for change in moves? {
            if !(from..to).contains(&change.at) {
                continue;
            }
            read.lines.push(Line {
                id: format!("moved:{site}:{key}:{}:{}", change.at, change.to),
                kind: match change.closed {
                    true => Kind::TicketClosed,
                    false => Kind::TicketMoved,
                },
                at: change.at,
                who: change.who,
                what: title.clone(),
                detail: Some(format!("{} → {}", change.from, change.to)),
                ticket: Some(key.clone()),
                url: Some(format!("https://{site}/browse/{key}")),
                ..Line::default()
            });
        }
    }
    Ok(read)
}

/// The time logged on the project's Jira from `from` on and before `to`, by everyone.
pub(crate) async fn time(
    daemon: &Daemon,
    project: &Project,
    (from, to): (u64, u64),
) -> Result<Read, String> {
    let Some(ProjectTracker::Jira { site, projects, .. }) = &project.tracker else {
        return Err("only Jira keeps the time logged".to_owned());
    };
    let mut read = Read::default();
    let jira = jira(daemon, project, site, &mut read).await?;
    let (after, before) = days_around(from, to);
    let jql = format!(
        "{} AND worklogDate >= {} AND worklogDate <= {} ORDER BY key ASC",
        in_projects(projects),
        jql_quoted(&after),
        jql_quoted(&before)
    );
    let (items, cut) = found(&jira, &jql).await?;
    if cut {
        read.notes.push(cut_note());
    }
    let (after, before) = (from.saturating_sub(DAY).to_string(), (to + DAY).to_string());
    let logged = at_once(
        items
            .iter()
            .map(|(key, _)| one(item_worklogs(&jira, key, (&after, &before)))),
    )
    .await;
    for ((key, title), logged) in items.iter().zip(logged) {
        let (worklogs, cut) = logged?;
        if cut {
            read.notes
                .push(format!("{key} has more worklogs than are read"));
        }
        for worklog in worklogs {
            let at = worklog["started"]
                .as_str()
                .and_then(started_of)
                .map(Timestamp::as_millisecond)
                .and_then(|at| u64::try_from(at).ok())
                .filter(|at| (from..to).contains(at));
            let Some(at) = at else { continue };
            let comment = comment_line(&worklog["comment"]);
            read.lines.push(Line {
                id: format!(
                    "time:{site}:{key}:{}",
                    masked(worklog["id"].as_str().unwrap_or_default())
                ),
                kind: Kind::Time,
                at,
                who: account(&worklog["author"]),
                what: title.clone(),
                detail: (!comment.is_empty()).then_some(comment),
                ticket: Some(key.clone()),
                url: Some(format!("https://{site}/browse/{key}")),
                seconds: worklog["timeSpentSeconds"].as_u64(),
                ..Line::default()
            });
        }
    }
    Ok(read)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_change_of_status_says_who_moved_it_and_whether_it_closed_it() {
        let done = HashSet::from(["31".to_owned(), "32".to_owned()]);
        let change = |from: &str, to: &str| {
            json!({"field": "status", "from": from, "fromString": format!("S{from}"),
                "to": to, "toString": format!("S{to}")})
        };
        let page = json!({"values": [
            {"created": "2026-12-02T10:00:00.000+0100", "author": {"accountId": "a1",
                "displayName": "Maya Lind", "emailAddress": "maya@example.com"},
             "items": [{"field": "assignee"}, change("1", "2")]},
            {"created": "2026-12-03T10:00:00.000+0100", "author": {"accountId": "a1"},
             "items": [change("2", "31")]},
            {"created": "2026-12-04T10:00:00.000+0100", "items": [change("31", "32")]}]});
        let moves = moves(&page, &done);
        assert_eq!(
            moves.iter().map(|m| m.closed).collect::<Vec<_>>(),
            [false, true, false],
            "from one done status to another closes nothing"
        );
        assert_eq!(shown_date(moves[0].at), "2026-12-02T09:00:00Z");
        assert_eq!((moves[0].from.as_str(), moves[0].to.as_str()), ("S1", "S2"));
        let maya = moves[0].who.as_ref().unwrap();
        assert_eq!(maya.emails, ["maya@example.com"]);
        assert!(moves[2].who.is_none(), "no one is named");
    }
}
