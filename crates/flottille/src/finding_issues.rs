//! The state of the issue a filed finding became (`docs/developer.md`, "The findings"): `open`,
//! `closed`, and, when Flottille can tell for sure, the release that fixed it. It is read through
//! the user's own `gh`, kept for the time every forge read is kept, and a forge that cannot be
//! reached says nothing: the finding keeps its address.

use std::sync::Arc;

use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::forge;
use crate::projects::Failure;

/// The newest releases looked in for the one that holds a fix.
const RELEASES: usize = 10;

/// What the forge said of one issue.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// `open` or `closed`; none when the forge could not say.
    pub state: Option<&'static str>,
    /// The version of the oldest release that holds the merge of the pull request that closed it.
    pub fixed_in: Option<String>,
}

/// `developer.report_issues`: for each filed finding, `{id, issue, state, fixed_in}`.
pub async fn call(daemon: Arc<Daemon>, params: Value) -> Result<Value, Failure> {
    if params.as_object().is_some_and(|fields| !fields.is_empty()) {
        return Err(Failure::new(
            "invalid-params",
            "developer.report_issues takes no parameter",
        ));
    }
    let findings = daemon
        .read(|store| store.findings())
        .map_err(|error| Failure::new("unavailable", error.to_string()))?;
    let filed: Vec<(u64, String)> = findings
        .into_iter()
        .filter_map(|finding| Some((finding.id, finding.filed?)))
        .collect();
    let states = futures::future::join_all(filed.iter().map(|(_, issue)| of(&daemon, issue))).await;
    let issues: Vec<Value> = filed
        .into_iter()
        .zip(states)
        .map(|((id, issue), state)| {
            json!({"id": id, "issue": issue, "state": state.state, "fixed_in": state.fixed_in})
        })
        .collect();
    Ok(json!({"issues": issues}))
}

/// The state of the issue at `address`, from the cache or the forge.
async fn of(daemon: &Daemon, address: &str) -> State {
    if let Some((state, _)) = daemon.kept_issues.get(address) {
        return state;
    }
    let generation = daemon.kept_issues.generation();
    let state = match Issue::at(address) {
        Some(issue) => issue.read().await,
        None => State::default(),
    };
    daemon
        .kept_issues
        .put(address.to_owned(), state.clone(), generation);
    state
}

/// A GitHub issue's address, taken apart.
#[derive(Debug, PartialEq)]
struct Issue {
    /// `owner/name`, with the host first unless it is `github.com`, as `gh -R` takes it.
    repository: String,
    owner_name: String,
    host: String,
    number: u64,
}

impl Issue {
    /// `https://<host>/<owner>/<name>/issues/<number>`; anything else is not asked of the forge.
    fn at(address: &str) -> Option<Issue> {
        let rest = address.trim().strip_prefix("https://")?;
        let rest = rest.split(['?', '#']).next()?;
        let parts: Vec<&str> = rest.trim_end_matches('/').split('/').collect();
        let [host, owner, name, "issues", number] = parts[..] else {
            return None;
        };
        Some(Issue {
            repository: match host {
                "github.com" => format!("{owner}/{name}"),
                host => format!("{host}/{owner}/{name}"),
            },
            owner_name: format!("{owner}/{name}"),
            host: host.to_owned(),
            number: number.parse().ok()?,
        })
    }

    async fn read(&self) -> State {
        let number = self.number.to_string();
        let Ok(issue) = forge::gh_json(&[
            "issue",
            "view",
            &number,
            "-R",
            &self.repository,
            "--json",
            "state,closedByPullRequestsReferences",
        ])
        .await
        else {
            return State::default();
        };
        let state = match issue["state"].as_str() {
            Some("OPEN") => "open",
            Some("CLOSED") => "closed",
            _ => return State::default(),
        };
        let fixed_in = match state {
            "closed" => self.shipped(&issue["closedByPullRequestsReferences"]).await,
            _ => None,
        };
        State {
            state: Some(state),
            fixed_in,
        }
    }

    /// The oldest release that holds the merge commit of a pull request of this repository that
    /// closed the issue: none unless every step says so, never a guess.
    async fn shipped(&self, closing: &Value) -> Option<String> {
        let mut merged = None;
        for pull in closing.as_array()? {
            let number = pull["number"].as_u64()?.to_string();
            // A pull request of another repository closed it by name only.
            let url = pull["url"].as_str().unwrap_or_default();
            if !url.contains(&format!("/{}/pull/", self.owner_name)) {
                continue;
            }
            let Ok(pull) = forge::gh_json(&[
                "pr",
                "view",
                &number,
                "-R",
                &self.repository,
                "--json",
                "state,mergeCommit",
            ])
            .await
            else {
                continue;
            };
            if pull["state"] == "MERGED"
                && let Some(oid) = pull["mergeCommit"]["oid"].as_str()
            {
                merged = Some(oid.to_owned());
                break;
            }
        }
        let merged = merged?;
        let releases = format!("repos/{}/releases?per_page={RELEASES}", self.owner_name);
        let tags = self
            .api(&[
                &releases,
                "--jq",
                ".[] | select(.draft | not) | select(.prerelease | not) | .tag_name",
            ])
            .await?;
        // Oldest first: the first that holds it is the one that shipped it.
        for tag in tags
            .lines()
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
            .rev()
        {
            let compare = format!("repos/{}/compare/{merged}...{tag}", self.owner_name);
            // The tag holds the commit when it is ahead of it, or is it.
            let status = self.api(&[&compare, "--jq", ".status"]).await;
            if matches!(
                status.as_deref().map(str::trim),
                Some("ahead" | "identical")
            ) {
                return Some(tag.strip_prefix('v').unwrap_or(tag).to_owned());
            }
        }
        None
    }

    /// `gh api <args>` on this issue's host, its output; none when it failed.
    async fn api(&self, args: &[&str]) -> Option<String> {
        let mut all = vec!["api"];
        let host;
        if self.host != "github.com" {
            host = self.host.clone();
            all.extend(["--hostname", &host]);
        }
        all.extend(args);
        match forge::gh(&all).await {
            Ok((true, stdout, _)) => Some(stdout),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_issue_address_is_taken_apart_and_nothing_else_is() {
        let github = Issue::at("https://github.com/acme/flottille/issues/1540").unwrap();
        assert_eq!(github.repository, "acme/flottille");
        assert_eq!(github.number, 1540);
        let other = Issue::at("https://git.example/acme/app/issues/7#issuecomment-1").unwrap();
        assert_eq!(other.repository, "git.example/acme/app");
        for not_one in [
            "https://github.com/acme/flottille/pull/12",
            "https://tracker.example/browse/ABC-12",
            "http://github.com/acme/flottille/issues/1",
            "acme/flottille#12",
            "https://github.com/acme/flottille/issues/x",
        ] {
            assert_eq!(Issue::at(not_one), None, "{not_one}");
        }
    }
}
