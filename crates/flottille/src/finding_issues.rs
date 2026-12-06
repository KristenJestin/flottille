//! The state of the issue a filed finding became (`docs/developer.md`, "The findings"): `open`,
//! `closed`, and, when Flottille can tell for sure, the release that fixed it. It is read through
//! the user's own `gh`, kept for the time every forge read is kept, and a forge that cannot be
//! reached says nothing: the finding keeps its address.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tokio::sync::{OnceCell, Semaphore};

use crate::daemon::Daemon;
use crate::forge;
use crate::projects::Failure;

/// How many releases the forge lists in a page, at most.
const PER_PAGE: usize = 100;
/// How many pages of releases are read: a repository with more is not proven, so it says nothing.
const PAGES: usize = 20;
/// How many findings are read at once: the forge is the user's, not ours to flood.
const CONCURRENT: usize = 4;

/// What the forge said of tags holding commits, by `<repository> <commit> <tag>`.
pub type Contained = Mutex<HashMap<String, Arc<OnceCell<bool>>>>;

/// The tags of the stable releases of a repository, none when the list is not complete.
type Releases = Option<Arc<Vec<String>>>;

/// What the forge said of one issue.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// `open` or `closed`; none when the forge could not say.
    pub state: Option<&'static str>,
    /// The version of the first stable release that holds the merge of the pull request that
    /// closed it.
    pub fixed_in: Option<String>,
}

/// What one `developer.report_issues` has read, shared by its findings: the stable releases of a
/// repository are listed once, whoever asks.
struct Reading<'a> {
    daemon: &'a Daemon,
    releases: Mutex<HashMap<String, Arc<OnceCell<Releases>>>>,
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
    let reading = Reading {
        daemon: &daemon,
        releases: Mutex::default(),
    };
    let turns = Semaphore::new(CONCURRENT);
    let states = futures::future::join_all(filed.iter().map(|(_, issue)| async {
        // A closed semaphore does not happen: it is ours and never closed.
        let _turn = turns.acquire().await;
        of(&reading, issue).await
    }))
    .await;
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
async fn of(reading: &Reading<'_>, address: &str) -> State {
    let kept = &reading.daemon.kept_issues;
    if let Some((state, _)) = kept.get(address) {
        return state;
    }
    let generation = kept.generation();
    let state = match Issue::at(address) {
        Some(issue) => issue.read(reading).await,
        None => State::default(),
    };
    kept.put(address.to_owned(), state.clone(), generation);
    state
}

/// A GitHub issue's address, taken apart.
#[derive(Debug, PartialEq)]
struct Issue {
    /// `owner/name`, as `gh -R` takes it.
    repository: String,
    number: u64,
}

impl Issue {
    /// `https://github.com/<owner>/<name>/issues/<number>`; anything else is not asked of `gh`,
    /// which is the user's GitHub sign-in alone.
    fn at(address: &str) -> Option<Issue> {
        let rest = address.trim().strip_prefix("https://github.com/")?;
        let rest = rest.split(['?', '#']).next()?;
        let parts: Vec<&str> = rest.trim_end_matches('/').split('/').collect();
        let [owner, name, "issues", number] = parts[..] else {
            return None;
        };
        Some(Issue {
            repository: format!("{owner}/{name}"),
            number: number.parse().ok()?,
        })
    }

    async fn read(&self, reading: &Reading<'_>) -> State {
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
            "closed" => {
                self.shipped(reading, &issue["closedByPullRequestsReferences"])
                    .await
            }
            _ => None,
        };
        State {
            state: Some(state),
            fixed_in,
        }
    }

    /// The first stable release that holds the merge commit of a pull request of this repository
    /// that closed the issue: none unless every step says so, never a guess.
    async fn shipped(&self, reading: &Reading<'_>, closing: &Value) -> Option<String> {
        let mut merged = None;
        for pull in closing.as_array()? {
            let number = pull["number"].as_u64()?.to_string();
            // A pull request of another repository closed it by name only.
            let url = pull["url"].as_str().unwrap_or_default();
            if !url.contains(&format!("/{}/pull/", self.repository)) {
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
        let stable = self.stable_releases(reading).await?;
        // Oldest first, each proven not to hold it before the next is looked at: the first that
        // does is the release that shipped it, and one that could not be compared proves nothing.
        for tag in stable.iter() {
            if self.holds(reading, tag, &merged).await? {
                return Some(tag.strip_prefix('v').unwrap_or(tag).to_owned());
            }
        }
        None
    }

    /// The tags of every stable release (no draft, no pre-release), oldest first, read once per
    /// repository for the whole `developer.report_issues`. None when the list is not complete.
    async fn stable_releases(&self, reading: &Reading<'_>) -> Releases {
        let cell = reading
            .releases
            .lock()
            .unwrap()
            .entry(self.repository.clone())
            .or_default()
            .clone();
        cell.get_or_init(|| async {
            let mut stable = Vec::new();
            for page in 1..=PAGES {
                let path = format!(
                    "repos/{}/releases?per_page={PER_PAGE}&page={page}",
                    self.repository
                );
                let rows = self
                    .api(&[
                        &path,
                        "--jq",
                        ".[] | [.tag_name, .draft, .prerelease] | @tsv",
                    ])
                    .await?;
                let rows: Vec<&str> = rows.lines().filter(|row| !row.trim().is_empty()).collect();
                for row in &rows {
                    if let [tag, "false", "false"] = row.trim().split('\t').collect::<Vec<_>>()[..]
                    {
                        stable.push(tag.to_owned());
                    }
                }
                if rows.len() < PER_PAGE {
                    stable.reverse();
                    return Some(Arc::new(stable));
                }
            }
            None
        })
        .await
        .clone()
    }

    /// Whether `tag` holds `commit`: asked of the forge once, a tag never changing. None when the
    /// forge could not say.
    async fn holds(&self, reading: &Reading<'_>, tag: &str, commit: &str) -> Option<bool> {
        let key = format!("{} {commit} {tag}", self.repository);
        let cell = reading
            .daemon
            .kept_contains
            .lock()
            .unwrap()
            .entry(key)
            .or_default()
            .clone();
        // A failure is not kept: the next read asks again.
        cell.get_or_try_init(|| async {
            let compare = format!("repos/{}/compare/{commit}...{tag}", self.repository);
            let status = self.api(&[&compare, "--jq", ".status"]).await;
            match status.as_deref().map(str::trim) {
                Some("ahead" | "identical") => Ok(true),
                Some("behind" | "diverged") => Ok(false),
                _ => Err(()),
            }
        })
        .await
        .ok()
        .copied()
    }

    /// `gh api <args>`, its output; none when it failed.
    async fn api(&self, args: &[&str]) -> Option<String> {
        let mut all = vec!["api"];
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
        let comment = Issue::at("https://github.com/acme/app/issues/7#issuecomment-1").unwrap();
        assert_eq!(comment.repository, "acme/app");
        for not_one in [
            "https://github.com/acme/flottille/pull/12",
            "https://tracker.example/browse/ABC-12",
            "http://github.com/acme/flottille/issues/1",
            "acme/flottille#12",
            "https://github.com/acme/flottille/issues/x",
            "https://git.example/acme/app/issues/7",
        ] {
            assert_eq!(Issue::at(not_one), None, "{not_one}");
        }
    }
}
