//! What GitHub holds of a write whose `gh` was cut off (`cut_writes`): the pull request of the
//! branch, the issue of that title, the last comments, the state, or the fields that were changed.
//! Only reads. Bitbucket's are beside its writes (`bitbucket`).

use serde_json::Value;

use super::{Forge, gh_json, masked, me};
use crate::cut_writes::{Back, Before, Candidate, same_list, same_text};

/// When GitHub says it was, in milliseconds.
fn time(at: &Value) -> Option<u64> {
    at.as_str().and_then(crate::session_read::form)
}

/// What is named by its link, which is also what was made.
fn linked(thing: &Value) -> Candidate<String> {
    let link = masked(text(&thing["url"]));
    Candidate {
        name: link.clone(),
        at: time(&thing["createdAt"]),
        made: link,
    }
}

fn all(list: &Value) -> impl Iterator<Item = &Value> {
    list.as_array().into_iter().flatten()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

/// The pull request of `branch` into `base` opened since: its link.
pub(super) async fn pull(
    forge: &Forge,
    (branch, base): (&str, &str),
    since: u64,
) -> Result<Back<String>, String> {
    let repo = forge.gh_repository();
    let listed = gh_json(&[
        "pr",
        "list",
        "-R",
        &repo,
        "--head",
        branch,
        "--state",
        "all",
        "--limit",
        "10",
        "--json",
        "number,url,baseRefName,isCrossRepository,createdAt",
    ])
    .await?;
    let found = all(&listed)
        .filter(|pull| pull["isCrossRepository"] != true && pull["baseRefName"] == base)
        .map(linked)
        .collect();
    Ok(Back::since(
        found,
        (since, 0),
        "no pull request of the branch opened since was found",
    ))
}

/// The issue titled `title` the user opened since: its link.
pub(crate) async fn issue(forge: &Forge, title: &str, since: u64) -> Result<Back<String>, String> {
    let repo = forge.gh_repository();
    let listed = gh_json(&[
        "issue",
        "list",
        "-R",
        &repo,
        "--author",
        "@me",
        "--state",
        "all",
        "--limit",
        "30",
        "--json",
        "number,title,url,createdAt",
    ])
    .await?;
    let found = all(&listed)
        .filter(|issue| same_text(text(&issue["title"]), title))
        .map(linked)
        .collect();
    Ok(Back::since(
        found,
        (since, 0),
        "no issue of that title opened since was found",
    ))
}

/// The user's comment of `body` on the pull request or the issue `number` (`kind`, `pr` or
/// `issue`) that was not there `before`: the id its link holds.
pub(crate) async fn comment(
    forge: &Forge,
    (kind, number): (&str, &str),
    body: &str,
    before: Before<'_>,
) -> Result<Back<Option<String>>, String> {
    let repo = forge.gh_repository();
    let viewed = gh_json(&[kind, "view", number, "-R", &repo, "--json", "comments"]).await?;
    let found = all(&viewed["comments"])
        .filter(|comment| comment["viewerDidAuthor"] != false)
        .filter(|comment| same_text(text(&comment["body"]), body))
        .map(|comment| {
            let link = masked(text(&comment["url"]));
            Candidate {
                made: crate::posts::comment_id(&link),
                at: time(&comment["createdAt"]),
                name: link,
            }
        })
        .filter(|comment| !before.recorded.holds(comment.made.as_deref()))
        .collect();
    let known = before.posted + before.recorded.unnamed_since(body, before.since);
    let none = "it is not among the comments read back";
    Ok(Back::since(found, (before.since, known), none))
}

/// The user's review of the pull request `number` submitted since, in `state` (`APPROVED`…).
pub(super) async fn review(
    forge: &Forge,
    number: &str,
    (state, body): (&str, &str),
    since: u64,
) -> Result<Back<()>, String> {
    let repo = forge.gh_repository();
    let viewed = gh_json(&["pr", "view", number, "-R", &repo, "--json", "reviews"]).await?;
    let me = me(forge).await;
    let found = all(&viewed["reviews"])
        .filter(|review| review["state"] == state)
        .filter(|review| {
            me.as_ref()
                .is_none_or(|me| masked(text(&review["author"]["login"])) == *me)
        })
        .filter(|review| same_text(text(&review["body"]), body))
        .map(|review| Candidate {
            name: format!("a review {}", text(&review["submittedAt"])),
            at: time(&review["submittedAt"]),
            made: (),
        })
        .collect();
    let none = "it is not among the reviews read back";
    Ok(Back::since(found, (since, 0), none))
}

/// Who merged the pull request `number`, once it is read back as merged.
pub(super) enum MergedBy {
    /// The user, since the call began: it is the call's.
    Us,
    /// Someone else, or before, or it is not said: who, when it is.
    Another(Option<String>),
}

/// The pull request `number` read back after a merge that was cut: who merged it, or the state it is
/// in.
pub(super) async fn merged(
    forge: &Forge,
    number: &str,
    since: u64,
) -> Result<Result<MergedBy, String>, String> {
    let repo = forge.gh_repository();
    let fields = "state,mergedBy,mergedAt";
    let viewed = gh_json(&["pr", "view", number, "-R", &repo, "--json", fields]).await?;
    match text(&viewed["state"]) {
        "MERGED" => {}
        "" => return Err("gh pr view said no state".into()),
        state => return Ok(Err(masked(&state.to_ascii_lowercase()))),
    }
    let by = viewed["mergedBy"]["login"].as_str().map(masked);
    let ours = by.is_some()
        && time(&viewed["mergedAt"]).is_some_and(|at| at >= since)
        && me(forge).await == by;
    Ok(Ok(match ours {
        true => MergedBy::Us,
        false => MergedBy::Another(by),
    }))
}

/// The state of the pull request or the issue `number`, now: `open`, `closed` or `merged`.
pub(crate) async fn state(forge: &Forge, (kind, number): (&str, &str)) -> Result<String, String> {
    let repo = forge.gh_repository();
    let viewed = gh_json(&[kind, "view", number, "-R", &repo, "--json", "state"]).await?;
    match text(&viewed["state"]).to_ascii_lowercase() {
        state if state.is_empty() => Err(format!("gh {kind} view said no state")),
        state => Ok(masked(&state)),
    }
}

/// What a change of a pull request or an issue asked, each part none (or empty) when left alone.
#[derive(Default)]
pub(crate) struct Edit<'a> {
    pub(crate) title: Option<&'a str>,
    pub(crate) body: Option<&'a str>,
    /// Those put on, those taken off.
    pub(crate) labels: (&'a [String], &'a [String]),
    /// A pull request's reviewers, an issue's assignees (`@me` for the user).
    pub(crate) people: (&'a [String], &'a [String]),
    /// `Some(None)` takes the milestone off.
    pub(crate) milestone: Option<Option<&'a str>>,
    pub(crate) base: Option<&'a str>,
    pub(crate) draft: Option<bool>,
}

