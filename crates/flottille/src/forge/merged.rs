//! The pull requests merged between two instants, read on the forge now (`docs/done.md`): with
//! their author, who merged them and when, whether or not Flottille knew the project then. And what
//! ties a commit to them: whether it came with a pull request, and whose login its author has.

use flottille_core::declared;
use serde_json::Value;

use super::{ALL, ALL_COUNT, Forge, bitbucket, gh_json, gh_text, masked, shared};
use crate::done::at_once;
use crate::done::people::Who;
use crate::session_read::{form, shown_date};

/// A merged pull request.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Merged {
    pub number: u64,
    pub title: String,
    pub url: String,
    /// Its source branch and its description: where the ticket it is for is named.
    pub head: String,
    pub base: String,
    pub body: String,
    pub author: Who,
    /// Who merged it, when the forge says it.
    pub by: Option<Who>,
    pub at: u64,
    /// The commit it left on its base branch.
    pub commit: Option<String>,
}

/// What `gh pr list` is asked of each.
const FIELDS: &str =
    "number,title,url,headRefName,baseRefName,body,author,mergedAt,mergedBy,mergeCommit";

/// An account of GitHub, as `gh` says it: an app is `app/<name>` for it, `<name>[bot]` elsewhere.
pub(crate) fn github_who(user: &Value) -> Option<Who> {
    let login = user["login"].as_str().filter(|login| !login.is_empty())?;
    let login = match login.strip_prefix("app/") {
        Some(app) => format!("{app}[bot]"),
        None => login.to_owned(),
    };
    Some(Who {
        name: masked(user["name"].as_str().unwrap_or_default()),
        source: "GitHub".into(),
        logins: vec![masked(&login)],
        ..Who::default()
    })
}

fn github_merged(value: &Value) -> Option<Merged> {
    let text = |value: &Value| masked(value.as_str().unwrap_or_default());
    Some(Merged {
        number: value["number"].as_u64()?,
        title: text(&value["title"]),
        url: text(&value["url"]),
        head: text(&value["headRefName"]),
        base: text(&value["baseRefName"]),
        body: text(&value["body"]),
        // The account of someone who left GitHub is said by no one.
        author: github_who(&value["author"]).unwrap_or_else(|| Who::unnamed("GitHub")),
        by: github_who(&value["mergedBy"]),
        at: form(value["mergedAt"].as_str()?)?,
        commit: super::commit_hash(&value["mergeCommit"]["oid"]),
    })
}

/// The pull requests of the repository merged from `from` on and before `to`, in milliseconds,
/// oldest first; and what of them could not be read, said.
pub(crate) async fn between(
    forge: &Forge,
    from: u64,
    to: u64,
) -> Result<(Vec<Merged>, Option<String>), String> {
    let (mut merged, note) = match forge {
        Forge::GitHub { .. } => {
            shared::signed_in().await?;
            let repo = forge.gh_repository();
            // The search says days and seconds, both ends included: the exact cut is below.
            let search = format!("merged:{}..{}", shown_date(from), shown_date(to));
            let listed = gh_json(&[
                "pr", "list", "-R", &repo, "--state", "merged", "--limit", ALL, "--search",
                &search, "--json", FIELDS,
            ])
            .await?;
            let listed = listed.as_array().cloned().unwrap_or_default();
            let note = (listed.len() >= ALL_COUNT).then(|| {
                format!("only {ALL} of its pull requests are read: take a shorter period")
            });
            (
                listed.iter().filter_map(github_merged).collect::<Vec<_>>(),
                note,
            )
        }
        Forge::Bitbucket { .. } => {
            let context = bitbucket::Contexts::default().of(forge).await?;
            bitbucket::merged(forge, &context, from).await?
        }
    };
    merged.retain(|pull| (from..to).contains(&pull.at));
    merged.sort_by_key(|pull| (pull.at, pull.number));
    Ok((merged, note))
}

/// Whether the commit `sha` came with a pull request, as the forge says it.
async fn came_with_one(forge: &Forge, sha: &str) -> Result<bool, String> {
    match forge {
        Forge::GitHub { owner, name } => {
            let path = format!("repos/{owner}/{name}/commits/{sha}/pulls");
            match gh_text(&[
                "api",
                &path,
                "--hostname",
                declared::GITHUB,
                "--jq",
                ".[].number",
            ])
            .await
            {
                Ok(numbers) => Ok(!numbers.trim().is_empty()),
                // A commit GitHub does not have was never pushed: it came with none.
                Err(why) if why.contains("(HTTP 422)") || why.contains("(HTTP 404)") => Ok(false),
                Err(why) => Err(why),
            }
        }
        Forge::Bitbucket { .. } => bitbucket::came_with_a_pull(forge, sha).await,
    }
}

/// Of the commits `shas`, those that came with no pull request, and why some could not be told,
/// with how many: an unknown is never said to be on its own.
pub(crate) async fn on_their_own(
    forge: &Forge,
    shas: Vec<String>,
) -> (Vec<String>, Option<(usize, String)>) {
    let read = at_once(shas.into_iter().map(|sha| async move {
        let came = came_with_one(forge, &sha).await;
        (sha, came)
    }))
    .await;
    let mut own = Vec::new();
    let mut unknown: Option<(usize, String)> = None;
    for (sha, came) in read {
        match came {
            Ok(true) => {}
            Ok(false) => own.push(sha),
            Err(why) => match &mut unknown {
                Some((count, _)) => *count += 1,
                None => unknown = Some((1, why)),
            },
        }
    }
    (own, unknown)
}

/// The login of the author of the commit `sha`, which GitHub finds by their e-mail; none for an
/// e-mail of no account, and on another forge.
pub(crate) async fn login_of(forge: &Forge, sha: &str) -> Result<Option<String>, String> {
    let Forge::GitHub { owner, name } = forge else {
        return Ok(None);
    };
    let path = format!("repos/{owner}/{name}/commits/{sha}");
    let said = gh_text(&[
        "api",
        &path,
        "--hostname",
        declared::GITHUB,
        "--jq",
        ".author.login // empty",
    ])
    .await?;
    Ok(Some(masked(said.trim())).filter(|login| !login.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_merged_pull_request_says_who_wrote_it_who_merged_it_and_when() {
        let pull = github_merged(&json!({
            "number": 7, "title": "Add the export", "url": "https://github.com/acme/app/pull/7",
            "headRefName": "feat/export", "baseRefName": "main", "body": "Closes #3",
            "author": {"login": "maya", "name": "Maya Lind"}, "mergedAt": "2026-12-02T10:00:00Z",
            "mergedBy": {"login": "app/merger"}, "mergeCommit": {"oid": "0123456789abcdef"}}))
        .unwrap();
        assert_eq!(pull.author.logins, ["maya"]);
        assert_eq!(pull.author.name, "Maya Lind");
        assert_eq!(pull.by.unwrap().logins, ["merger[bot]"]);
        assert_eq!(shown_date(pull.at), "2026-12-02T10:00:00Z");
        assert_eq!(pull.commit.as_deref(), Some("0123456789abcdef"));
    }

    #[test]
    fn a_pull_request_with_no_merge_date_is_not_one_merged() {
        assert!(github_merged(&json!({"number": 7, "mergedAt": null})).is_none());
    }
}