/// Whether the pull request or the issue `number` is now as `asked`, part by part.
pub(crate) async fn edited(
    forge: &Forge,
    (kind, number): (&str, &str),
    asked: Edit<'_>,
) -> Result<Back<()>, String> {
    let (fields, people, people_said) = match kind {
        "pr" => (
            "title,body,labels,reviewRequests,baseRefName,isDraft",
            "reviewRequests",
            "its reviewers",
        ),
        _ => (
            "title,body,labels,assignees,milestone",
            "assignees",
            "its assignees",
        ),
    };
    let repo = forge.gh_repository();
    let now = gh_json(&[kind, "view", number, "-R", &repo, "--json", fields]).await?;
    let mut parts = Vec::new();
    if let Some(title) = asked.title {
        parts.push(("its title", Some(same_text(text(&now["title"]), title))));
    }
    if let Some(body) = asked.body {
        parts.push(("its text", Some(same_text(text(&now["body"]), body))));
    }
    let (add, remove) = asked.labels;
    if !add.is_empty() || !remove.is_empty() {
        let held: Vec<String> = all(&now["labels"])
            .map(|label| text(&label["name"]).to_owned())
            .collect();
        parts.push(("its labels", Some(same_list(&held, add, remove))));
    }
    let (add, remove) = asked.people;
    if !add.is_empty() || !remove.is_empty() {
        // A team is asked as `org/team`, and may be said by its last part alone.
        let held: Vec<String> = all(&now[people])
            .flat_map(|who| [&who["login"], &who["slug"], &who["name"]])
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        let mine = |name: &String| name == "@me";
        let me = match add.iter().chain(remove).any(mine) {
            true => me(forge).await,
            false => Some(String::new()),
        };
        let named = |names: &[String], me: &str| -> Vec<String> {
            names
                .iter()
                .map(|name| match mine(name) {
                    true => me.to_owned(),
                    false => {
                        let last = name.rsplit('/').next().unwrap_or(name);
                        match held.iter().any(|held| held.eq_ignore_ascii_case(last)) {
                            true => last.to_owned(),
                            false => name.clone(),
                        }
                    }
                })
                .collect()
        };
        parts.push((
            people_said,
            me.map(|me| same_list(&held, &named(add, &me), &named(remove, &me))),
        ));
    }
    if let Some(milestone) = asked.milestone {
        let held = now["milestone"]["title"].as_str();
        parts.push(("its milestone", Some(held == milestone)));
    }
    if let Some(base) = asked.base {
        parts.push(("its base", Some(now["baseRefName"] == base)));
    }
    if let Some(draft) = asked.draft {
        parts.push((
            "its draft state",
            now["isDraft"].as_bool().map(|d| d == draft),
        ));
    }
    Ok(Back::as_asked(&parts))
}
