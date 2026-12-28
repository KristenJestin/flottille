//! Forges (`docs/forges.md`): what the forge of each repository of a workspace says of the
//! workspace's branch, its pull request and their checks, the pull requests of a repository, and
//! the writes of `forge` that a session sends (`docs/commands.md`). Through the user's own command line (`gh` for
//! GitHub, `bkt` for Bitbucket), spawned without a shell, with the user's own sign-in: Flottille
//! never reads, keeps nor prints a token, and of `gh auth status` it reads the exit code alone.
//!
//! A workspace is read on demand (`workspace.forge`, the agents' `forge show`), and again about
//! once a minute while a client watches it, less often while `gh` or `bkt` fails. Nothing is read
//! while nobody looks. A subscription to a pull request reads nothing of its own: it filters the
//! events of the items' rounds (`events`, `docs/items.md`). Every text kept from them is masked
//! before it is shown or stored.

use std::collections::HashMap;
use std::ffi::OsString;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use flottille_core::declared::{self, RepositoryForge};
use flottille_core::project::Project;
use flottille_core::protocol::WorkspaceForge;
use flottille_core::secrets;
use flottille_core::store::now_ms;
use flottille_core::workspace::Workspace;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::cut_writes::{self, Back, Before, Undone, Unwritten, settled_in_steps};
use crate::daemon::Daemon;
use crate::git::{self, Class};
use crate::mcp::{Outcome, arguments, full_detail, workspace_named};
use crate::place::Place;
use crate::projects::{self, Failure};
use crate::reads::{self, Kept, Reads};
use crate::workspaces::{self, Head};

mod bitbucket;
pub(crate) mod budget;
mod ci;
mod closing;
mod ending;
pub(crate) mod events;
pub(crate) mod followed;
mod logs;
mod markdown;
pub(crate) mod merged;
pub(crate) mod people;
mod pipelines;
pub(crate) mod read_back;
mod review;
pub(crate) mod shared;
mod stacked;
mod started;
mod threads;
mod yaml;

pub(crate) use events::offer;
pub(crate) use events::same_pull;
pub use events::{EVENTS, target_named};
pub(crate) use markdown::for_bitbucket;

/// How long a state read stays fresh, and how often a watched workspace is read again.
pub const EVERY_MS: u64 = 60_000;
/// The longest wait between two reads of a watched workspace whose reads keep failing.
const LONGEST_MS: u64 = 16 * 60_000;
/// A call of `gh` is cut after this.
const GH_TIME: Duration = Duration::from_secs(30);
/// A call of `ssh -G` is cut after this.
const SSH_TIME: Duration = Duration::from_secs(5);
/// What `forge show` shows of one comment at most.
const COMMENT_CHARS: usize = 2000;
/// What `gh pr view` is asked for.
const FIELDS: &str = "number,title,state,isDraft,headRefName,headRefOid,baseRefName,\
    mergeCommit,isCrossRepository,url,mergeable,reviewDecision,statusCheckRollup,comments,reviews,body,mergedBy,mergedAt,\
    reviewRequests,updatedAt,author,assignees,labels,createdAt";
/// The ways `forge` `merge` merges a pull request, the first by default.
pub const MERGE_METHODS: [&str; 3] = ["squash", "merge", "rebase"];
pub(crate) use pipelines::{HIDDEN_EVERYWHERE, bitbucket_key, with_branch};
/// What `forge review` posts: a comment, an approval or a request for changes.
pub use review::VERDICTS as REVIEW_VERDICTS;
pub(crate) use review::head_of as review_head;
pub(crate) use stacked::read_before;
pub use threads::Thread;
pub(crate) use threads::bitbucket_thread;

/// The forge a repository's remote is on: GitHub, or Bitbucket (Cloud, or a Data Center host the
/// project names).
#[derive(Clone, Debug, PartialEq)]
pub enum Forge {
    GitHub {
        owner: String,
        name: String,
    },
    Bitbucket {
        /// `bitbucket.org` for Cloud, else the Data Center host, lowercase.
        host: String,
        /// The workspace (Cloud) or the project key (Data Center).
        owner: String,
        name: String,
    },
}

impl Forge {
    pub fn kind(&self) -> &'static str {
        match self {
            Forge::GitHub { .. } => "github",
            Forge::Bitbucket { .. } => "bitbucket",
        }
    }

    /// `owner/name`, as the forge's command line takes it.
    pub fn slug(&self) -> String {
        match self {
            Forge::GitHub { owner, name } | Forge::Bitbucket { owner, name, .. } => {
                format!("{owner}/{name}")
            }
        }
    }

    /// What `gh -R` is given: the host first, so that `GH_HOST` in the user's environment never
    /// sends the call to another host than the one the declaration was checked against.
    pub fn gh_repository(&self) -> String {
        format!("{}/{}", declared::GITHUB, self.slug())
    }

    /// The page of a commit; none on a Data Center, whose pages' address its host alone does not
    /// say.
    pub(crate) fn commit_url(&self, sha: &str) -> Option<String> {
        match self {
            Forge::GitHub { .. } => Some(format!("https://{}/commit/{sha}", self.gh_repository())),
            Forge::Bitbucket { .. } if bitbucket::cloud(self) => Some(format!(
                "https://bitbucket.org/{}/commits/{sha}",
                self.slug()
            )),
            Forge::Bitbucket { .. } => None,
        }
    }
}

impl From<&RepositoryForge> for Forge {
    fn from(declared: &RepositoryForge) -> Forge {
        let (owner, name) = declared.owner_and_name();
        let (owner, name) = (owner.to_owned(), name.to_owned());
        match declared {
            RepositoryForge::Github { .. } => Forge::GitHub { owner, name },
            RepositoryForge::BitbucketCloud { .. }
            | RepositoryForge::BitbucketDataCenter { .. } => Forge::Bitbucket {
                host: declared.host().to_owned(),
                owner,
                name,
            },
        }
    }
}

pub use flottille_core::declared::NO_FORGE;

/// One repository of a workspace as a forge is read for it: its path, the folder of its main
/// checkout (whose remotes its worktree shares), its remote and the forge the project declares.
#[derive(Clone, Debug)]
pub struct Checkout {
    pub path: String,
    pub folder: PathBuf,
    pub remote: String,
    pub declared: Option<RepositoryForge>,
}

/// The forge a repository is read and written on: the declared one, once its remote is checked
/// to lead there. `Err(None)` when none is declared, `Err(Some(why))` when the remote leads
/// elsewhere: neither the declaration nor the remote wins.
pub async fn declared_forge(checkout: &Checkout) -> Result<Forge, Option<String>> {
    let Some(declared) = &checkout.declared else {
        return Err(None);
    };
    match disagreement(declared, &checkout.folder, &checkout.remote).await {
        None => Ok(Forge::from(declared)),
        Some(why) => Err(Some(format!(
            "refused: {} is declared on {}, and {why}; nothing was asked of the forge: correct the \
             repository's remote or its forge in the project's settings",
            checkout.path,
            declared.said()
        ))),
    }
}

/// Why the remote `remote` of the repository in `folder` does not lead to `declared`, masked;
/// none when every one of its fetch and push URLs does, since git fetches from one and pushes to
/// another while the forge is asked of the declared repository.
pub async fn disagreement(
    declared: &RepositoryForge,
    folder: &Path,
    remote: &str,
) -> Option<String> {
    let urls = urls_of(folder, remote).await;
    if urls.is_empty() {
        return Some(format!("it has no remote {remote}"));
    }
    for url in &urls {
        let agrees = match declared::address(url) {
            Some((host, path)) if host != declared.host() && declared::over_ssh(url) => {
                match ssh_host(&host).await {
                    Ok(real) if real == host => declared.agrees_at(&host, &path),
                    Ok(real) => declared
                        .agrees_at(&real, &path)
                        .map_err(|why| format!("{why} ({host} is an SSH alias of {real})")),
                    Err(not) => declared
                        .agrees_at(&host, &path)
                        .map_err(|why| format!("{why} ({not})")),
                }
            }
            _ => declared.agrees(url),
        };
        if let Err(why) = agrees {
            return Some(masked(&format!("its remote {remote}: {why}")));
        }
    }
    None
}

/// The host `ssh` connects to for `host`, an alias of the user's SSH configuration or not: the
/// `hostname` line of `ssh -G <host>`, and nothing else of what it prints.
async fn ssh_host(host: &str) -> Result<String, String> {
    let not = |why: String| format!("ssh -G {host} did not say its host: {why}");
    // A name that could pass for an option is never given to `ssh`.
    if host.starts_with('-')
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c))
    {
        return Err(not("it is not a host name".into()));
    }
    match run_for("ssh", SSH_TIME, &[], &[], &["-G", host]).await {
        Ok((true, stdout, _)) => stdout
            .lines()
            .find_map(|line| {
                let (key, value) = line.trim().split_once(char::is_whitespace)?;
                key.eq_ignore_ascii_case("hostname")
                    .then(|| value.trim().to_ascii_lowercase())
            })
            .filter(|real| !real.is_empty())
            .ok_or_else(|| not("no hostname line".into())),
        Ok((false, _, stderr)) => Err(not(masked_cut(
            stderr
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("it failed"),
            200,
        ))),
        Err(Gh::Missing) => Err(not("Flottille cannot find ssh".into())),
        Err(Gh::Failed(why) | Gh::Cut(why)) => Err(not(why)),
    }
}

/// Where a repository's remote leads: its fetch and push URLs as git uses them (`insteadOf`
/// applied), credentials taken out, sorted; empty when git names none.
pub async fn urls_of(folder: &Path, remote: &str) -> Vec<String> {
    let mut urls = Vec::new();
    for push in [&[][..], &["--push"][..]] {
        let args = [&["remote", "get-url", "--all"][..], push, &[remote]].concat();
        match git::output(folder, &args, Class::Read).await {
            Ok(said) => urls.extend(
                said.lines()
                    .map(str::trim)
                    .filter(|url| !url.is_empty())
                    .map(without_credentials),
            ),
            Err(_) => return Vec::new(),
        }
    }
    urls.sort();
    urls.dedup();
    urls
}

pub(crate) use flottille_core::declared::without_credentials;

/// A commit a forge said, kept only as a hash: it is given to git as a revision, never anything
/// that could read as an option.
fn commit_hash(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|oid| oid.len() >= 7 && oid.chars().all(|c| c.is_ascii_hexdigit()))
        .map(str::to_owned)
}

/// A pull request as the forge said it, its texts masked.
#[derive(Clone, Debug, PartialEq)]
pub struct Pull {
    pub number: u64,
    pub title: String,
    /// `open`, `draft`, `merged` or `closed`.
    pub state: &'static str,
    /// The branch it merges.
    pub head: String,
    /// The commit its branch was at, as a hash, when the forge says it.
    pub head_commit: Option<String>,
    /// The commit its merge made on its base, as a hash, once merged and when the forge says it.
    pub merge_commit: Option<String>,
    pub base: String,
    /// Whether its branch is in another repository than the one it merges into (a fork), as
    /// GitHub says it (`isCrossRepository`) and Bitbucket by its source repository.
    pub cross: bool,
    pub url: String,
    /// What its author wrote of it, masked; empty when nothing.
    pub description: String,
    /// Whether it merges into its base without conflict; none while the forge does not know.
    pub mergeable: Option<bool>,
    /// `approved`, `changes requested`, `review required`, or none.
    pub review: Option<&'static str>,
    /// Each check's name and state: `passing`, `failing`, `pending`, `stopped` (Bitbucket's
    /// `STOPPED`) or `skipped`.
    pub checks: Vec<(String, &'static str)>,
    /// The short commit whose checks have not started yet, when Bitbucket has no check for a head
    /// pushed a moment ago; none otherwise, and then no check at all means none ran.
    pub not_started: Option<String>,
    pub comments: Vec<Comment>,
    pub reviews: Vec<Comment>,
    /// The reviewers asked and their verdict (`approved`, `changes requested`, `pending`), of
    /// the forges that say them (Bitbucket); empty for GitHub, whose reviews say it.
    pub reviewers: Vec<Reviewer>,
    /// The failing checks, whose log `forge show` gives (`logs::attach`).
    pub jobs: Vec<Job>,
    /// How long its repository's CI usually takes, when the forge says it (`ci::attach`).
    pub ci: Option<ci::Runs>,
    /// The comment a merged or closed pull request was closed with, when the forge gives one
    /// (`closing`); its author is whoever closed it.
    pub closing: Option<Comment>,
    /// Who merged it and when (milliseconds), when `gh pr view` says it: the closing comment is
    /// then found without asking the issue's events (`closing`).
    pub ended: Option<(String, u64)>,
    /// Its review threads and whether it has more than were read, or why they could not be read;
    /// none when they were not read (GitHub's are read for `detail: full` alone).
    pub threads: Option<Result<(Vec<Thread>, bool), String>>,
}

/// A reviewer: the name Bitbucket shows, their verdict, and the handle an agent names them by
/// (a nickname, a login) when the forge says one, else empty.
pub type Reviewer = (String, &'static str, String);

/// `Jane Doe (jdoe)`: a person as a result says them, for an agent to name them back; the name
/// alone when the forge says no handle or the name is it.
pub(crate) fn named_as(name: &str, handle: &str) -> String {
    match handle.is_empty() || handle == name {
        true => name.to_owned(),
        false => format!("{name} ({handle})"),
    }
}

/// A reviewer as an item keeps it: the handle only when there is one.
pub(crate) fn reviewer_json((name, state, handle): &Reviewer) -> Value {
    match handle.is_empty() {
        true => json!({"name": name, "state": state}),
        false => json!({"name": name, "state": state, "handle": handle}),
    }
}

/// A failing check of a pull request.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub name: String,
    /// The link the forge gives for the check, masked.
    pub details: Option<String>,
    /// The end of its log, or why there is none; not read yet while none.
    pub log: Option<Result<Log, String>>,
    /// Whether it is the code, the CI, a stop or the time that failed.
    pub ending: ending::Ending,
    /// How many seconds it ran, when the forge gave its start and its end.
    pub took: Option<u64>,
    /// The call that runs it again, when the forge is known to accept it (`logs::attach`).
    pub rerun: Option<ending::Rerun>,
}

/// The end of a job's log: `shown` of its `total` lines (the failing command's when `part`),
/// cleaned and masked.
#[derive(Clone, Debug, PartialEq)]
pub struct Log {
    pub text: String,
    pub shown: usize,
    pub total: usize,
    /// The lines are the failing command's, found by the forge's markers, not the log's end.
    pub part: bool,
    /// The run and the step (a Bitbucket step's uuid, a GitHub job's id) whose whole log
    /// `forge run_logs` reads.
    pub whole: Option<(u64, String)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Comment {
    pub author: String,
    /// What the author is named by when it is not their display name (a Bitbucket nickname, a
    /// login), for an agent to name them back; none where the author already is that (GitHub).
    pub handle: Option<String>,
    /// A review's verdict; none for a comment.
    pub state: Option<String>,
    pub body: String,
    /// Written by a bot (an app), as far as the forge says it.
    pub bot: bool,
    /// When it was written, in milliseconds, where the forge says it: a GitHub closing comment is
    /// told from the others by it, and a comment of the record's words by it too (`posts`).
    pub at: Option<u64>,
    /// The id the forge gives it, where it gives one (GitHub's link names it, Bitbucket's number).
    pub id: Option<String>,
    /// Flottille's record says an agent posted it (`posts`).
    pub recorded: bool,
}

impl Comment {
    /// The text, without the old mark of Flottille, and whether an agent of Flottille posted it:
    /// the record says so, or the text ends with the mark of before it was recorded.
    pub fn unmarked(&self) -> (&str, bool) {
        let (text, marked) = unmarked(&self.body);
        (text, marked || self.recorded)
    }
}

impl Pull {
    /// The checks as one mark: `failing` when one fails, else `pending` when one runs, else
    /// `stopped` when one was stopped, else `passing`; none without checks.
    pub fn mark(&self) -> Option<&'static str> {
        let any = |state| self.checks.iter().any(|(_, s)| *s == state);
        if self.checks.is_empty() {
            None
        } else if any("failing") {
            Some("failing")
        } else if any("pending") {
            Some("pending")
        } else if any("stopped") {
            Some("stopped")
        } else {
            Some("passing")
        }
    }

    /// What blocks its merge: no check, its checks failing or still running, or a review asking
    /// for changes; none when nothing does.
    pub fn blocks(&self) -> Option<String> {
        blocks(&self.checks, self.review, self.not_started.as_deref())
    }

    fn to_json(&self) -> Value {
        let mut pull = json!({
            "number": self.number,
            "title": self.title,
            "state": self.state,
            "head": self.head,
            "base": self.base,
            "mergeable": self.mergeable,
            "url": self.url,
            "review": self.review,
            "checks": self.checks.iter()
                .map(|(name, state)| json!({"name": name, "state": state}))
                .collect::<Vec<_>>(),
            "mark": self.mark(),
            "comments": self.comments.len(),
        });
        if let Some(commit) = &self.not_started {
            pull["not_started"] = json!(commit);
        }
        if !self.reviewers.is_empty() {
            pull["reviewers"] = self.reviewers.iter().map(reviewer_json).collect();
        }
        pull
    }

    fn of(value: &Value) -> Option<Pull> {
        let text = |value: &Value| masked(value.as_str().unwrap_or_default());
        let comments = |key: &str| {
            value[key]
                .as_array()
                .into_iter()
                .flatten()
                .map(|comment| Comment {
                    author: text(&comment["author"]["login"]),
                    handle: None,
                    bot: is_bot(&comment["author"]),
                    state: comment["state"]
                        .as_str()
                        .map(|s| s.to_lowercase().replace('_', " ")),
                    body: text(&comment["body"]),
                    at: comment["createdAt"]
                        .as_str()
                        .and_then(crate::session_read::form),
                    id: comment["url"].as_str().and_then(crate::posts::comment_id),
                    recorded: false,
                })
                .collect()
        };
        Some(Pull {
            number: value["number"].as_u64()?,
            title: text(&value["title"]),
            state: match (value["state"].as_str(), value["isDraft"] == true) {
                (Some("MERGED"), _) => "merged",
                (Some("CLOSED"), _) => "closed",
                (_, true) => "draft",
                _ => "open",
            },
            head: text(&value["headRefName"]),
            head_commit: commit_hash(&value["headRefOid"]),
            merge_commit: commit_hash(&value["mergeCommit"]["oid"]),
            base: text(&value["baseRefName"]),
            cross: value["isCrossRepository"] == true,
            url: text(&value["url"]),
            description: text(&value["body"]),
            mergeable: match value["mergeable"].as_str() {
                Some("MERGEABLE") => Some(true),
                Some("CONFLICTING") => Some(false),
                _ => None,
            },
            review: match value["reviewDecision"].as_str() {
                Some("APPROVED") => Some("approved"),
                Some("CHANGES_REQUESTED") => Some("changes requested"),
                Some("REVIEW_REQUIRED") => Some("review required"),
                _ => None,
            },
            checks: rollup(value).into_iter().map(check_of).collect(),
            not_started: None,
            comments: comments("comments"),
            reviews: comments("reviews"),
            reviewers: Vec::new(),
            jobs: github_checks(value)
                .iter()
                .filter(|check| check.state == "failing")
                .map(Job::of)
                .collect(),
            ci: None,
            closing: None,
            ended: value["mergedBy"]["login"]
                .as_str()
                .zip(
                    value["mergedAt"]
                        .as_str()
                        .and_then(crate::session_read::form),
                )
                .map(|(login, at)| (masked(login), at)),
            threads: None,
        })
    }
}

/// Whether a GitHub author is a bot: `gh` says an app's login as `app/<name>`, and GitHub names
/// many `<name>[bot]`; `is_bot` when it says so.
pub(crate) fn is_bot(author: &Value) -> bool {
    let login = author["login"].as_str().unwrap_or_default();
    author["is_bot"] == true || login.starts_with("app/") || login.ends_with("[bot]")
}

/// The checks of a head, each counted once: its latest run (`latest`). Every read of a pull
/// request's checks goes through it, so `forge show`, `forge merge` and the items never disagree.
fn rollup(value: &Value) -> Vec<&Value> {
    let started = |check: &&Value| {
        ["startedAt", "createdAt"]
            .iter()
            .find_map(|key| check[*key].as_str().filter(|at| !at.starts_with("0001-")))
            .and_then(crate::session_read::form)
    };
    let all = value["statusCheckRollup"].as_array().into_iter().flatten();
    // A job is a check of its workflow, a commit status one of its own: the same name in two
    // workflows, or as a status and a run, is two checks (as `forge rerun` groups by workflow).
    let key = |check: &&Value| match check["__typename"].as_str() {
        Some("StatusContext") => format!("status\0{}", check["context"].as_str().unwrap_or("")),
        _ => format!(
            "{}\0{}",
            check["workflowName"].as_str().unwrap_or(""),
            check["name"].as_str().unwrap_or("")
        ),
    };
    latest(all.collect(), key, started)
}

/// The latest run of each check, in the order the checks first appear: by its start, and of two
/// that started together the one listed last. A run with no start (queued, not begun) is placed
/// by the listing alone: it is the latest when listed after the other, so a re-run queued after a
/// pass blocks, and a stale entry listed before the run that replaced it does not count. A run superseded by a newer one of the same check (run again, replaced, cancelled and
/// started again) counts no more, whatever it said; the forges list them all for a head.
pub(crate) fn latest<T>(
    runs: Vec<T>,
    check: impl Fn(&T) -> String,
    started: impl Fn(&T) -> Option<u64>,
) -> Vec<T> {
    let mut kept: Vec<(String, Option<u64>, T)> = Vec::new();
    for run in runs {
        let (name, at) = (check(&run), started(&run));
        match kept.iter_mut().find(|(other, ..)| *other == name) {
            Some(newest) if at.is_none() || newest.1.is_none() || at >= newest.1 => {
                *newest = (name, at, run)
            }
            Some(_) => {}
            None => kept.push((name, at, run)),
        }
    }
    kept.into_iter().map(|(.., run)| run).collect()
}

/// A check of `statusCheckRollup`: a check run (`status`, `conclusion`) or a commit status
/// (`state`).
fn check_of(check: &Value) -> (String, &'static str) {
    let name = check["name"]
        .as_str()
        .or(check["context"].as_str())
        .unwrap_or("check");
    let state = match check["__typename"].as_str() {
        Some("StatusContext") => match check["state"].as_str() {
            Some("SUCCESS") => "passing",
            Some("FAILURE" | "ERROR") => "failing",
            _ => "pending",
        },
        _ if check["status"] != "COMPLETED" => "pending",
        _ => match check["conclusion"].as_str() {
            Some("SUCCESS") => "passing",
            Some("NEUTRAL" | "SKIPPED") => "skipped",
            _ => "failing",
        },
    };
    (masked(name), state)
}

/// How a failing check run of `statusCheckRollup` ended, in GitHub's own word lowercased
/// (`failure`, `startup_failure`, `cancelled`, `timed_out`, `action_required`); a commit status
/// says no more than `failure`. None for a check that is not failing.
fn outcome_of(check: &Value, state: &str) -> Option<String> {
    if state != "failing" {
        return None;
    }
    match check["__typename"].as_str() {
        Some("StatusContext") => Some("failure".into()),
        _ => check["conclusion"].as_str().map(str::to_ascii_lowercase),
    }
}

/// What reading one repository's forge found.
#[derive(Debug)]
pub struct Repository {
    pub path: String,
    /// The branch it was read for: the one its worktree is on.
    pub branch: String,
    pub remote: String,
    pub forge: Option<Forge>,
    /// Why there is nothing to read: no forge declared, or its remote disagrees.
    pub note: Option<String>,
    pub pull: Option<Pull>,
    /// The forge could not be read.
    pub error: Option<String>,
    /// Not read, because its forge's command line is missing or has no sign-in (`Read::problem`).
    pub blocked: bool,
}

/// What reading a workspace's forges found.
#[derive(Debug)]
pub struct Read {
    /// `gh` or `bkt` missing or not signed in: said once for the workspace, with what to do.
    pub problem: Option<String>,
    pub repositories: Vec<Repository>,
}

impl Read {
    fn failed(&self) -> bool {
        self.problem.is_some() || self.repositories.iter().any(|r| r.error.is_some())
    }
}

/// Reads the forge each repository declares, for its branch in `branches` (in the same order). A
/// repository with none is said as such; one whose remote leads elsewhere is refused, and its
/// forge is not asked.
pub async fn read(repositories: &[Checkout], branches: &[String], obsolete: bool) -> Read {
    read_as(repositories, branches, obsolete, false).await
}

/// `read`; `shared`, GitHub's pull requests are those the daemon keeps for every reader, asked
/// again only when they moved (`shared`).
async fn read_as(
    repositories: &[Checkout],
    branches: &[String],
    obsolete: bool,
    shared: bool,
) -> Read {
    let mut found = Vec::new();
    for (checkout, branch) in repositories.iter().zip(branches) {
        let (forge, note, error) = match declared_forge(checkout).await {
            Ok(forge) => (Some(forge), None, None),
            Err(None) if obsolete => (
                None,
                Some(format!(
                    "{NO_FORGE} (the project's [forges] table is no longer read)"
                )),
                None,
            ),
            Err(None) => (None, Some(NO_FORGE.to_owned()), None),
            Err(Some(why)) => (None, None, Some(why)),
        };
        found.push(Repository {
            path: checkout.path.clone(),
            branch: branch.clone(),
            remote: checkout.remote.clone(),
            forge,
            note,
            pull: None,
            error,
            blocked: false,
        });
    }
    // Each command line's problem is said once, and stops only the repositories it would read.
    let mut problems: Vec<String> = Vec::new();
    let github = found
        .iter()
        .any(|r| matches!(r.forge, Some(Forge::GitHub { .. })));
    let gh_problem = match (github, shared) {
        (true, true) => shared::signed_in().await.err(),
        (true, false) => signed_in().await.err(),
        (false, _) => None,
    };
    problems.extend(gh_problem.clone());
    let mut contexts = bitbucket::Contexts::default();
    for repository in &mut found {
        let Some(forge) = repository.forge.clone() else {
            continue;
        };
        let read = match &forge {
            Forge::GitHub { .. } => match gh_problem {
                Some(_) => Err(None),
                None if shared => shared::pull_of(&forge, &repository.branch)
                    .await
                    .map_err(Some),
                None => pull_of(&forge, &repository.branch).await.map_err(Some),
            },
            Forge::Bitbucket { .. } => match contexts.of(&forge).await {
                Err(problem) => {
                    if !problems.contains(&problem) {
                        problems.push(problem);
                    }
                    Err(None)
                }
                Ok(context) => bitbucket::pull_of(&forge, &context, &repository.branch)
                    .await
                    .map_err(Some),
            },
        };
        match read {
            Ok(pull) => repository.pull = pull,
            Err(Some(error)) => repository.error = Some(error),
            Err(None) => repository.blocked = true,
        }
    }
    Read {
        problem: (!problems.is_empty()).then(|| problems.join("; ")),
        repositories: found,
    }
}

/// Whether `bkt` has a context for `host` (`programs`).
pub(crate) async fn has_bitbucket_context(host: &str) -> Result<bool, String> {
    bitbucket::has_context(host).await
}

/// Whether `bkt context list --json`'s answer names a context on `host` (`sign_in`).
pub(crate) fn bitbucket_lists_host(listed: &Value, host: &str) -> bool {
    bitbucket::lists_host(listed, host)
}

/// What a command line's own status check says (#1315): signed in, not signed in (it says so
/// itself), or could not be checked (any other failure: the network, a service that is down, a
/// timeout, a locked keyring), which says nothing of who is signed in and is never answered with a
/// sign-in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Auth {
    SignedIn,
    NotSignedIn,
    /// Why it could not be checked: the command line's first error line, masked, or `no answer in
    /// N s`.
    Unchecked(String),
}

/// The words with which `gh`, `glab` and `acli` say they hold no login (`gh auth status`: `You
/// are not logged into any GitHub hosts`; a token the service refuses: `The token in … is
/// invalid`, a 401). Anything else a failed status says is not a clear "not signed in": when
/// unsure, it is "could not check".
fn says_not_signed_in(said: &str) -> bool {
    let said = said.to_ascii_lowercase();
    [
        "not logged in",
        "not signed in",
        "not authenticated",
        "unauthenticated",
        "no token found",
        "unauthorized",
        "bad credentials",
    ]
    .iter()
    .any(|phrase| said.contains(phrase))
        || (said.contains("token") && said.contains("is invalid"))
}

/// The line that says why a command line failed: the first that starts with a failure mark or
/// says `error`, else the first that is not empty (`gh auth status` starts with the host's name).
/// glab's own (`x gitlab.com: API call failed: …`) is said without its mark and its host. The
/// account's login is never shown, a secret is masked, and only then is the line cut.
pub(crate) fn error_line(stderr: &str, stdout: &str) -> Option<String> {
    let said: Vec<&str> = stderr
        .lines()
        .chain(stdout.lines())
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let marked = |line: &str| {
        line.starts_with("X ")
            || line.starts_with("x ")
            || line.starts_with("✗")
            || line.to_ascii_lowercase().contains("error")
    };
    let line = said.iter().find(|line| marked(line)).or(said.first())?;
    let line = match line.strip_prefix("x ") {
        // The host is said before what it answered: what it answered is the reason.
        Some(rest) => match rest.split_once(": ") {
            Some((host, answered)) if !host.contains(' ') => answered,
            _ => rest,
        },
        None => line,
    };
    Some(cut(&masked(&without_login(line))))
}

/// A line cut to what a row can show.
fn cut(line: &str) -> String {
    line.chars().take(200).collect()
}

/// `line` with the login that follows `account` said by its first letter (`X Timeout trying to log
/// in to github.com account octocat (keyring)`).
fn without_login(line: &str) -> String {
    let Some(at) = line.find(" account ") else {
        return line.to_owned();
    };
    let (before, rest) = line.split_at(at + " account ".len());
    let (login, after) = rest.split_once(' ').unwrap_or((rest, ""));
    let shown = crate::sign_in::account_masked(login).unwrap_or_default();
    format!("{before}{shown} {after}").trim_end().to_owned()
}

/// The cause `gh auth status` prints on its `- Error:` line. For every failure of its API call but
/// a timeout (DNS, refused, a 5xx, a rate limit) gh prints the shape of a bad token (`X Failed to
/// log in…`, `- The token in keyring is invalid.`), with the real cause on that line.
fn gh_cause(said: &str) -> Option<&str> {
    said.lines()
        .map(str::trim)
        .find_map(|line| line.strip_prefix("- Error:"))
        .map(str::trim)
        .filter(|cause| !cause.is_empty())
}

/// Whether the cause of a failed API call is the service refusing the login: a 401, bad
/// credentials or an expired token.
fn refuses_the_login(cause: &str) -> bool {
    let cause = cause.to_ascii_lowercase();
    ["http 401", "bad credentials", "expired", "unauthorized"]
        .iter()
        .any(|phrase| cause.contains(phrase))
}

/// How a time is said: whole seconds, at least one.
pub(crate) fn no_answer(time: Duration) -> String {
    format!(
        "no answer in {} s",
        time.as_secs_f64().ceil().max(1.) as u64
    )
}

/// What a command line's status check says (`program`'s `auth status`, as run). A command line
/// that is not there is the caller's to say.
pub(crate) fn auth_of(program: &str, ran: Result<(bool, String, String), Gh>) -> Auth {
    match ran {
        Ok((true, _, _)) => Auth::SignedIn,
        Ok((false, stdout, stderr)) => {
            let said = format!("{stderr}\n{stdout}");
            // gh says every failure as a bad token: its own cause is what says which it is.
            if program == "gh"
                && let Some(cause) = gh_cause(&said)
            {
                return match refuses_the_login(cause) {
                    true => Auth::NotSignedIn,
                    false => Auth::Unchecked(cut(&masked(cause))),
                };
            }
            match says_not_signed_in(&said) {
                true => Auth::NotSignedIn,
                false => Auth::Unchecked(
                    error_line(&stderr, &stdout)
                        .unwrap_or_else(|| format!("{program} failed without saying why")),
                ),
            }
        }
        Err(Gh::Missing) => Auth::Unchecked(format!("{program} went missing")),
        Err(Gh::Failed(why) | Gh::Cut(why)) => Auth::Unchecked(masked(&why)),
    }
}

/// The sentence of a check that could not be made: for a read, what is shown could not be
/// refreshed; for a write, nothing was written.
pub(crate) fn unchecked(program: &str, why: &str, write: bool) -> String {
    let after = match write {
        true => "nothing was written",
        false => "what is shown could not be refreshed",
    };
    format!("{program} could not be checked: {why}; {after}")
}

/// Whether `gh` is there and signed in: its exit code, and its first error line when it fails
/// without saying it holds no login.
pub(crate) async fn signed_in() -> Result<(), String> {
    signed_in_for(false).await
}

/// `signed_in`, for a write: a check that could not be made says nothing was written.
pub(crate) async fn signed_in_to_write() -> Result<(), String> {
    signed_in_for(true).await
}

pub(crate) async fn signed_in_for(write: bool) -> Result<(), String> {
    match gh(&["auth", "status", "--hostname", "github.com"]).await {
        Err(Gh::Missing) => Err("Flottille cannot find gh, GitHub's command line: install \
             it (https://cli.github.com) and sign in with `gh auth login` to see the pull \
             requests; the rest of Flottille works without it"
            .into()),
        ran => match auth_of("gh", ran) {
            Auth::SignedIn => Ok(()),
            Auth::NotSignedIn => Err("gh is not signed in to github.com: run `gh auth login` \
                 to see the pull requests; the rest of Flottille works without it"
                .into()),
            Auth::Unchecked(why) if budget::waits(&why) => Err(why),
            Auth::Unchecked(why) => Err(unchecked("gh", &why, write)),
        },
    }
}

/// The pull request of `branch`, the newest when there are several; none when there is none.
async fn pull_of(forge: &Forge, branch: &str) -> Result<Option<Pull>, String> {
    match number_of(forge, branch).await? {
        Some(number) => shown_as(number, &view(forge, number).await?).map(Some),
        None => Ok(None),
    }
}

/// The number of the pull request of `branch`, the newest when there are several.
async fn number_of(forge: &Forge, branch: &str) -> Result<Option<u64>, String> {
    let repo = forge.gh_repository();
    let listed = gh_json(&[
        "pr", "list", "-R", &repo, "--head", branch, "--state", "all", "--limit", "1", "--json",
        "number",
    ])
    .await?;
    Ok(listed[0]["number"].as_u64())
}

/// What `gh pr view` says of the pull request `number`.
async fn view(forge: &Forge, number: u64) -> Result<Value, String> {
    let (number, repo) = (number.to_string(), forge.gh_repository());
    gh_json(&["pr", "view", &number, "-R", &repo, "--json", FIELDS]).await
}

/// The pull request `gh pr view` said.
fn shown_as(number: u64, viewed: &Value) -> Result<Pull, String> {
    Pull::of(viewed).ok_or_else(|| format!("gh pr view {number} answered no pull request"))
}

pub(crate) enum Gh {
    Missing,
    /// It could not be run, or was not asked: it did nothing.
    Failed(String),
    /// It was cut before it answered (no answer in time, killed): what it did is not known, which a
    /// write says as such (`cut_writes`).
    Cut(String),
}

/// `gh <args>`: whether it succeeded, its output and its errors. Nothing is asked while GitHub's
/// limit is reached: the failure says until when (`budget`).
pub(crate) async fn gh(args: &[&str]) -> Result<(bool, String, String), Gh> {
    // Boxed, as every call of `gh` is: a tool's call holds the futures of all it may ask, each
    // one whole, and answering a held request already goes deep (`daemon::STACK`).
    Box::pin(async { heard(args, ask(args, false).await).await }).await
}

/// `gh auth status`, asked by the user: made at the limit too, since it says whether another
/// account, with a limit of its own, is signed in now.
pub(crate) async fn gh_status(host: &str) -> Result<(bool, String, String), Gh> {
    let args = ["auth", "status", "--hostname", host];
    budget::asked();
    Box::pin(async { heard(&args, run_gh(&args).await).await }).await
}

/// `ran`, `gh <args>`'s, with what it says of GitHub's limit and of the sign-in heard.
async fn heard(
    args: &[&str],
    ran: Result<(bool, String, String), Gh>,
) -> Result<(bool, String, String), Gh> {
    match &ran {
        Ok((false, _, stderr)) if budget::says_limit(stderr) => {
            return Err(Gh::Failed(budget::refused(None, stderr).await));
        }
        Ok((false, _, stderr)) => shared::failed(stderr),
        Ok((true, stdout, stderr)) => {
            budget::answered();
            if args.starts_with(&["auth", "status"]) && args.contains(&declared::GITHUB) {
                shared::signed_in_as(&format!("{stderr}\n{stdout}"));
            }
        }
        _ => {}
    }
    ran
}

/// Runs `gh <args>` unless GitHub's limit holds it back. `free`, GitHub does not count it while
/// nothing changed: it never waits near the limit.
async fn ask(args: &[&str], free: bool) -> Result<(bool, String, String), Gh> {
    if let Some(said) = budget::reached() {
        return Err(Gh::Failed(said));
    }
    budget::look().await;
    if !free && let Some(said) = budget::holds() {
        return Err(Gh::Failed(said));
    }
    budget::asked();
    run_gh(args).await
}

/// `gh`, as [`gh`] runs it, neither counted nor held back.
async fn run_gh(args: &[&str]) -> Result<(bool, String, String), Gh> {
    run(
        "gh",
        &[
            // Nothing waits for an answer, and nothing but the asked JSON is printed.
            ("GH_PROMPT_DISABLED", "1"),
            ("GH_NO_UPDATE_NOTIFIER", "1"),
            ("NO_COLOR", "1"),
        ],
        &[],
        args,
    )
    .await
}

/// `program <args>`, spawned without a shell with the daemon's environment (the user's own
/// sign-in) but for what is set or removed, cut after `gh_time()`: whether it succeeded, its output
/// and its errors.
async fn run(
    program: &str,
    set: &[(&str, &str)],
    remove: &[&str],
    args: &[&str],
) -> Result<(bool, String, String), Gh> {
    run_for(program, gh_time(), set, remove, args).await
}

/// How long a call of `gh` or `bkt` may take before it is cut.
pub(crate) fn gh_time() -> Duration {
    // Tests shorten it, so that a call that hangs is seen cut without waiting half a minute.
    std::env::var("FLOTTILLE_FORGE_TIMEOUT_MS")
        .ok()
        .and_then(|ms| ms.parse().ok())
        .map_or(GH_TIME, Duration::from_millis)
}

/// `run`, cut after `time`.
async fn run_for(
    program: &str,
    time: Duration,
    set: &[(&str, &str)],
    remove: &[&str],
    args: &[&str],
) -> Result<(bool, String, String), Gh> {
    let ran = crate::timings::waiting(
        crate::timings::Part::Forge,
        run_within(program, time, set, remove, args),
    );
    match ran.await? {
        Some(output) => Ok(output),
        None => Err(Gh::Cut(no_answer(time))),
    }
}

/// `run`, cut after `time`: none when it was cut, which a caller that must tell a slow call from a
/// failed one reads.
async fn run_within(
    program: &str,
    time: Duration,
    set: &[(&str, &str)],
    remove: &[&str],
    args: &[&str],
) -> Result<Option<(bool, String, String)>, Gh> {
    let mut command = tokio::process::Command::new(program);
    command.args(args).envs(set.iter().copied());
    for name in remove {
        command.env_remove(name);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true);
    let child = crate::children::spawn(&mut command).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => Gh::Missing,
        _ => Gh::Failed(error.to_string()),
    })?;
    let started = std::time::Instant::now();
    let waited = tokio::time::timeout(time, child.wait_with_output()).await;
    Reads::ran(started.elapsed());
    match waited {
        // Killed from outside: it said nothing, which is not a refusal.
        Ok(Ok(output)) if output.status.signal().is_some() => {
            Err(Gh::Cut("it was killed before it answered".into()))
        }
        Ok(Ok(output)) => {
            let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
            if !output.status.success() {
                crate::incidents::failed(program, args, Some(&stderr));
            }
            Ok(Some((
                output.status.success(),
                String::from_utf8_lossy(&output.stdout).into_owned(),
                stderr,
            )))
        }
        Ok(Err(error)) => Err(Gh::Cut(error.to_string())),
        Err(_) => {
            crate::incidents::failed(program, args, None);
            Ok(None)
        }
    }
}

/// `gh <args>`'s JSON, or a sentence saying why there is none, masked.
pub(crate) async fn gh_json(args: &[&str]) -> Result<Value, String> {
    let shown = args[..2].join(" ");
    match gh(args).await {
        Ok((true, stdout, _)) => serde_json::from_str(&stdout)
            .map_err(|error| format!("gh {shown} answered what is not JSON: {error}")),
        Ok((false, _, stderr)) => {
            let said = stderr.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
            Err(format!("gh {shown} failed: {}", masked_cut(said, 300)))
        }
        Err(Gh::Missing) => Err("Flottille cannot find gh".into()),
        Err(Gh::Failed(why)) if budget::waits(&why) => Err(why),
        Err(Gh::Failed(why) | Gh::Cut(why)) => Err(format!("gh {shown}: {why}")),
    }
}

/// What ended every comment and body Flottille posted for an agent on GitHub and Bitbucket before
/// its posts were recorded (`posts`): an HTML comment. Nothing posts it any more, but a text that
/// still ends with it was an agent's, and is read so.
pub(crate) const MARKER: &str = "<!-- flottille -->";
/// The same on Jira, where it was a short visible line.
pub(crate) const FOOTER: &str = "— posted by a Flottille agent";
/// How a text posted by an agent is said where it is shown to another.
pub(crate) const BY_AGENT: &str = "posted by an agent";

/// A text read from a forge or a tracker, without the old mark of Flottille, and whether it had
/// one: an agent of Flottille posted it. A person's comment that ends with the mark is taken for
/// an agent's, which is accepted.
pub(crate) fn unmarked(text: &str) -> (&str, bool) {
    let text = text.trim_end();
    for end in [MARKER, FOOTER] {
        if let Some(body) = text.strip_suffix(end) {
            return (body.trim_end(), true);
        }
    }
    (text, false)
}

/// Masked of the daemon's secrets, and of every token shaped like one.
pub(crate) fn masked(text: &str) -> String {
    let env: std::collections::BTreeMap<OsString, OsString> = std::env::vars_os().collect();
    secrets::mask(text, &env)
}

/// `text` masked as `masked` does, then kept to its first `chars` characters. The only order: a
/// cut made first would leave a part of a secret too short to be known as one.
pub(crate) fn masked_cut(text: &str, chars: usize) -> String {
    masked(text).chars().take(chars).collect()
}

/// What the protocol shows of a workspace's forges (`docs/protocol.md`, `workspace.forge`).
fn state_of(workspace: &Workspace, read: &Read) -> Value {
    json!({
        "project": workspace.project,
        "workspace": workspace.name,
        "branch": workspace.branch,
        "read_at": now_ms(),
        "problem": read.problem,
        "repositories": read.repositories.iter().map(|r| json!({
            "path": r.path,
            "branch": r.branch,
            "remote": r.remote,
            "forge": r.forge.as_ref().map(Forge::kind),
            "repository": r.forge.as_ref().map(Forge::slug),
            "note": r.note,
            "pull_request": r.pull.as_ref().map(Pull::to_json),
            "error": r.error,
        })).collect::<Vec<_>>(),
    })
}

/// The repositories of a workspace, in the checkouts its copies are of, as `read` takes
/// them, with the forges `project` declares (none when its file cannot be read, which the rest of
/// Flottille says in its own words).
pub async fn repositories_of(workspace: &Workspace, project: Option<&Project>) -> Vec<Checkout> {
    let checkouts = workspaces::checkouts(workspace, project).await;
    repositories_in(workspace, project, &checkouts)
}

/// `repositories_of`, its copies known to be of `checkouts`.
pub fn repositories_in(
    workspace: &Workspace,
    project: Option<&Project>,
    checkouts: &workspaces::Checkouts,
) -> Vec<Checkout> {
    workspace
        .repositories
        .iter()
        .map(|r| {
            let declared = project
                .and_then(|p| p.repositories.iter().find(|d| d.path == r.path))
                .and_then(|d| d.forge.clone());
            Checkout {
                path: r.path.clone(),
                folder: checkouts.of(&r.path),
                remote: r.base.remote.clone(),
                declared,
            }
        })
        .collect()
}

/// What the daemon keeps of each workspace's forges, in memory: the last state read, who watches
/// it, and when it is read again.
#[derive(Default)]
pub struct Forges {
    entries: crate::locks::Lock<HashMap<i64, Entry>>,
    /// The account of `gh` (`shared::accounts`) the entries' waits were set under.
    accounts: std::sync::atomic::AtomicU64,
    /// The pull requests `forge show` read in the last 30 s, by `kept_key` (`reads`).
    pulls: Kept<Pull>,
}

impl Forges {
    /// A tool wrote on the forge: what is kept of the pull requests is read again.
    fn wrote(&self) {
        self.pulls.drop_all();
        shared::wrote();
    }
}

#[derive(Default)]
struct Entry {
    project: String,
    name: String,
    state: Option<Value>,
    watchers: usize,
    /// Reads that failed in a row: each doubles the wait before the next one.
    failures: u32,
    next_at: u64,
    reading: bool,
}

/// `workspace.forge`.
pub async fn call(daemon: Arc<Daemon>, params: Value) -> Result<Value, Failure> {
    let asked: WorkspaceForge = serde_json::from_value(params)?;
    let workspace = daemon
        .read(|store| store.workspace(&asked.project, &asked.name))?
        .ok_or_else(|| {
            Failure::new(
                "not-found",
                format!(
                    "project {} has no workspace named {}",
                    asked.project, asked.name
                ),
            )
        })?;
    Ok(state(&daemon, &workspace).await)
}

/// The workspace's forge state: the last one read when it is fresh, else read now.
pub async fn state(daemon: &Arc<Daemon>, workspace: &Workspace) -> Value {
    let kept = daemon
        .forges
        .entries
        .lock()
        .unwrap()
        .get(&workspace.id)
        .and_then(|entry| entry.state.clone());
    if let Some(state) = kept {
        let github = state["repositories"]
            .as_array()
            .is_some_and(|all| all.iter().any(|r| r["forge"] == "github"));
        // At GitHub's limit, what was read last is what is known until the reset.
        if now_ms().saturating_sub(state["read_at"].as_u64().unwrap_or(0)) < EVERY_MS
            || (github && budget::until().is_some())
        {
            return state;
        }
    }
    refresh(daemon, workspace, false).await
}

/// Reads the workspace's forges now and keeps what was read; an event says when it changed.
/// `own`, the daemon reads it for those that watch it; else someone asked for it now.
async fn refresh(daemon: &Arc<Daemon>, workspace: &Workspace, own: bool) -> Value {
    budget::counted("workspaces", own, refresh_read(daemon, workspace, true))
        .await
        .0
}

/// `refresh`, with what was read: from what every reader shares when `shared`, else all of it
/// now.
async fn refresh_read(daemon: &Arc<Daemon>, workspace: &Workspace, shared: bool) -> (Value, Read) {
    let project = projects::load_project(daemon, &workspace.project).ok();
    let obsolete = project.as_ref().is_some_and(|p| {
        p.obsolete
            .iter()
            .any(|o| o == flottille_core::project::OBSOLETE_FORGES)
    });
    let (workspace, heads) = workspaces::follow(daemon, workspace.clone()).await;
    let repositories = repositories_of(&workspace, project.as_ref()).await;
    let read = read_as(
        &repositories,
        &workspaces::branches(&workspace, &heads),
        obsolete,
        shared,
    )
    .await;
    let state = state_of(&workspace, &read);
    let now = now_ms();
    let previous = {
        let mut entries = daemon.forges.entries.lock().unwrap();
        let entry = entries.entry(workspace.id).or_default();
        entry.project = workspace.project.clone();
        entry.name = workspace.name.clone();
        entry.reading = false;
        let github = repositories.iter().any(on_github);
        // What waits for GitHub's limit did not fail.
        let waits = (read.repositories.iter())
            .filter_map(|repository| repository.error.as_deref())
            .chain(read.problem.as_deref())
            .any(budget::waits);
        entry.failures = match read.failed() {
            // GitHub's limit is no failure of the workspace's: its reads go on at the reset.
            true if waits => entry.failures,
            true => entry.failures.saturating_add(1),
            false => 0,
        };
        entry.next_at = (budget::until().filter(|_| github))
            .unwrap_or(now + (EVERY_MS << entry.failures.min(8)).min(LONGEST_MS));
        // Cut by GitHub's limit, a read says nothing: what was read last stands meanwhile.
        if waits && let Some(kept) = &entry.state {
            return (kept.clone(), read);
        }
        entry.state.replace(state.clone())
    };
    let same = |a: &Value, b: &Value| {
        let (mut a, mut b) = (a.clone(), b.clone());
        a["read_at"] = Value::Null;
        b["read_at"] = Value::Null;
        a == b
    };
    // A workspace with no forge to read has nothing to say until it has one.
    let changed = match &previous {
        None => read.problem.is_some() || read.repositories.iter().any(|r| r.forge.is_some()),
        Some(previous) => !same(previous, &state),
    };
    if changed {
        if let Some(problem) = &read.problem
            && previous
                .as_ref()
                .is_none_or(|p| p["problem"] != problem.as_str())
        {
            eprintln!("flottille daemon: forges: {problem}");
        }
        if let Err(error) = daemon.emit("workspace.forge", state.clone()) {
            eprintln!("flottille daemon: workspace.forge: {error}");
        }
    }
    (state, read)
}

/// Whether the project declares the repository on GitHub.
pub(crate) fn on_github(checkout: &Checkout) -> bool {
    matches!(checkout.declared, Some(RepositoryForge::Github { .. }))
}

/// A client watching a workspace: while one does, the daemon reads its forges again about once
/// a minute. Dropped when the client's connection closes.
pub struct Watch {
    daemon: Arc<Daemon>,
    id: i64,
}

pub fn watch(daemon: &Arc<Daemon>, workspace: &Workspace) -> Watch {
    let mut entries = daemon.forges.entries.lock().unwrap();
    let entry = entries.entry(workspace.id).or_default();
    entry.project = workspace.project.clone();
    entry.name = workspace.name.clone();
    entry.watchers += 1;
    Watch {
        daemon: daemon.clone(),
        id: workspace.id,
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(entry) = self.daemon.forges.entries.lock().unwrap().get_mut(&self.id) {
            entry.watchers = entry.watchers.saturating_sub(1);
        }
    }
}

/// Reads again the watched workspaces whose time has come (from the sweep).
pub fn poll(daemon: &Arc<Daemon>) {
    budget::check(daemon);
    // Signed in as another: what waited for the limit of the one before waits no more.
    let accounts = shared::accounts();
    let before = (daemon.forges.accounts).swap(accounts, std::sync::atomic::Ordering::SeqCst);
    if before != accounts {
        for entry in daemon.forges.entries.lock().unwrap().values_mut() {
            entry.next_at = 0;
        }
    }
    let now = now_ms();
    let due: Vec<(String, String)> = daemon
        .forges
        .entries
        .lock()
        .unwrap()
        .values_mut()
        .filter(|entry| entry.watchers > 0 && !entry.reading && entry.next_at <= now)
        .map(|entry| {
            entry.reading = true;
            (entry.project.clone(), entry.name.clone())
        })
        .collect();
    for (project, name) in due {
        let daemon = daemon.clone();
        tokio::spawn(async move {
            match daemon.read(|store| store.workspace(&project, &name)) {
                Ok(Some(workspace)) => {
                    let declared = projects::load_project(&daemon, &project).ok();
                    let github = repositories_of(&workspace, declared.as_ref())
                        .await
                        .iter()
                        .any(on_github);
                    // What was read last stands until the reset.
                    if let Some(until) = budget::until().filter(|_| github) {
                        let mut entries = daemon.forges.entries.lock().unwrap();
                        if let Some(entry) = entries.get_mut(&workspace.id) {
                            entry.reading = false;
                            entry.next_at = until;
                        }
                        return;
                    }
                    refresh(&daemon, &workspace, true).await;
                }
                // Removed: nothing to read any more.
                _ => {
                    let mut entries = daemon.forges.entries.lock().unwrap();
                    entries.retain(|_, e| e.project != project || e.name != name);
                }
            }
        });
    }
}

/// A call of `forge`: its action and what the action takes.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ForgeCall {
    action: String,
    workspace: Option<String>,
    repository: Option<String>,
    number: Option<u64>,
    state: Option<String>,
    branch: Option<String>,
    /// run: where a `branch` left out was taken from (`workspace` or `folder`), put in the call by
    /// Flottille before the gate; an agent's own is dropped.
    branch_from: Option<String>,
    detail: Option<String>,
    /// show: read the pull request again even if it was read in the last 30 s; list: read the
    /// forge, not what the rounds keep.
    #[serde(default)]
    fresh: bool,
    title: Option<String>,
    body: Option<String>,
    /// create: opened as a draft; edit: `false` marks it ready for review, `true` makes it a
    /// draft again.
    draft: Option<bool>,
    /// create: reviewers besides the project's.
    reviewers: Option<Vec<String>>,
    /// create: labels (GitHub).
    labels: Option<Vec<String>>,
    /// create: the source branch is deleted when the pull request is merged.
    delete_branch_on_merge: Option<bool>,
    /// people: words the names, nicknames, identifiers and e-mails of the people held.
    query: Option<String>,
    /// edit: reviewers asked, reviewers taken off.
    reviewers_add: Option<Vec<String>>,
    reviewers_remove: Option<Vec<String>>,
    /// edit: labels put on, labels taken off (GitHub).
    labels_add: Option<Vec<String>>,
    labels_remove: Option<Vec<String>>,
    /// edit: the branch it goes into.
    base: Option<String>,
    /// list: whose pull requests, as the forge names them.
    author: Option<String>,
    /// list: the first and the last day they were merged.
    since: Option<String>,
    until: Option<String>,
    /// merge: why the user lets a pull request whose checks or review block it be merged; the
    /// gate held the call for them.
    waive: Option<String>,
    /// merge: what an exception of the session's does to it (`exceptions.rs`). Never an argument
    /// of the agent's.
    #[serde(skip)]
    excepted: Excepted,
    /// The agent that makes the call, so that what it changes is recorded as its own
    /// (`posts::record_change`). Never an argument of the agent's.
    #[serde(skip)]
    pub(crate) agent: String,
    /// comment: at the user's gesture ([`post_comment`]), recorded by the id the forge gave, never
    /// by its words. Never an argument of the agent's.
    #[serde(skip)]
    by_id_only: bool,
    /// edit, merge: what the gate let through with the call (`stacked::read_before`): the
    /// repository, the workspace's base and the branch the pull request goes into, the same
    /// when no base moves. Never an argument of the agent's.
    #[serde(skip)]
    rebased: Option<[String; 3]>,
    /// merge: `squash` (the default), `merge` or `rebase`; the gate refused any other.
    method: Option<String>,
    /// merge by squash: the squashed commit's message, its subject on the first line; the gate
    /// refused it with another method.
    message: Option<String>,
    /// close, reopen: posted on the pull request first.
    comment: Option<String>,
    /// review: `comment`, `approve` or `request_changes` (`REVIEW_VERDICTS`).
    verdict: Option<String>,
    /// review: comments on lines of the diff.
    comments: Option<Vec<review::Inline>>,
    /// close, merge: also delete the pull request's branch on the forge. For merge, left out
    /// follows the pull request's wish and the project's setting.
    delete_branch: Option<bool>,
    /// subscribe: the events it waits for (`EVENTS`).
    events: Option<Vec<String>>,
    /// create: `false` opens it without the automatic subscription.
    subscribe: Option<bool>,
    /// subscribe: whose reviews and comments count (`subscriptions::FROM`).
    from: Option<String>,
    /// subscribe: a deadline, in minutes; none when left out.
    minutes: Option<u64>,
    /// subscribe, a bot's: the task the watch belongs to (`bot_tasks::watch_refusal`).
    task: Option<u64>,
    /// unsubscribe: a session the agent follows (`agent_launch` with `follow`), to stop following.
    session: Option<String>,
    /// run: what to run, as `pipelines` lists it.
    pipeline: Option<String>,
    /// run: the pipeline's variables, the workflow's inputs.
    variables: Option<Vec<pipelines::Variable>>,
    /// run: follow the run started, which wakes the agent when it ends (the default).
    follow: Option<bool>,
    /// run_view, run_logs, follow_run, stop, step, unsubscribe: the run's number.
    run: Option<u64>,
    /// run_logs, step: a step's (a job's) name or id.
    step: Option<String>,
    /// step: `start` or `rerun`.
    #[serde(rename = "do")]
    verb: Option<String>,
    /// reply, resolve: the review thread, as `show` with `detail: full` names it.
    thread: Option<threads::ThreadId>,
    /// resolve: `true` resolves the thread, `false` opens it again.
    resolved: Option<bool>,
}

/// What an exception of the session's does to a merge (`exceptions.rs`).
#[derive(Debug, Default)]
pub(crate) enum Excepted {
    #[default]
    No,
    /// The card of an ask is being made: what would be merged and what blocks it are read and
    /// told (`MergeRead`), and nothing is merged.
    Read,
    /// The session holds the exception for the pull request of this scope: that one alone is
    /// merged past what blocks it, while its head and what blocks it are what the user read.
    Holds(flottille_core::approval::Scope),
}

impl Excepted {
    /// Whether the pull request `number` of `branch` in the repository `path` is the one the
    /// session's exception is for.
    fn covers(&self, path: &str, branch: &str, number: u64) -> bool {
        matches!(self, Excepted::Holds(scope)
            if scope.repository == path && scope.branch == branch && scope.pull == Some(number))
    }

    /// Whether the pull request the exception is for is, at `head` and blocked by `blocks`, what
    /// the user read on the card: a commit pushed or a blocker come since are not covered.
    /// A head neither side knows covers nothing: it would cover any commit.
    fn as_read(&self, head: Option<&str>, blocks: Option<&str>) -> bool {
        matches!((self, head), (Excepted::Holds(scope), Some(head))
            if scope.head.as_deref() == Some(head) && scope.blocks.as_deref() == blocks)
    }

    /// The refusal of a merge of the pull request the exception was for, which changed since the
    /// user allowed it.
    fn changed(&self, number: &str, branch: &str, slug: &str, blocks: &str) -> String {
        let Excepted::Holds(scope) = self else {
            return String::new();
        };
        let head = scope
            .head
            .as_deref()
            .map_or("an unknown head".to_owned(), |head| {
                head.chars().take(7).collect()
            });
        let then = scope.blocks.as_deref().unwrap_or("nothing");
        format!(
            "refused: the pull request #{number} of {branch} in {slug} is not merged: {blocks}; \
             the session's exception covers it as the user read it, at {head} while {then}, and \
             it changed since: ask again with exception if it should still be merged past it, \
             or wait for its checks"
        )
    }

    fn reads(&self) -> bool {
        matches!(self, Excepted::Read)
    }
}

/// The pull request a merge would merge and what blocks it, as Flottille read it on the forge:
/// what the card of an exception's ask says.
#[derive(Debug, serde::Serialize, Deserialize)]
pub struct MergeRead {
    /// The repository's path in the project.
    pub repository: String,
    pub slug: String,
    pub branch: String,
    pub base: String,
    pub number: u64,
    /// Its head commit, when the forge said it.
    pub head: Option<String>,
    /// What blocks it; none when nothing does.
    pub blocks: Option<String>,
    /// The forge bypasses its branch protection for the user (`gh pr merge --admin`); Bitbucket
    /// has no such bypass, and its own merge checks still answer.
    pub bypass: bool,
}

impl MergeRead {
    fn said(&self) -> Outcome {
        Outcome::Done(serde_json::to_string(self).unwrap_or_default())
    }
}

/// What a merge of `args` would merge and what blocks it, read on the forge, nothing merged.
pub async fn merge_read(
    daemon: &Arc<Daemon>,
    place: &Place,
    args: &Value,
) -> Result<MergeRead, String> {
    let mut asked: ForgeCall = match arguments("forge", args.clone()) {
        Ok(asked) => asked,
        Err(Outcome::Done(why) | Outcome::Refused(why) | Outcome::Invalid(why))
        | Err(Outcome::Failed(why) | Outcome::Unknown(why) | Outcome::Held(why)) => {
            return Err(why);
        }
    };
    asked.excepted = Excepted::Read;
    match forge_write(daemon, place, asked).await {
        Outcome::Done(said) => serde_json::from_str(&said).map_err(|error| error.to_string()),
        Outcome::Refused(why)
        | Outcome::Invalid(why)
        | Outcome::Failed(why)
        | Outcome::Unknown(why)
        | Outcome::Held(why) => Err(why),
    }
}

impl ForgeCall {
    /// Whether the gate let the call move the base of `repository` from `from` to `to`.
    fn rebases(&self, repository: &str, from: &str, to: &str) -> bool {
        self.rebased
            .as_ref()
            .is_some_and(|rebased| *rebased == [repository, from, to])
    }

    fn method(&self) -> &str {
        self.method.as_deref().unwrap_or(MERGE_METHODS[0])
    }

    /// Why the call cannot be done whatever the forge says, before the user is asked: a
    /// reviewer, a label or a base that would be an option of the command line, an `edit` that
    /// changes nothing.
    pub(crate) fn malformed(&self) -> Option<String> {
        let lists = [
            ("reviewers", &self.reviewers, false),
            ("reviewers_add", &self.reviewers_add, false),
            ("reviewers_remove", &self.reviewers_remove, false),
            ("labels", &self.labels, true),
            ("labels_add", &self.labels_add, true),
            ("labels_remove", &self.labels_remove, true),
        ];
        for (key, names, label) in lists {
            for name in names.iter().flatten() {
                // Each is one value of a `--reviewer` or `--label`, never an option of its own;
                // the forge's commands split a value at its commas. A reviewer may be a display
                // name, with spaces: it is found among the forge's people before it is sent.
                let blank = name.trim().is_empty();
                if blank || name.starts_with('-') || name.contains([',', '\n']) {
                    let what = match label {
                        true => "one label, not starting with -, without comma",
                        false => {
                            "one person, by name, nickname or e-mail, not starting with -, \
                             without comma"
                        }
                    };
                    return Some(format!("refused: {key}: {name:?} is not {what}"));
                }
            }
        }
        if let Some(base) = &self.base
            && !branch_name(base)
        {
            return Some(format!(
                "refused: base: {base:?} is not one branch name: git's rules refuse a space, a \
                 control character, .., ~ ^ : ? * [ \\ @{{, a leading - or /, a trailing / . or \
                 .lock, and // ; so does the forge's address, with #"
            ));
        }
        if self.action == "review"
            && let Some(why) = review::malformed(self)
        {
            return Some(why);
        }
        if matches!(self.action.as_str(), "reply" | "resolve")
            && let Some(why) = threads::malformed(self)
        {
            return Some(why);
        }
        if self.action == "edit" && !self.changes() {
            return Some(
                "refused: forge edit needs at least one of title, body, draft, reviewers_add, \
                 reviewers_remove, labels_add, labels_remove or base: what changes"
                    .into(),
            );
        }
        None
    }

    /// Whether an `edit` changes something.
    fn changes(&self) -> bool {
        let given = |list: &Option<Vec<String>>| list.as_ref().is_some_and(|l| !l.is_empty());
        self.title.is_some()
            || self.body.is_some()
            || self.draft.is_some()
            || given(&self.reviewers_add)
            || given(&self.reviewers_remove)
            || given(&self.labels_add)
            || given(&self.labels_remove)
            || self.base.is_some()
    }
}

/// Whether `name` is one branch name by git's rules for a reference (`git check-ref-format`), and
/// fit to be a path of the forge's API: the base is read there before it is written.
pub(crate) fn branch_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['-', '/'])
        && !name.ends_with(['/', '.'])
        && !name.ends_with(".lock")
        && !["..", "//", "@{"].iter().any(|bad| name.contains(bad))
        && !name.contains(['~', '^', ':', '?', '*', '[', '\\', '#'])
        && !name.contains(|c: char| c.is_whitespace() || c.is_control())
        && name != "@"
}

/// `why`, the failure of a later step of a write, and what the earlier steps had already changed.
pub(crate) fn after(why: String, done: &[&str]) -> String {
    match done {
        [] => why,
        done => format!(
            "{why}; {} had already changed the pull request before it failed: read it with \
             forge show before going on",
            done.join(" and ")
        ),
    }
}

/// `names` and then those of `more` that `names` has not, in order.
fn without_twice(names: &[String], more: &Option<Vec<String>>) -> Vec<String> {
    let mut all = names.to_vec();
    for name in more.iter().flatten() {
        if !all.contains(name) {
            all.push(name.clone());
        }
    }
    all
}

/// Why the branch `branch` of the workspace in the repository `path` must stay whatever is said:
/// the workspace resumed it (it was the user's before), or another workspace is on it.
pub(crate) fn keep_because(
    daemon: &Daemon,
    project: &str,
    workspace: &Workspace,
    path: &str,
    branch: &str,
) -> Option<String> {
    if workspace
        .repositories
        .iter()
        .any(|r| r.path == path && r.resumed)
    {
        return Some("it existed before the workspace".to_owned());
    }
    daemon
        .read(|store| store.workspaces(Some(project)))
        .unwrap_or_default()
        .into_iter()
        .find(|w| {
            w.name != workspace.name
                && w.branch == branch
                && w.repositories.iter().any(|r| r.path == path)
        })
        .map(|other| format!("the workspace {} is on it", other.name))
}

/// The workspace a `create` or `merge` writes for and the repository it takes, as `forge_write`
/// takes them: the one named, else the workspace's only one. For the card, which is read before.
pub(crate) fn write_target(
    daemon: &Daemon,
    place: &Place,
    workspace: Option<&str>,
    repository: Option<&str>,
) -> Option<(Workspace, String)> {
    let name = workspace_named(daemon, place, workspace, "forge").ok()?;
    let workspace = daemon
        .read(|store| store.workspace(&place.project, &name))
        .ok()??;
    let path = match (repository, workspace.repositories.as_slice()) {
        (Some(path), _) => path.to_owned(),
        (None, [only]) => only.path.clone(),
        (None, _) => return None,
    };
    Some((workspace, path))
}

/// What a merge does with the pull request's source branch, as far as the call and the project
/// say it (`docs/tools.md`, "The forge"): the call's `delete_branch`, else what was kept for that
/// pull request at its creation, else the repository's project setting; and the reason the branch
/// must stay whatever they say.
pub(crate) struct Deletion {
    pub asked: Option<bool>,
    pub setting: bool,
    /// The branch is somebody's else's: the workspace resumed it, or another is on it.
    pub keep_because: Option<String>,
}

/// What became of the branch.
pub(crate) enum Branch {
    Kept,
    Delete,
    Left(String),
}

impl Deletion {
    /// Whether the branch of the pull request `number` is to be deleted at its merge.
    pub fn decide(&self, daemon: &Daemon, on: (&str, &str, &str, &str)) -> Branch {
        let wanted = self
            .asked
            .unwrap_or_else(|| self.setting || crate::posts::delete_branch_kept(daemon, on));
        match (wanted, &self.keep_because) {
            (false, _) => Branch::Kept,
            (true, None) => Branch::Delete,
            (true, Some(why)) => Branch::Left(why.clone()),
        }
    }
}

impl Branch {
    /// What the answer of a merge adds about the branch, `branch` being its name.
    pub fn said(&self, branch: &str) -> String {
        let branch = masked(branch);
        match self {
            Branch::Kept => String::new(),
            Branch::Delete => format!(", and its branch {branch} was deleted"),
            Branch::Left(why) => format!(", and its branch {branch} was left: {why}"),
        }
    }
}

/// The reading of a merge by `method` that the repository does not allow, naming those it does,
/// and the forge's own strategies that no method reaches, as the forge calls them.
fn method_refused(slug: &str, method: &str, allowed: &[&str], others: &[String]) -> String {
    fn listed<S: AsRef<str>>(words: &[S]) -> String {
        match words {
            [] => String::new(),
            [one] => one.as_ref().to_owned(),
            [rest @ .., last] => format!(
                "{} and {}",
                rest.iter()
                    .map(AsRef::as_ref)
                    .collect::<Vec<_>>()
                    .join(", "),
                last.as_ref()
            ),
        }
    }
    let own = format!(
        "its own strategies {} (no method reaches them)",
        listed(others)
    );
    let allowed = match (allowed.is_empty(), others.is_empty()) {
        (true, true) => "none of squash, merge and rebase".to_owned(),
        (true, false) => format!("none of squash, merge and rebase, only {own}"),
        (false, true) => format!("{} (method)", listed(allowed)),
        (false, false) => format!("{} (method), and {own}", listed(allowed)),
    };
    format!("{slug} does not allow merging by {method}: it allows {allowed}; nothing was merged")
}

/// What `forge checks` says after the state it read.
const ONLY_READ: &str = "\nNothing was started again: forge checks only reads. forge \
    {\"action\": \"rerun\"} starts the failed jobs again.\n";

/// `forge`, once the gate let it through: the pull requests of the project's repositories, read
/// and written through the user's own `gh` or `bkt`. Never a repository outside the agent's
/// place. `pinned` is what the gate read of the call when it let it through (`gate::Ask::pin`).
pub async fn forge(
    daemon: &Arc<Daemon>,
    agent: &str,
    place: &Place,
    args: Value,
    pinned: &[String],
) -> Outcome {
    let mut asked: ForgeCall = match arguments("forge", args) {
        Ok(asked) => asked,
        Err(refusal) => return refusal,
    };
    asked.agent = agent.to_owned();
    asked.rebased = <[String; 3]>::try_from(pinned.to_vec()).ok();
    if asked.follow.is_some() && asked.action != "run" {
        return Outcome::Refused(format!(
            "refused: forge {} takes no follow: follow is for run",
            asked.action
        ));
    }
    match (asked.action.as_str(), asked.number) {
        ("list", _) => forge_list(daemon, place, asked).await,
        ("people", _) => forge_people(daemon, place, asked).await,
        ("show" | "checks", number) => {
            // Until 0.7.3 `checks` started the failed jobs again: it says that it only read.
            let checks = asked.action == "checks";
            asked.fresh |= checks;
            let shown = match number {
                None => forge_read(daemon, place, asked).await,
                Some(number) => forge_show(daemon, place, asked, number).await,
            };
            match shown {
                Outcome::Done(text) => {
                    let read = if checks { ONLY_READ } else { "" };
                    Outcome::Done(text + read + &subscriptions_text(daemon, agent))
                }
                other => other,
            }
        }
        ("subscribe", _) => forge_subscribe(daemon, agent, place, asked).await,
        ("unsubscribe", _) => forge_unsubscribe(daemon, agent, place, asked),
        ("create", _) => {
            let (subscribe, workspace, repository) = (
                asked.subscribe != Some(false),
                asked.workspace.clone(),
                asked.repository.clone(),
            );
            let written = forge_write(daemon, place, asked).await;
            daemon.forges.wrote();
            match written {
                Outcome::Done(text) if subscribe => {
                    let said = created(daemon, agent, place, workspace, repository).await;
                    Outcome::Done(text + &said)
                }
                other => other,
            }
        }
        ("merge" | "rerun", _) => {
            let mut asked = asked;
            if asked.action == "merge"
                && let Some(held) = crate::exceptions::merge_held(daemon, agent)
            {
                asked.excepted = Excepted::Holds(held);
            }
            let written = forge_write(daemon, place, asked).await;
            daemon.forges.wrote();
            written
        }
        ("comment" | "edit", _) => {
            let written = forge_note(daemon, agent, place, asked).await;
            daemon.forges.wrote();
            written
        }
        ("close" | "reopen", _) => {
            let written = forge_close(daemon, agent, place, asked).await;
            daemon.forges.wrote();
            written
        }
        ("review", _) => {
            let written = review::review(daemon, place, asked).await;
            daemon.forges.wrote();
            written
        }
        ("reply" | "resolve", _) => {
            let written = threads::call(daemon, place, asked).await;
            daemon.forges.wrote();
            written
        }
        (action, _) if pipelines::ACTIONS.contains(&action) => {
            // A run started or stopped changes the checks of the pull request it is for.
            let done = pipelines::call(daemon, agent, place, asked).await;
            daemon.forges.wrote();
            done
        }
        (action, _) => Outcome::Refused(format!(
            "refused: forge has no action {action:?}: its actions are {}",
            crate::gate::FORGE_ACTIONS
        )),
    }
}

/// A pull request the agent just opened subscribes it, a session, to the events Settings and the
/// project set (`docs/extensions.md`, "Automatic subscriptions"), from people: what its answer
/// says of it, nothing when no event is set or the agent is no session.
async fn created(
    daemon: &Arc<Daemon>,
    agent: &str,
    place: &Place,
    workspace: Option<String>,
    repository: Option<String>,
) -> String {
    let session = daemon
        .read(|store| store.agent(agent))
        .ok()
        .flatten()
        // A child an agent of another machine launched has no parent here, and is no session.
        .is_some_and(|agent| agent.parent_here().is_none() && agent.depth == 0);
    let events = crate::extensions::subscribed_on_create(daemon, &place.project);
    if !session || events.is_empty() {
        return String::new();
    }
    let call = json!({"action": "subscribe", "workspace": workspace, "repository": repository,
        "events": events, "from": "people"});
    let asked: ForgeCall = match arguments("forge", call) {
        Ok(asked) => asked,
        Err(_) => return String::new(),
    };
    match forge_subscribe(daemon, agent, place, asked).await {
        Outcome::Done(_) => format!("\n{}", crate::extensions::pull_sentence(&events, "")),
        Outcome::Refused(why) | Outcome::Invalid(why) | Outcome::Failed(why) => format!(
            "\nYou are not subscribed to it: {}; forge subscribe subscribes you.",
            why.trim_start_matches("refused: ")
        ),
        _ => String::new(),
    }
}

/// What `forge show` ends with: the agent's subscriptions, when it has some.
fn subscriptions_text(daemon: &Daemon, agent: &str) -> String {
    let mine: Vec<_> = crate::subscriptions::of(daemon, agent)
        .into_iter()
        .filter(|s| s.source == "forge")
        .collect();
    let following = crate::subscriptions::following(daemon, agent, None);
    let runs = followed::of(daemon, agent, None, None);
    if mine.is_empty() && following.is_empty() && runs.is_empty() {
        return String::new();
    }
    let mut text = "\nYour subscriptions:\n".to_owned();
    for subscription in runs {
        text.push_str(&format!(
            "- {}: until it ends\n",
            followed::named(&subscription.target)
        ));
    }
    for subscription in following {
        text.push_str(&format!(
            "- {}{}\n",
            crate::subscriptions::named(&subscription),
            if subscription.seen["paused"] == true {
                format!(
                    " (paused: you two wrote to each other {} times without the user; a message \
                     of theirs to either resumes it)",
                    crate::subscriptions::EXCHANGES
                )
            } else {
                String::new()
            }
        ));
    }
    for subscription in mine {
        let from = match subscription.from.as_str() {
            "people" => " (from people)",
            _ => "",
        };
        text.push_str(&format!(
            "- {}: {}{from}, {}\n",
            target_named(&subscription.target),
            subscription.events.join(", "),
            crate::subscriptions::lasts(&subscription)
        ));
    }
    text
}

/// The branches an agent's call is reading or opening the pull request of right now, by
/// (project, repository, branch), each with how many calls hold it: what the rounds see of that
/// pull request opening meanwhile is that call's, never one opened another way
/// (`docs/extensions.md`, "Automatic subscriptions"). Held for the call alone: what must outlive
/// it, across a restart, is `opened_pulls` in the store.
static OWN: crate::locks::Lock<std::collections::BTreeMap<(String, String, String), usize>> =
    crate::locks::Lock::named("OWN", std::collections::BTreeMap::new());

/// A branch held by an agent's call: let go when dropped.
pub(crate) struct Own {
    key: (String, String, String),
}

impl Own {
    fn hold(project: &str, repository: &str, branch: &str) -> Own {
        let key = (project.to_owned(), repository.to_owned(), branch.to_owned());
        *OWN.lock().unwrap().entry(key.clone()).or_default() += 1;
        Own { key }
    }
}

impl Drop for Own {
    fn drop(&mut self) {
        let mut own = OWN.lock().unwrap();
        if let Some(count) = own.get_mut(&self.key) {
            *count -= 1;
            if *count == 0 {
                own.remove(&self.key);
            }
        }
    }
}

/// The workspaces a stored pull request is the own of: on their branch, in a repository they hold
/// (another repository can have a branch of the same name), and not from a fork (a fork's branch
/// of the same name is someone else's).
pub(crate) fn workspaces_of(
    pull: &flottille_core::item::Item,
    workspaces: Vec<flottille_core::workspace::Workspace>,
) -> Vec<flottille_core::workspace::Workspace> {
    let head = pull.details["head"].as_str().unwrap_or_default();
    if head.is_empty() || pull.details["cross"] == true {
        return Vec::new();
    }
    workspaces
        .into_iter()
        .filter(|w| w.branch == head && w.repositories.iter().any(|r| r.path == pull.repository))
        .collect()
}

/// How long a pull request an agent opened is remembered as its own, when no round has seen it
/// open: the rounds come every few minutes, so a record this old was never going to be taken (a
/// live read stored the pull request first), and must not hide one opened by hand later.
const OPENED_FOR: u64 = 30 * 60_000;

/// Whether the pull request of `branch` that a round just saw open is an agent's own call's: one
/// a call is reading or opening now, or one `forge create` opened (taken from the store, so that
/// the next one opened on the branch is not).
pub(crate) fn owned(daemon: &Daemon, project: &str, repository: &str, branch: &str) -> bool {
    let key = (project.to_owned(), repository.to_owned(), branch.to_owned());
    if OWN.lock().unwrap().contains_key(&key) {
        return true;
    }
    taken(daemon, project, repository, branch)
}

/// The record `forge create` left of the pull request of `branch`, taken: it is an agent's, and
/// the next one opened there is not.
fn taken(daemon: &Daemon, project: &str, repository: &str, branch: &str) -> bool {
    let since = flottille_core::store::now_ms().saturating_sub(OPENED_FOR);
    daemon
        .read(|store| store.take_opened_pull((project, repository, branch), since))
        .unwrap_or(false)
}

/// `forge create` opened the pull request of `branch`: kept in the store until a round sees it
/// open, or `OPENED_FOR` has passed.
fn opened(daemon: &Daemon, project: &str, repository: &str, branch: &str) {
    let at = flottille_core::store::now_ms();
    if let Err(error) =
        daemon.read(|store| store.add_opened_pull((project, repository, branch), at))
    {
        eprintln!("flottille daemon: the pull request of {branch} could not be recorded: {error}");
    }
}

/// `forge subscribe`: the agent is woken at each of the events it names of the pull request of a
/// workspace's branch, until it is merged or closed; the answer comes at once, the events later as
/// deliveries. What is already so is not an event: this read is what the next ones are compared
/// with.
async fn forge_subscribe(
    daemon: &Arc<Daemon>,
    agent: &str,
    place: &Place,
    asked: ForgeCall,
) -> Outcome {
    let all = EVENTS.join(", ");
    let events = asked.events.clone().unwrap_or_default();
    if events.is_empty() {
        return Outcome::Refused(format!(
            "refused: forge subscribe needs events, among {all}"
        ));
    }
    if let Some(other) = events.iter().find(|e| !EVENTS.contains(&e.as_str())) {
        return Outcome::Refused(format!(
            "refused: a pull request has no event {other:?}: its events are {all}"
        ));
    }
    let from = asked.from.as_deref().unwrap_or("anyone");
    if !crate::subscriptions::FROM.contains(&from) {
        return Outcome::Refused(format!(
            "refused: from is anyone (the default) or people (no bot, not your own), not {from:?}"
        ));
    }
    if asked.minutes == Some(0) {
        return Outcome::Refused(
            "refused: minutes is a deadline of 1 min or more; leave it out for none".into(),
        );
    }
    let found = match asked.number {
        Some(number) => read_numbered(daemon, place, &asked, number).await,
        None => read_of_branch(daemon, place, &asked).await,
    };
    let Followed {
        path,
        forge,
        pull,
        target,
        before,
        _own,
    } = match found {
        Ok(found) => found,
        Err(refusal) => return refusal,
    };
    if matches!(pull.state, "merged" | "closed") {
        return Outcome::Refused(format!(
            "refused: the pull request #{} of {path} is {}: nothing more happens to it",
            pull.number, pull.state
        ));
    }
    // The one read of the runs: how long CI usually takes, for the agent to know.
    let runs = match &forge {
        Some(forge) => ci::recent(forge).await,
        None => None,
    };
    let held = crate::items::held_after(daemon, &place.project, before).await;
    if let (Some(_), Some(forge)) = (&held, &forge) {
        remember(daemon, &place.project, &path, forge, &pull);
    }
    let unseen = crate::items::unseen(
        daemon,
        &place.project,
        "pull",
        &path,
        &pull.number.to_string(),
    );
    for old in crate::subscriptions::of(daemon, agent) {
        if events::same_pull(&old.target, &target) {
            crate::subscriptions::end(daemon, &old, "cancelled");
        }
    }
    let now = now_ms();
    let subscription = flottille_core::subscription::Subscription {
        id: crate::subscriptions::new_subscription_id(),
        agent: agent.to_owned(),
        source: "forge".into(),
        target,
        events,
        from: from.to_owned(),
        seen: crate::bot_tasks::watch_label(&json!({"task": asked.task})),
        created_at: now,
        expires_at: crate::subscriptions::deadline(now, asked.minutes),
    };
    let subscribed = crate::subscriptions::subscribe(daemon, &subscription);
    drop(held);
    if let Err(error) = subscribed {
        return Outcome::Failed(error);
    }
    // Subscribed: the pull request is followed by this call, however it was opened.
    taken(daemon, &place.project, &path, &pull.head);
    let from = match from {
        "people" => ", from people",
        _ => "",
    };
    let mut text = format!(
        "Subscribed to {}{from} of the {}: {}. What is so now is no event: forge show reads it.",
        subscription.events.join(", "),
        target_named(&subscription.target),
        crate::subscriptions::wakes_until(&subscription, asked.minutes)
    );
    match unseen {
        Some(crate::items::Unseen::Source) => text.push_str(&format!(
            "\nFlottille's rounds have not read the pull requests of {path} once yet: what \
             happens before their first complete round is not seen."
        )),
        Some(crate::items::Unseen::Item) => text.push_str(
            "\nFlottille's rounds have not stored this pull request yet: what happens to it \
             before their next round is not seen.",
        ),
        None => {}
    }
    if let Some(runs) = runs {
        text.push_str(&format!("\n{}", runs.line()));
    }
    // GitHub says no decision when the base branch requires no review: `approved` waits for one.
    if pull.review.is_none()
        && matches!(forge, Some(Forge::GitHub { .. }))
        && subscription.events.iter().any(|e| e == "approved")
    {
        text.push_str(
            "\nThis repository asks for no review, so approved will not come; subscribe to review.",
        );
    }
    text.push_str(&checks_when_subscribed(daemon, agent, &path, &pull));
    Outcome::Done(text)
}

/// The pull request a subscription follows, as it was just read.
struct Followed {
    path: String,
    forge: Option<Forge>,
    pull: Pull,
    target: Value,
    before: crate::items::Before,
    /// Held while the call subscribes: the pull request opening, seen by its live read, is its own.
    _own: Own,
}

/// The pull request of a workspace's branch, read as the workspace is.
async fn read_of_branch(
    daemon: &Arc<Daemon>,
    place: &Place,
    asked: &ForgeCall,
) -> Result<Followed, Outcome> {
    let name = workspace_named(daemon, place, asked.workspace.as_deref(), "forge")?;
    let workspace = match daemon.read(|store| store.workspace(&place.project, &name)) {
        Ok(Some(workspace)) => workspace,
        Ok(None) => return Err(Outcome::Failed(format!("the workspace {name} is gone"))),
        Err(error) => return Err(Outcome::Failed(error.to_string())),
    };
    let project = projects::load_project(daemon, &place.project).ok();
    let path = chosen(
        repositories_of(&workspace, project.as_ref()).await,
        asked.repository.as_deref(),
        "subscribe",
        true,
    )?
    .remove(0)
    .path;
    let own = Own::hold(&place.project, &path, &workspace.branch);
    // The read now is stored before the subscription opens, unless a round wrote meanwhile: what
    // is so now is no event of the next rounds.
    let before = crate::items::before_live(daemon, &place.project);
    let (_, read) = refresh_read(daemon, &workspace, false).await;
    let Some(repository) = read.repositories.iter().find(|r| r.path == path) else {
        return Err(Outcome::Failed(format!("{path} was not read")));
    };
    if let Some(note) = &repository.note {
        return Err(Outcome::Refused(format!("refused: {path}: {note}")));
    }
    if let Some(error) = &repository.error {
        return Err(Outcome::Failed(format!(
            "{path}: the forge could not be read: {error}"
        )));
    }
    if let (true, Some(problem)) = (repository.blocked, &read.problem) {
        return Err(Outcome::Failed(problem.clone()));
    }
    let Some(pull) = &repository.pull else {
        return Err(Outcome::Refused(format!(
            "refused: {path} has no pull request for {}: nothing to subscribe to",
            repository.branch
        )));
    };
    Ok(Followed {
        target: events::target(&place.project, Some(&workspace.name), &path, pull),
        forge: repository.forge.clone(),
        pull: pull.clone(),
        path,
        before,
        _own: own,
    })
}

/// A pull request of a repository of the agent's place, read by its number: the workspace's
/// branch is not asked, so it is no pull request of one.
async fn read_numbered(
    daemon: &Arc<Daemon>,
    place: &Place,
    asked: &ForgeCall,
    number: u64,
) -> Result<Followed, Outcome> {
    if asked.workspace.is_some() {
        return Err(Outcome::Refused(
            "refused: forge subscribe takes no workspace with a number: a pull request is of a \
             repository (repository)"
                .into(),
        ));
    }
    let checkout = place_checkouts(daemon, place)
        .await
        .and_then(|all| chosen(all, asked.repository.as_deref(), "subscribe", true))?
        .remove(0);
    let forge = match declared_forge(&checkout).await {
        Ok(forge) => forge,
        Err(None) => {
            return Err(Outcome::Refused(format!(
                "refused: {}: {NO_FORGE}",
                checkout.path
            )));
        }
        Err(Some(why)) => return Err(Outcome::Refused(why)),
    };
    // As for a branch's: stored before the subscription opens, unless a round wrote meanwhile.
    let before = crate::items::before_live(daemon, &place.project);
    let mut pull = match pull_numbered(&forge, number).await {
        Err(why) => return Err(Outcome::Failed(why)),
        Ok(None) => {
            return Err(Outcome::Refused(format!(
                "refused: {} has no pull request #{number}",
                forge.slug()
            )));
        }
        Ok(Some(pull)) => pull,
    };
    know_posts(daemon, &place.project, &checkout.path, &forge, &mut pull);
    Ok(Followed {
        target: events::target(&place.project, None, &checkout.path, &pull),
        _own: Own::hold(&place.project, &checkout.path, &pull.head),
        forge: Some(forge),
        pull,
        path: checkout.path,
        before,
    })
}

/// What `subscribe` says of the checks: those running as it subscribed, which `checks` waits
/// for, and the runs the agent follows on the pull request's branch, which wake it on their own.
fn checks_when_subscribed(daemon: &Daemon, agent: &str, path: &str, pull: &Pull) -> String {
    let running: Vec<&str> = pull
        .checks
        .iter()
        .filter(|(_, state)| *state == "pending")
        .map(|(name, _)| name.as_str())
        .collect();
    let mut text = match running.is_empty() {
        true => "\nNo check runs on it now; you will be told if one starts.".to_owned(),
        false => format!(
            "\nIts checks running as you subscribed: {}.",
            masked(&running.join(", "))
        ),
    };
    text.push_str(
        " checks is the end of the pull request's checks: a run started on its branch outside \
         them is followed by forge run or follow_run, not by this subscription.",
    );
    for run in followed::of(daemon, agent, Some(path), None)
        .into_iter()
        .filter(|s| s.target["branch"] == pull.head.as_str())
    {
        text.push_str(&format!(
            "\nYou already follow the {}: its end wakes you on its own.",
            followed::named(&run.target)
        ));
    }
    text
}

/// Marks the comments of a pull request that an agent posted, as Flottille's record says
/// (`posts`).
fn know_posts(daemon: &Daemon, project: &str, path: &str, forge: &Forge, pull: &mut Pull) {
    crate::posts::Known::of(
        daemon,
        project,
        forge.kind(),
        path,
        &pull.number.to_string(),
    )
    .mark_pull(pull);
}

/// Marks the comments of a pull request's review threads that an agent posted (`posts`).
fn know_threads(daemon: &Daemon, project: &str, path: &str, forge: &Forge, pull: &mut Pull) {
    if let Some(Ok((threads, _))) = &mut pull.threads {
        crate::posts::Known::of(
            daemon,
            project,
            forge.kind(),
            path,
            &pull.number.to_string(),
        )
        .mark_threads(threads);
    }
}

/// What a live read found of a pull request, stored over what the items keep of it.
fn remember(daemon: &Arc<Daemon>, project: &str, path: &str, forge: &Forge, pull: &Pull) {
    let mut fetched = fetched_pull(path, forge.kind(), pull, true);
    fetched.item.project = project.to_owned();
    crate::items::put_live(daemon, fetched);
}

/// `forge unsubscribe`: the agent's subscriptions to the workspace and repository it names, every
/// one when it names none.
fn forge_unsubscribe(
    daemon: &Arc<Daemon>,
    agent: &str,
    place: &Place,
    asked: ForgeCall,
) -> Outcome {
    if let Some(session) = &asked.session {
        if asked.workspace.is_some() || asked.repository.is_some() || asked.number.is_some() {
            return Outcome::Refused(
                "refused: session goes alone: it names a session you follow, workspace, \
                 repository and number a pull request"
                    .into(),
            );
        }
        let followed = crate::subscriptions::following(daemon, agent, Some(session));
        if followed.is_empty() {
            return Outcome::Refused(format!(
                "refused: you do not follow {session}: forge show lists the sessions you follow"
            ));
        }
        for subscription in &followed {
            if crate::subscriptions::end(daemon, subscription, "cancelled") {
                crate::tree::unfollowed(daemon, subscription);
            }
        }
        return Outcome::Done(format!("You no longer follow {session}."));
    }
    // A run's number is of one repository: with several, it is named.
    if let (Some(run), None) = (asked.run, &asked.repository)
        && let Ok(project) = projects::load_project(daemon, &place.project)
        && project.repositories.len() > 1
    {
        let names: Vec<&str> = project
            .repositories
            .iter()
            .map(|r| r.path.as_str())
            .collect();
        return Outcome::Refused(format!(
            "refused: forge unsubscribe of the run {run} needs repository, one of {}: a run's \
             number is of one repository",
            names.join(", ")
        ));
    }
    let named =
        |s: &flottille_core::subscription::Subscription, key: &str, asked: &Option<String>| {
            asked.as_ref().is_none_or(|a| s.target[key] == a.as_str())
        };
    let mut cancelled: Vec<_> = crate::subscriptions::of(daemon, agent)
        .into_iter()
        .filter(|s| s.source == "forge" && asked.run.is_none())
        .filter(|s| named(s, "workspace", &asked.workspace))
        .filter(|s| named(s, "repository", &asked.repository))
        .filter(|s| asked.number.is_none_or(|n| s.target["number"] == n))
        .collect();
    // A run is followed by its own number, which `number` (a pull request's) never names.
    if asked.number.is_none() {
        cancelled.extend(
            followed::of(daemon, agent, asked.repository.as_deref(), asked.run)
                .into_iter()
                .filter(|s| named(s, "workspace", &asked.workspace)),
        );
    }
    if cancelled.is_empty() {
        return Outcome::Refused("refused: you have no such subscription".into());
    }
    let mut text = "Cancelled your subscriptions:\n".to_owned();
    for subscription in cancelled {
        crate::subscriptions::end(daemon, &subscription, "cancelled");
        text.push_str(&format!(
            "- {}\n",
            crate::subscriptions::named(&subscription)
        ));
    }
    Outcome::Done(text)
}

/// The repositories of the agent's place as a forge is read for them: its workspace's, or the
/// project's in `main`, each with its declared forge.
async fn place_checkouts(daemon: &Daemon, place: &Place) -> Result<Vec<Checkout>, Outcome> {
    let project = projects::load_project(daemon, &place.project)
        .map_err(|failure| Outcome::Failed(failure.message))?;
    let Some(name) = &place.workspace else {
        return Ok(project
            .repositories
            .iter()
            .map(|r| Checkout {
                path: r.path.clone(),
                folder: match r.path.as_str() {
                    "." => project.folder.clone(),
                    path => project.folder.join(path),
                },
                remote: r.remote.clone(),
                declared: r.forge.clone(),
            })
            .collect());
    };
    match daemon.read(|store| store.workspace(&place.project, name)) {
        Ok(Some(workspace)) => Ok(repositories_of(&workspace, Some(&project)).await),
        Ok(None) => Err(Outcome::Failed(format!("the workspace {name} is gone"))),
        Err(error) => Err(Outcome::Failed(error.to_string())),
    }
}

/// The repositories a call acts on: the one it names, or every one when it names none and `one`
/// is not needed.
fn chosen(
    checkouts: Vec<Checkout>,
    asked: Option<&str>,
    action: &str,
    one: bool,
) -> Result<Vec<Checkout>, Outcome> {
    let names = || {
        let names: Vec<&str> = checkouts.iter().map(|r| r.path.as_str()).collect();
        names.join(", ")
    };
    match asked {
        Some(asked) if checkouts.iter().any(|r| r.path == asked) => {
            Ok(checkouts.into_iter().filter(|r| r.path == asked).collect())
        }
        Some(asked) => Err(Outcome::Refused(format!(
            "refused: {asked} is not a repository of this agent's place: it has {}; forge acts \
             only on those",
            names()
        ))),
        None if one && checkouts.len() != 1 => Err(Outcome::Refused(format!(
            "refused: forge {action} needs repository, one of {}",
            names()
        ))),
        None => Ok(checkouts),
    }
}

/// A pull request of a list: enough to name it and pick it.
pub(crate) struct Listed {
    pub number: u64,
    pub title: String,
    pub state: &'static str,
    pub branch: String,
    pub base: String,
    pub url: String,
    pub author: Option<String>,
    /// When it was merged, in milliseconds, and by whom, when the forge's list says it.
    pub merged_at: Option<u64>,
    pub merged_by: Option<String>,
}

impl Listed {
    /// Its line in `forge list`.
    fn said(&self) -> String {
        let mut line = format!(
            "- #{} {}, {} into {}: {}  {}",
            self.number, self.state, self.branch, self.base, self.title, self.url
        );
        if let Some(author) = &self.author {
            line.push_str(&format!(" · by {author}"));
        }
        let at = self
            .merged_at
            .map(|at| format!(" {}", crate::session_read::shown_date(at)));
        let by = self.merged_by.as_ref().map(|by| format!(" by {by}"));
        if at.is_some() || by.is_some() {
            line.push_str(&format!(
                " · merged{}{}",
                at.unwrap_or_default(),
                by.unwrap_or_default()
            ));
        }
        line.push('\n');
        line
    }
}

/// What `forge list` keeps beside the state and the branch.
#[derive(Default)]
struct ListFilter {
    /// Whose it is, as the forge names them, folded.
    author: Option<String>,
    /// Merged from the first on and before the second, in milliseconds.
    merged: Option<(u64, u64)>,
    /// Those days as they are said, the ones left out included.
    days: Option<String>,
}

/// `forge list`: the pull requests of the place's repositories, by state and source branch, as
/// the items' rounds keep them, with their age; read from the forge for a repository no round read
/// yet, and with `fresh`.
async fn forge_list(daemon: &Daemon, place: &Place, asked: ForgeCall) -> Outcome {
    let filter = match ListFilter::of(&asked) {
        Ok(filter) => filter,
        Err(why) => return Outcome::Refused(format!("refused: forge list: {why}")),
    };
    // Dates are those of the merge: they ask for the merged ones.
    let state = match (asked.state.as_deref(), &filter.merged) {
        (None | Some("all" | "merged"), Some(_)) => "merged",
        (Some(state), Some(_)) => {
            return Outcome::Refused(format!(
                "refused: forge list: since and until are the days a pull request was merged: \
                 leave state out, not {state}"
            ));
        }
        (state, None) => state.unwrap_or("open"),
    };
    if !["open", "closed", "merged", "all"].contains(&state) {
        return Outcome::Refused(format!(
            "refused: forge list has no state {state:?}: its states are open (the default), \
             closed, merged and all"
        ));
    }
    let checkouts = match place_checkouts(daemon, place)
        .await
        .and_then(|all| chosen(all, asked.repository.as_deref(), "list", false))
    {
        Ok(checkouts) => checkouts,
        Err(refusal) => return refusal,
    };
    let branch = asked.branch.as_deref();
    // "all" is no state a pull request has: the heading names the pull requests alone.
    let kind = if state == "all" {
        String::new()
    } else {
        format!("{state} ")
    };
    let mut text = match branch {
        Some(branch) => format!("The {kind}pull requests of {branch}"),
        None => format!("The {kind}pull requests"),
    };
    if let Some(days) = &filter.days {
        text.push_str(&format!(" {days}, both days included"));
    }
    text.push_str(":\n");
    let mut contexts = bitbucket::Contexts::default();
    let cursors = daemon
        .read(|store| store.cursors(&place.project))
        .unwrap_or_default();
    for checkout in &checkouts {
        let cursor = cursors
            .iter()
            .find(|c| c.kind == "pull" && c.target == checkout.path)
            .filter(|c| !asked.fresh && c.cursor.is_some() && checkout.declared.is_some());
        if let Some(cursor) = cursor.filter(|_| filter.merged.is_none()) {
            text.push_str(&stored_list(
                daemon, place, checkout, cursor, state, branch, &filter,
            ));
            continue;
        }
        let listed = match (declared_forge(checkout).await, filter.merged) {
            (Err(None), _) => Err(NO_FORGE.to_owned()),
            (Err(Some(why)), _) => Err(why),
            // A period is read on the forge, whatever was stored: the read `done` makes.
            (Ok(forge), Some((from, to))) => merged::between(&forge, from, to)
                .await
                .map(|(pulls, note)| (pulls.into_iter().rev().map(Listed::from).collect(), note)),
            (Ok(forge @ Forge::GitHub { .. }), None) => match signed_in().await {
                Err(problem) => Err(problem),
                Ok(()) => gh_list(&forge, state, branch).await.map(|pulls| {
                    // `gh` keeps by no author here: those it lists are looked through.
                    let cut = filter.author.is_some() && pulls.len().to_string() == LISTED;
                    let note = cut.then(|| {
                        format!(
                            "Only the newest {LISTED} pull requests were looked through; \
                                 older ones, if any, are not listed."
                        )
                    });
                    (pulls, note)
                }),
            },
            (Ok(forge @ Forge::Bitbucket { .. }), None) => match contexts.of(&forge).await {
                Err(problem) => Err(problem),
                // `bkt` lists one page, and the repository may hold more pull requests than it.
                Ok(context) => bitbucket::pulls_in(&forge, &context, state, branch)
                    .await
                    .map(|(pulls, cut)| {
                        let note = cut.then(|| {
                            format!(
                                "Only the newest {} pull requests are read; older ones, if any, \
                                 are not listed.",
                                bitbucket::PAGE
                            )
                        });
                        (pulls, note)
                    }),
            },
        };
        match listed {
            Err(why) => text.push_str(&format!("\n{}: {why}.\n", checkout.path)),
            Ok((pulls, note)) => {
                let pulls: Vec<Listed> = pulls
                    .into_iter()
                    .filter(|pull| branch.is_none_or(|branch| pull.branch == branch))
                    .filter(|pull| filter.keeps(pull.author.as_deref()))
                    .collect();
                if pulls.is_empty() {
                    text.push_str(&format!("\n{}: none.\n", checkout.path));
                } else {
                    text.push_str(&format!("\n{} ({}):\n", checkout.path, pulls.len()));
                }
                for pull in pulls {
                    crate::web::shown(&pull.url, crate::web::Source::Link);
                    text.push_str(&pull.said());
                }
                if let Some(note) = note {
                    text.push_str(&format!("{note}\n"));
                }
            }
        }
    }
    text.push_str("\nforge {\"action\": \"show\", \"repository\": …, \"number\": …} reads one.");
    Outcome::Done(text)
}

impl ListFilter {
    fn of(asked: &ForgeCall) -> Result<ListFilter, String> {
        let author = asked
            .author
            .as_deref()
            .map(crate::people::fold)
            .filter(|author| !author.is_empty());
        let (merged, days) = match (&asked.since, &asked.until) {
            (None, None) => (None, None),
            (since, until) => {
                let (merged, days) = crate::done::days(since.as_deref(), until.as_deref())?;
                (Some(merged), Some(days))
            }
        };
        Ok(ListFilter {
            author,
            merged,
            days,
        })
    }

    fn keeps(&self, author: Option<&str>) -> bool {
        self.author
            .as_ref()
            .is_none_or(|asked| author.is_some_and(|author| crate::people::fold(author) == *asked))
    }
}

impl From<merged::Merged> for Listed {
    fn from(pull: merged::Merged) -> Listed {
        Listed {
            number: pull.number,
            title: pull.title,
            state: "merged",
            branch: pull.head,
            base: pull.base,
            url: pull.url,
            author: pull.author.handle(),
            merged_at: Some(pull.at),
            merged_by: pull.by.and_then(|by| by.handle()),
        }
    }
}

/// `forge people`: who can be named as a reviewer in the place's repositories.
async fn forge_people(daemon: &Daemon, place: &Place, asked: ForgeCall) -> Outcome {
    let checkouts = match place_checkouts(daemon, place)
        .await
        .and_then(|all| chosen(all, asked.repository.as_deref(), "people", false))
    {
        Ok(checkouts) => checkouts,
        Err(refusal) => return refusal,
    };
    people::people(&checkouts, asked.query.as_deref()).await
}

/// What `forge list` says of a repository the items' rounds read: its pull requests in `state`
/// (`open` holding the drafts), of `branch` when given, the newest 100, and how old the read is.
fn stored_list(
    daemon: &Daemon,
    place: &Place,
    checkout: &Checkout,
    cursor: &flottille_core::item::Cursor,
    state: &str,
    branch: Option<&str>,
    kept: &ListFilter,
) -> String {
    let filter = flottille_core::item::Filter {
        kind: Some("pull".into()),
        repository: Some(checkout.path.clone()),
        ..Default::default()
    };
    let pulls: Vec<_> = daemon
        .read(|store| store.items(&place.project, &filter))
        .unwrap_or_default()
        .into_iter()
        .filter(|pull| match state {
            "all" => true,
            "open" => matches!(pull.state.as_str(), "open" | "draft"),
            state => pull.state == state,
        })
        .filter(|pull| branch.is_none_or(|b| pull.details["head"] == b))
        .filter(|pull| kept.keeps(pull.author.as_deref()))
        .take(LISTED.parse().unwrap_or(100))
        .collect();
    let mut age = format!(
        "{}; \"fresh\": true reads it again",
        crate::items::as_of(cursor.cursor.unwrap_or_default())
    );
    if let Some(problem) = &cursor.problem {
        age.push_str(&format!("; its last read failed: {problem}"));
    }
    if pulls.is_empty() {
        return format!("\n{}: none ({age}).\n", checkout.path);
    }
    let mut text = format!("\n{} ({}, {age}):\n", checkout.path, pulls.len());
    for pull in pulls {
        let detail = |key: &str| pull.details[key].as_str().unwrap_or_default().to_owned();
        let listed = Listed {
            number: pull.key.parse().unwrap_or_default(),
            title: pull.title.clone(),
            state: match pull.state.as_str() {
                "draft" => "draft",
                "merged" => "merged",
                "closed" => "closed",
                _ => "open",
            },
            branch: detail("head"),
            base: detail("base"),
            merged_at: merged_at(&pull),
            merged_by: pull.details["merged_by"].as_str().map(str::to_owned),
            author: pull.author.clone(),
            url: pull.url.clone().unwrap_or_default(),
        };
        crate::web::shown(&listed.url, crate::web::Source::Link);
        text.push_str(&listed.said());
    }
    text
}

/// How many pull requests one list asks `gh` for.
const LISTED: &str = "100";

/// `gh pr list` of the repository, in `state`, of `branch` when given.
async fn gh_list(forge: &Forge, state: &str, branch: Option<&str>) -> Result<Vec<Listed>, String> {
    let repo = forge.gh_repository();
    let mut args = vec![
        "pr", "list", "-R", &repo, "--state", state, "--limit", LISTED,
    ];
    if let Some(branch) = branch {
        args.extend(["--head", branch]);
    }
    args.extend([
        "--json",
        "number,title,state,isDraft,headRefName,baseRefName,url,author,mergedAt,mergedBy",
    ]);
    let listed = gh_json(&args).await?;
    Ok(listed
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|pull| {
            let text = |key: &str| masked(pull[key].as_str().unwrap_or_default());
            Some(Listed {
                number: pull["number"].as_u64()?,
                title: text("title"),
                state: Pull::of(pull)?.state,
                branch: text("headRefName"),
                base: text("baseRefName"),
                url: text("url"),
                author: merged::github_who(&pull["author"]).and_then(|who| who.handle()),
                merged_at: pull["mergedAt"]
                    .as_str()
                    .and_then(crate::session_read::form),
                merged_by: merged::github_who(&pull["mergedBy"]).and_then(|who| who.handle()),
            })
        })
        .collect())
}

/// `forge show` with a number: that pull request of one repository of the place, its checks,
/// review and comments.
async fn forge_show(daemon: &Arc<Daemon>, place: &Place, asked: ForgeCall, number: u64) -> Outcome {
    let full = match full_detail("forge", asked.detail.as_deref()) {
        Ok(full) => full,
        Err(refusal) => return refusal,
    };
    let checkout = match place_checkouts(daemon, place)
        .await
        .and_then(|all| chosen(all, asked.repository.as_deref(), &asked.action, true))
    {
        Ok(mut checkouts) => checkouts.remove(0),
        Err(refusal) => return refusal,
    };
    let forge = match declared_forge(&checkout).await {
        Ok(forge) => forge,
        Err(None) => return Outcome::Refused(format!("refused: {}: {NO_FORGE}", checkout.path)),
        Err(Some(why)) => return Outcome::Refused(why),
    };
    // `detail: full` and `fresh` read again, and keep what they read for the next show.
    let key = kept_key(&forge, number);
    if !full
        && !asked.fresh
        && let Some((pull, age)) = daemon.forges.pulls.get(&key)
    {
        Reads::from_cache();
        return shown_pull(&checkout, &forge, &pull, full, Some(age));
    }
    let generation = daemon.forges.pulls.generation();
    // A round of the project running stores a read of its own; none starts during this one.
    let held = crate::items::held_now(daemon, &place.project);
    let pull = pull_numbered(&forge, number).await;
    match pull {
        Err(why) => Outcome::Failed(why),
        Ok(None) => Outcome::Refused(format!(
            "refused: {} has no pull request #{number}",
            forge.slug()
        )),
        Ok(Some(mut pull)) => {
            know_posts(daemon, &place.project, &checkout.path, &forge, &mut pull);
            if held.is_some() {
                remember(daemon, &place.project, &checkout.path, &forge, &pull);
            }
            drop(held);
            attached(&forge, &mut pull, full).await;
            know_threads(daemon, &place.project, &checkout.path, &forge, &mut pull);
            daemon.forges.pulls.put(key, pull.clone(), generation);
            shown_pull(&checkout, &forge, &pull, full, None)
        }
    }
}

/// The pull request `number` of a forge's repository, read now; none when it has no such one.
async fn pull_numbered(forge: &Forge, number: u64) -> Result<Option<Pull>, String> {
    match forge {
        Forge::GitHub { .. } => {
            signed_in().await?;
            let repo = forge.gh_repository();
            let number = number.to_string();
            gh_json(&["pr", "view", &number, "-R", &repo, "--json", FIELDS])
                .await
                .map(|viewed| Pull::of(&viewed))
        }
        Forge::Bitbucket { .. } => {
            let context = bitbucket::Contexts::default().of(forge).await?;
            bitbucket::pull_numbered(forge, &context, number).await
        }
    }
}

/// A pull request a review reads: the repository of the project it is on, the forge's name for
/// it, the branch it merges into and the ref its head is fetched from.
pub(crate) struct ToReview {
    pub path: String,
    pub folder: PathBuf,
    pub remote: String,
    pub slug: String,
    pub base: String,
    pub head_ref: String,
}

/// The pull request `number` of a repository of the project's own folder, read now from the
/// forge declared for it: refused, in a sentence, when the repository has no forge or one its
/// remote does not lead to, when the forge has no such pull request, or when its head cannot be
/// fetched.
pub(crate) async fn pull_to_review(
    project: &Project,
    repository: Option<&str>,
    number: u64,
) -> Result<ToReview, String> {
    let names = || {
        let names: Vec<&str> = project
            .repositories
            .iter()
            .map(|r| r.path.as_str())
            .collect();
        names.join(", ")
    };
    let chosen = match repository {
        Some(asked) => project.repositories.iter().find(|r| r.path == asked),
        None if project.repositories.len() == 1 => project.repositories.first(),
        None => {
            return Err(format!(
                "the project has several repositories: say which one holds pull request \
                 #{number} with repository, one of {}",
                names()
            ));
        }
    };
    let Some(chosen) = chosen else {
        return Err(format!(
            "{} is not a repository of the project: it has {}",
            repository.unwrap_or_default(),
            names()
        ));
    };
    let checkout = Checkout {
        path: chosen.path.clone(),
        folder: match chosen.path.as_str() {
            "." => project.folder.clone(),
            path => project.folder.join(path),
        },
        remote: chosen.remote.clone(),
        declared: chosen.forge.clone(),
    };
    let forge = match declared_forge(&checkout).await {
        Ok(forge) => forge,
        Err(None) => return Err(format!("{}: {NO_FORGE}", checkout.path)),
        Err(Some(why)) => return Err(why.trim_start_matches("refused: ").to_owned()),
    };
    let pull = match pull_numbered(&forge, number).await {
        Ok(Some(pull)) => pull,
        Ok(None) => return Err(format!("{} has no pull request #{number}", forge.slug())),
        Err(why) if not_found(&why) => {
            return Err(format!("{} has no pull request #{number}", forge.slug()));
        }
        Err(why) => return Err(why),
    };
    if !branch_name(&pull.base) {
        return Err(format!(
            "pull request #{number} merges into {:?}, which is no branch name git takes",
            pull.base
        ));
    }
    let head_ref = match &forge {
        Forge::GitHub { .. } => format!("refs/pull/{number}/head"),
        Forge::Bitbucket { .. } if !bitbucket::cloud(&forge) => {
            format!("refs/pull-requests/{number}/from")
        }
        // Bitbucket Cloud keeps no ref of a pull request: its source branch, unless that is in a
        // fork the remote does not have.
        Forge::Bitbucket { .. } if pull.cross || !branch_name(&pull.head) => {
            return Err(format!(
                "pull request #{number} comes from a branch Flottille cannot fetch from {}: a \
                 fork's, or one with no branch name git takes",
                checkout.remote
            ));
        }
        Forge::Bitbucket { .. } => format!("refs/heads/{}", pull.head),
    };
    Ok(ToReview {
        path: checkout.path,
        folder: checkout.folder,
        remote: checkout.remote,
        slug: forge.slug(),
        base: pull.base,
        head_ref,
    })
}

/// What `forge show` says of a pull request of one repository: read now, or `age` ms ago.
fn shown_pull(
    checkout: &Checkout,
    forge: &Forge,
    pull: &Pull,
    full: bool,
    age: Option<u64>,
) -> Outcome {
    let again = format!(
        "{{\"action\": \"show\", \"repository\": {}, \"number\": {}, \"detail\": \"full\"}}",
        Value::from(checkout.path.as_str()),
        pull.number
    );
    let mut text = String::new();
    pull_text(
        &mut text,
        &format!("{} ({})", checkout.path, forge.slug()),
        &checkout.path,
        pull,
        full,
        &again,
        age,
    );
    Outcome::Done(text.trim_start().to_owned())
}

/// What `Forges::pulls` keeps a pull request under: its forge, host included, and its number.
fn kept_key(forge: &Forge, number: u64) -> String {
    match forge {
        Forge::GitHub { .. } => format!("github/{}#{number}", forge.slug()),
        Forge::Bitbucket { host, .. } => format!("bitbucket/{host}/{}#{number}", forge.slug()),
    }
}

/// What a pull request is still told once read: the logs of its failed checks, how long its CI
/// usually takes, the comment it was closed with and, for `full` on GitHub, its review threads.
/// They do not depend on one another, so they are read together.
async fn attached(forge: &Forge, pull: &mut Pull, full: bool) {
    let mut jobs = std::mem::take(&mut pull.jobs);
    let number = pull.number;
    let github_threads = async move {
        match (forge, full) {
            (Forge::GitHub { .. }, true) => Some(threads::github(forge, number).await),
            _ => None,
        }
    };
    let (_, ci, closing, threads) = futures::join!(
        logs::attach(forge, &mut jobs),
        ci::recent(forge),
        closing::of(forge, pull),
        github_threads
    );
    pull.jobs = jobs;
    pull.ci = ci;
    if let Some(closing) = closing {
        pull.closing = closing;
    }
    if threads.is_some() {
        pull.threads = threads;
    }
}

/// `forge comment` and `forge edit`: a comment on a pull request of one repository of the place,
/// or a new title or description of it.
async fn forge_note(
    daemon: &Arc<Daemon>,
    agent: &str,
    place: &Place,
    mut asked: ForgeCall,
) -> Outcome {
    let verb = asked.action.clone();
    let action = verb.as_str();
    let Some(number) = asked.number else {
        return Outcome::Refused(format!(
            "refused: forge {action} needs number, the pull request's: forge list lists them"
        ));
    };
    // Given empty, an edit's body empties the description; a comment has none to say.
    let body = match asked.body.as_deref() {
        Some(body) if !body.trim().is_empty() => Some(body),
        given => given.map(|_| "").filter(|_| action == "edit"),
    };
    let title = asked.title.as_deref();
    if let Some(why) = asked.malformed() {
        return Outcome::Refused(why);
    }
    if action == "comment" && body.is_none() {
        return Outcome::Refused("refused: forge comment needs body, the comment".into());
    }
    let checkout = match place_checkouts(daemon, place)
        .await
        .and_then(|all| chosen(all, asked.repository.as_deref(), action, true))
    {
        Ok(mut checkouts) => checkouts.remove(0),
        Err(refusal) => return refusal,
    };
    let forge = match declared_forge(&checkout).await {
        Ok(forge) => forge,
        Err(None) => {
            return Outcome::Refused(format!(
                "refused: {}: {NO_FORGE}; nothing was written: ask the user to set it",
                checkout.path
            ));
        }
        Err(Some(why)) => return Outcome::Refused(why),
    };
    let slug = forge.slug();
    if matches!(forge, Forge::GitHub { .. })
        && let Err(problem) = signed_in_to_write().await
    {
        return Outcome::Failed(problem);
    }
    // Only an open pull request is changed, and Bitbucket's own refusal says too little: the state
    // is read, which writes nothing, before anything is asked of the forge to write.
    let mut seen = None;
    // The description as that look shows it.
    let mut held = None;
    if action == "edit" {
        let state = match &forge {
            Forge::GitHub { .. } => match seen_of(&forge, number).await {
                Ok(found) => {
                    held = found.body.clone();
                    Some(seen.insert(found).state)
                }
                Err(refusal) => return refusal,
            },
            // Its own page, not the list's newest 50: a pull request outside them is still
            // edited, and so is one whose state cannot be read (the forge then says).
            Forge::Bitbucket { .. } => match bitbucket::state_now(&forge, number).await {
                Some((state, body)) => {
                    held = body;
                    Some(state)
                }
                None => None,
            },
        };
        if let Some(state) = state.filter(|state| *state != "open") {
            return not_open(number, &slug, state);
        }
        if let Some(title) = title {
            let at = crate::message_checks::Where {
                daemon,
                place,
                repository: &checkout.path,
                folder: &checkout.folder,
            };
            let checked =
                crate::message_checks::check(&at, crate::message_checks::Checked::Title, title);
            if let Err(refusal) = checked.await {
                return Outcome::Refused(refusal);
            }
        }
    }
    // The base asked for: the workspace's follows it once the forge has it. A pull request that is
    // on it already, moved by hand on the forge, has nothing of it left to write.
    let onto = asked.base.clone().filter(|_| action == "edit");
    if onto.is_some() {
        if seen.is_none() {
            seen = seen_of(&forge, number).await.ok();
        }
        if seen.as_ref().map(|seen| &seen.base) == onto.as_ref() {
            asked.base = None;
        }
    }
    let writes = action != "edit" || asked.changes();
    let number = number.to_string();
    let mut reviewers_said = String::new();
    if action == "edit" {
        let (add, remove) = (
            asked.reviewers_add.clone().unwrap_or_default(),
            asked.reviewers_remove.clone().unwrap_or_default(),
        );
        let found = people::named(
            &forge,
            &[("reviewers_add", &add), ("reviewers_remove", &remove)],
        )
        .await;
        match found {
            Ok(mut found) => {
                let (removed, added) = (found.remove(1), found.remove(0));
                let sent = |list: &[people::Named]| {
                    Some(list.iter().map(|n| n.send.clone()).collect::<Vec<_>>())
                        .filter(|sent| !sent.is_empty())
                };
                asked.reviewers_add = sent(&added);
                asked.reviewers_remove = sent(&removed);
                reviewers_said = people::told(&added, &removed);
            }
            Err(refusal) => return refusal,
        }
    }
    if action == "edit"
        && let Err(refusal) = edit_checked(&forge, &asked).await
    {
        return refusal;
    }
    // What the checks were before a change that may start some, to tell what started after it.
    let before = match action == "edit" && writes {
        true => Some(started::Before::read(&forge, asked.number.unwrap_or_default()).await),
        false => None,
    };
    let on = (
        place.project.as_str(),
        forge.kind(),
        checkout.path.as_str(),
        number.as_str(),
    );
    let recorded = crate::posts::Recorded::of(daemon, on);
    let since = cut_writes::since();
    // The id of the comment, where the forge answers one: `gh` prints its link, `bkt` none.
    let done = match (&forge, action) {
        (Forge::Bitbucket { .. }, "comment") => {
            bitbucket::note(&forge, action, &number, title, body)
                .await
                .map(|()| None)
        }
        (Forge::Bitbucket { .. }, _) => bitbucket::edit(&forge, &number, &asked, title, body)
            .await
            .map(|()| None),
        (Forge::GitHub { .. }, "comment") => {
            let repo = forge.gh_repository();
            let args = [
                "pr",
                "comment",
                &number,
                "-R",
                &repo,
                "--body",
                body.unwrap_or_default(),
            ];
            gh_write(&args)
                .await
                .map(|said| crate::posts::comment_id_in(&said))
        }
        (Forge::GitHub { .. }, _) => github_edit(&forge, &number, &asked, title, body)
            .await
            .map(|()| None),
    };
    let read = Box::pin(async {
        let id = asked.number.unwrap_or_default();
        let on = ("pr", number.as_str());
        let before = Before {
            recorded: &recorded,
            since,
            posted: 0,
        };
        let said = body.unwrap_or_default();
        let list = |names: &Option<Vec<String>>| names.clone().unwrap_or_default();
        let (labels_add, labels_remove) = (list(&asked.labels_add), list(&asked.labels_remove));
        let (people_add, people_remove) =
            (list(&asked.reviewers_add), list(&asked.reviewers_remove));
        match (&forge, action) {
            (Forge::Bitbucket { .. }, "comment") => {
                bitbucket::commented(&forge, id, (said, None), before).await
            }
            (Forge::Bitbucket { .. }, _) => bitbucket::edited(&forge, id, &asked, title, body)
                .await
                .map(|back| back.map(|()| None)),
            (Forge::GitHub { .. }, "comment") => read_back::comment(&forge, on, said, before).await,
            (Forge::GitHub { .. }, _) => {
                let edit = read_back::Edit {
                    title,
                    body,
                    labels: (&labels_add, &labels_remove),
                    people: (&people_add, &people_remove),
                    base: asked.base.as_deref(),
                    draft: asked.draft,
                    ..Default::default()
                };
                read_back::edited(&forge, on, edit)
                    .await
                    .map(|back| back.map(|()| None))
            }
        }
    });
    let (what, look) = match action {
        "comment" => (
            format!("the comment was posted on pull request #{number} of {slug}"),
            "look at its last comments".to_owned(),
        ),
        _ => (
            format!("pull request #{number} of {slug} was changed"),
            "read it with forge show".to_owned(),
        ),
    };
    // `gh pr edit` changes the labels, the reviewers and the rest each by a request of its own,
    // and the draft is a second command. Each `bkt` command is one request, and one that fails says
    // which were done.
    let list = |names: &Option<Vec<String>>| names.is_some();
    let requests = [
        asked.title.is_some() || asked.body.is_some() || asked.base.is_some(),
        list(&asked.labels_add),
        list(&asked.labels_remove),
        list(&asked.reviewers_add) || list(&asked.reviewers_remove),
        asked.draft.is_some(),
    ];
    let several = action == "edit"
        && matches!(forge, Forge::GitHub { .. })
        && requests.into_iter().filter(|asked| *asked).count() > 1;
    let (id, note) = match settled_in_steps(done, several, (&what, &look), read).await {
        Ok(done) => done,
        Err(why) => return why.into(),
    };
    match (action, body) {
        ("comment", Some(body)) => {
            if id.is_some() || !asked.by_id_only {
                crate::posts::record_comment(daemon, on, id, body);
            }
            Outcome::Done(format!(
                "{note}The comment was posted on pull request #{number} of {slug}."
            ))
        }
        (_, body) => {
            if let Some(body) = body {
                crate::posts::record_body(daemon, on, body);
            }
            if let Some(draft) = asked.draft {
                let what = if draft { "state:draft" } else { "state:open" };
                crate::posts::record_change(daemon, on, &asked.agent, what);
            }
            let mut said = match (writes, onto.as_deref()) {
                (false, Some(base)) => format!(
                    "Pull request #{number} of {slug} goes into {} already: nothing was written \
                     on the forge.",
                    masked(base)
                ),
                _ => format!("{note}Pull request #{number} of {slug} was changed.{reviewers_said}"),
            };
            if let (Some(seen), Some(to)) = (seen.filter(|seen| seen.own), onto.as_deref()) {
                let on = Retarget {
                    place,
                    repository: &checkout.path,
                    head: &seen.branch,
                    to,
                    number: &number,
                    asked: &asked,
                };
                said.push_str(&follow_retarget(daemon, &forge, on).await);
            }
            if let Some(before) = before {
                let target = json!({"project": place.project, "repository": checkout.path,
                    "number": number.parse::<u64>().unwrap_or_default()});
                said.push_str(&started::after_change(daemon, agent, &target, &forge, before).await);
            }
            if body == Some("") {
                said.push_str(&crate::given::emptied(held.as_deref()));
            }
            Outcome::Done(said)
        }
    }
}

/// Posts `body` as a comment of the pull request `number` of `repository`, a path of the project's,
/// at the user's gesture: the same write as the agents' `forge comment`, read back the same way when
/// it is cut off, so that there is one path to a forge.
pub(crate) async fn post_comment(
    daemon: &Arc<Daemon>,
    project: &Project,
    (repository, number): (&str, u64),
    body: &str,
) -> Result<(), Undone> {
    let args = json!({"action": "comment", "repository": repository, "number": number,
        "body": body});
    let mut asked: ForgeCall = serde_json::from_value(args).map_err(|error| error.to_string())?;
    asked.by_id_only = true;
    let place = Place::main(project, project.folder.clone());
    let posted = forge_note(daemon, "", &place, asked).await;
    daemon.forges.wrote();
    match posted {
        Outcome::Done(_) => Ok(()),
        Outcome::Unknown(why) => Err(Undone::Unknown(why)),
        Outcome::Refused(why)
        | Outcome::Invalid(why)
        | Outcome::Failed(why)
        | Outcome::Held(why) => Err(Undone::Failed(why)),
    }
}

/// The refusal of an `edit` of a pull request that is not open.
fn not_open(number: u64, slug: &str, state: &str) -> Outcome {
    Outcome::Refused(format!(
        "refused: the pull request #{number} of {slug} is {state}, not open; nothing was written: \
         comment on it, or open a new pull request for the change"
    ))
}

/// A pull request of the workspace's own branch that the forge moved onto `to`.
struct Retarget<'a> {
    place: &'a Place,
    repository: &'a str,
    head: &'a str,
    to: &'a str,
    number: &'a str,
    asked: &'a ForgeCall,
}

/// The workspace's base follows a pull request of its own branch that the forge moved onto `to`
/// (`forge edit` with a base): `to` is one of the branches of the repository's base rule, or where
/// the workspace's own stacked base went once gone, or what the gate let through with the call
/// (`stacked::read_before`). Else (the workspace's base moved since) the base stays, which the answer says. The sentence to add to the answer,
/// none when it is not the workspace's own pull request or the base was `to` already.
async fn follow_retarget(daemon: &Arc<Daemon>, forge: &Forge, on: Retarget<'_>) -> String {
    let Retarget {
        place,
        repository,
        head,
        to,
        number,
        asked,
    } = on;
    let Some(name) = &place.workspace else {
        return String::new();
    };
    let Ok(Some(workspace)) = daemon.read(|store| store.workspace(&place.project, name)) else {
        return String::new();
    };
    let (workspace, heads) = workspaces::follow(daemon, workspace).await;
    let branches = workspaces::branches(&workspace, &heads);
    let Some(at) = workspace
        .repositories
        .iter()
        .position(|worktree| worktree.path == repository)
        .filter(|at| branches[*at] == head)
    else {
        return String::new();
    };
    let recorded = workspace.repositories[at].base.branch.clone();
    if recorded == to {
        return String::new();
    }
    let rule = projects::load_project(daemon, &place.project)
        .map(|project| repository_rule(&project, repository))
        .unwrap_or_default();
    let allowed = rule.iter().any(|branch| branch == to)
        || asked.rebases(repository, &recorded, to)
        || stacked::went_to(forge, &recorded, to, &rule).await;
    if !allowed {
        return format!(
            " The workspace's base stays {}: {} is not in the repository's base rule ({}), and \
             the user was not asked for it: forge merge asks them, saying both bases.",
            masked(&recorded),
            masked(to),
            rule.join(", ")
        );
    }
    let why = format!("its pull request #{number} was moved onto it on the forge");
    workspaces::move_base(daemon, &workspace, repository, (&recorded, to), &why)
        .map(|said| format!(" {said}"))
        .unwrap_or_default()
}

/// The base rule of the repository `path` as the project's file says it now.
fn repository_rule(project: &Project, path: &str) -> Vec<String> {
    project
        .repositories
        .iter()
        .find(|repository| repository.path == path)
        .map(|repository| repository.base.clone())
        .unwrap_or_default()
}

/// What an `edit` asks that the forge cannot do, refused before anything is written: labels on
/// Bitbucket, a destination on Data Center, a base the remote has not got.
async fn edit_checked(forge: &Forge, asked: &ForgeCall) -> Result<(), Outcome> {
    let given = |list: &Option<Vec<String>>| list.as_ref().is_some_and(|l| !l.is_empty());
    let slug = forge.slug();
    if matches!(forge, Forge::Bitbucket { .. }) {
        if given(&asked.labels_add) || given(&asked.labels_remove) {
            return Err(Outcome::Refused(NO_LABELS.replace("{what}", "changed")));
        }
        if asked.base.is_some() && !bitbucket::cloud(forge) {
            return Err(Outcome::Refused(format!(
                "refused: {slug} is on Bitbucket Data Center, where bkt cannot move a pull \
                 request's destination: nothing was written; open a new pull request into the \
                 branch"
            )));
        }
    }
    match asked.base.as_deref() {
        Some(base) => base_checked(forge, base).await,
        None => Ok(()),
    }
}

/// Refuses a base the forge has not got, before anything is written.
async fn base_checked(forge: &Forge, base: &str) -> Result<(), Outcome> {
    match stacked::has_branch(forge, base).await {
        Ok(true) => Ok(()),
        Ok(false) => Err(Outcome::Refused(format!(
            "refused: {} has no branch {} on the forge; nothing was written",
            forge.slug(),
            masked(base)
        ))),
        Err(why) => Err(Outcome::Failed(why)),
    }
}

/// `gh pr edit` for what it takes, then `gh pr ready` for the draft.
async fn github_edit(
    forge: &Forge,
    number: &str,
    asked: &ForgeCall,
    title: Option<&str>,
    body: Option<&str>,
) -> Result<(), Unwritten> {
    let repo = forge.gh_repository();
    let mut args = vec!["pr", "edit", number, "-R", &repo];
    if let Some(title) = title {
        args.extend(["--title", title]);
    }
    if let Some(body) = body {
        args.extend(["--body", body]);
    }
    let flags = [
        ("--add-reviewer", &asked.reviewers_add),
        ("--remove-reviewer", &asked.reviewers_remove),
        ("--add-label", &asked.labels_add),
        ("--remove-label", &asked.labels_remove),
    ];
    for (flag, names) in flags {
        for name in names.iter().flatten() {
            args.extend([flag, name]);
        }
    }
    if let Some(base) = &asked.base {
        args.extend(["--base", base]);
    }
    let mut done = Vec::new();
    if args.len() > 5 {
        gh_write(&args).await?;
        done.push("gh pr edit");
    }
    if let Some(draft) = asked.draft {
        let mut args = vec!["pr", "ready", number, "-R", &repo];
        if draft {
            args.push("--undo");
        }
        gh_write(&args)
            .await
            .map_err(|why| why.refused_as(|why| after(why, &done)))?;
    }
    Ok(())
}

/// Why labels are refused on Bitbucket; `{what}` is `changed` or `opened`.
const NO_LABELS: &str = "refused: Bitbucket has no labels on pull requests: nothing was {what}; \
     labels are GitHub's, and a Bitbucket pull request is told apart by its reviewers and its \
     title";

/// What `forge close` and `reopen` read of a pull request before they act.
pub(crate) struct Seen {
    /// `open`, `merged` or `closed`.
    pub state: &'static str,
    pub branch: String,
    /// The branch it goes into.
    pub base: String,
    /// From the repository itself, not from a fork of it.
    pub own: bool,
    /// Its description, where the same read gives it (GitHub).
    pub body: Option<String>,
}

/// What `forge edit`, `close` and `reopen` read of the pull request `number` before they act: a
/// refusal when the forge has none, a failure when it cannot be read. GitHub's `gh` must be
/// signed in, which the caller checked.
async fn seen_of(forge: &Forge, number: u64) -> Result<Seen, Outcome> {
    if matches!(forge, Forge::Bitbucket { .. }) {
        return match bitbucket::seen(forge, number).await {
            Ok(Some(seen)) => Ok(seen),
            Ok(None) => Err(Outcome::Refused(format!(
                "refused: {} has no pull request #{number}: forge list lists them",
                forge.slug()
            ))),
            Err(why) => Err(Outcome::Failed(why)),
        };
    }
    let (repo, numbered) = (forge.gh_repository(), number.to_string());
    let fields = "state,headRefName,baseRefName,isCrossRepository,body";
    match gh_json(&["pr", "view", &numbered, "-R", &repo, "--json", fields]).await {
        Ok(viewed) => Ok(Seen {
            state: match viewed["state"].as_str() {
                Some("MERGED") => "merged",
                Some("CLOSED") => "closed",
                _ => "open",
            },
            branch: viewed["headRefName"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            base: viewed["baseRefName"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            own: viewed["isCrossRepository"] != true,
            body: viewed["body"].as_str().map(str::to_owned),
        }),
        Err(why) => Err(Outcome::Failed(why)),
    }
}

/// `forge close` and `reopen` of a pull request of a repository of the place, by its number: only
/// an open one is closed and only a closed one reopened, the refusal saying its state. The
/// branch is deleted on request, unless a workspace is still on it.
async fn forge_close(
    daemon: &Arc<Daemon>,
    agent: &str,
    place: &Place,
    asked: ForgeCall,
) -> Outcome {
    let action = asked.action.as_str();
    let Some(number) = asked.number else {
        return Outcome::Refused(format!(
            "refused: forge {action} needs number, the pull request's: forge list lists them"
        ));
    };
    let checkout = match place_checkouts(daemon, place)
        .await
        .and_then(|all| chosen(all, asked.repository.as_deref(), action, true))
    {
        Ok(mut checkouts) => checkouts.remove(0),
        Err(refusal) => return refusal,
    };
    let forge = match declared_forge(&checkout).await {
        Ok(forge) => forge,
        Err(None) => {
            return Outcome::Refused(format!(
                "refused: {}: {NO_FORGE}; nothing was written: ask the user to set it",
                checkout.path
            ));
        }
        Err(Some(why)) => return Outcome::Refused(why),
    };
    let slug = forge.slug();
    let bitbucket = matches!(forge, Forge::Bitbucket { .. });
    if bitbucket && action == "reopen" {
        return Outcome::Refused(format!(
            "refused: Bitbucket cannot reopen a declined pull request: nothing was reopened; \
             open a new one for #{number} of {slug}"
        ));
    }
    let comment = asked.comment.as_deref().filter(|c| !c.trim().is_empty());
    let numbered = number.to_string();
    let repo = forge.gh_repository();
    if !bitbucket && let Err(problem) = signed_in_to_write().await {
        return Outcome::Failed(problem);
    }
    let seen = match seen_of(&forge, number).await {
        Ok(seen) => seen,
        Err(refusal) => return refusal,
    };
    let (wanted, other) = match action {
        "close" => ("open", "closed"),
        _ => ("closed", "reopened"),
    };
    if seen.state != wanted {
        return Outcome::Refused(format!(
            "refused: the pull request #{number} of {slug} is {}, not {wanted}; nothing was {other}",
            seen.state
        ));
    }
    // The branch of a pull request a workspace is still on is that workspace's.
    let on_it = daemon
        .read(|store| store.workspaces(Some(&place.project)))
        .unwrap_or_default()
        .into_iter()
        .find(|w| {
            w.branch == seen.branch && w.repositories.iter().any(|r| r.path == checkout.path)
        });
    let mut left = None;
    let delete_branch = asked.delete_branch == Some(true);
    if delete_branch {
        left = match (&on_it, seen.own) {
            (Some(workspace), _) => Some(format!("the workspace {} is on it", workspace.name)),
            (None, false) => Some("it comes from a fork".to_owned()),
            (None, true) => None,
        };
        if left.is_none() && bitbucket::cloud(&forge) {
            return Outcome::Refused(
                "refused: bkt cannot delete the source branch of a Bitbucket Cloud pull \
                 request it declines: decline it without delete_branch; nothing was declined"
                    .into(),
            );
        }
    }
    let delete = delete_branch && left.is_none();
    // A reopened pull request may run its checks again: what they were is read before.
    let before = match action == "reopen" {
        true => Some(started::Before::read(&forge, number).await),
        false => None,
    };
    let on = (
        place.project.as_str(),
        forge.kind(),
        checkout.path.as_str(),
        numbered.as_str(),
    );
    let recorded = crate::posts::Recorded::of(daemon, on);
    let since = cut_writes::since();
    let done = if bitbucket {
        bitbucket::decline(&forge, &numbered, comment, delete).await
    } else {
        let mut args = vec!["pr", action, &numbered, "-R", &repo];
        if let Some(comment) = comment {
            args.extend(["--comment", comment]);
        }
        if delete {
            args.push("--delete-branch");
        }
        gh_write(&args).await.map(|_| ())
    };
    // Closed (or reopened), as it was read back.
    let mut closed = false;
    let read = Box::pin(async {
        let state = match bitbucket {
            true => bitbucket::page_now(&forge, number).await?.0.to_owned(),
            false => read_back::state(&forge, ("pr", &numbered)).await?,
        };
        let state = match action {
            "close" => state == "closed" || state == "declined",
            _ => state == "open",
        };
        let mut parts = vec![("its state", Some(state))];
        if delete {
            let gone = stacked::has_branch(&forge, &seen.branch).await.ok();
            parts.push(("its branch's deletion", gone.map(|there| !there)));
        }
        let mut id = None;
        if let Some(comment) = comment {
            let before = Before {
                recorded: &recorded,
                since,
                posted: 0,
            };
            let on = ("pr", numbered.as_str());
            let posted = match bitbucket {
                // Cloud keeps it as the reason of the page, among no comment.
                true if bitbucket::cloud(&forge) => {
                    bitbucket::declined_with(&forge, number, comment).await
                }
                true => bitbucket::commented(&forge, number, (comment, None), before).await,
                false => read_back::comment(&forge, on, comment, before).await,
            };
            let there = match posted {
                Ok(Back::Made(posted)) => {
                    id = posted;
                    Some(true)
                }
                Ok(Back::Unseen(_)) => Some(false),
                // Several, or one with no date: it may be there.
                _ => None,
            };
            parts.push(("its comment", there));
        }
        closed = state;
        Ok(Back::as_asked(&parts).map(|()| id))
    });
    let what = format!("the pull request #{number} of {slug} was {other}");
    let done = done.map(|()| None);
    let several = comment.is_some() || delete;
    let ask = (what.as_str(), "read it with forge show");
    let settled = settled_in_steps(done, several, ask, read).await;
    let what = match action {
        "close" => crate::who::CLOSED,
        _ => "state:open",
    };
    let (id, note) = match settled {
        Ok(done) => done,
        Err(why) => {
            // The rest failed after it.
            if closed && matches!(why, Undone::Part(_)) {
                crate::posts::record_change(daemon, on, agent, what);
            }
            return why.into();
        }
    };
    crate::posts::record_change(daemon, on, agent, what);
    // Neither `gh pr close` nor `bkt pr decline` says the id of the comment it posted: the record
    // keeps its text.
    if let Some(comment) = comment {
        crate::posts::record_comment(daemon, on, id, comment);
    }
    let verb = match (action, bitbucket) {
        ("close", true) => "declined",
        ("close", false) => "closed",
        _ => "reopened",
    };
    let branch = masked(&seen.branch);
    let tail = match (delete, left) {
        (true, _) => format!(" and its branch {branch} was deleted"),
        (false, Some(why)) => format!("; its branch {branch} was left: {why}"),
        (false, None) => String::new(),
    };
    let mut said = format!("{note}The pull request #{number} of {slug} was {verb}{tail}.");
    if let Some(before) = before {
        let target = json!({"project": place.project, "repository": checkout.path,
            "number": number});
        said.push_str(&started::after_change(daemon, agent, &target, &forge, before).await);
    }
    Outcome::Done(said)
}

/// `forge show` without a number: the pull requests of a workspace's branch, their checks and
/// their review comments. Never another repository.
async fn forge_read(daemon: &Arc<Daemon>, place: &Place, asked: ForgeCall) -> Outcome {
    let full = match full_detail("forge", asked.detail.as_deref()) {
        Ok(full) => full,
        Err(refusal) => return refusal,
    };
    let name = match workspace_named(daemon, place, asked.workspace.as_deref(), "forge") {
        Ok(name) => name,
        Err(refusal) => return refusal,
    };
    let workspace = match daemon.read(|store| store.workspace(&place.project, &name)) {
        Ok(Some(workspace)) => workspace,
        Ok(None) => return Outcome::Failed(format!("the workspace {name} is gone")),
        Err(error) => return Outcome::Failed(error.to_string()),
    };
    let (workspace, heads) = workspaces::follow(daemon, workspace).await;
    let mut branches = workspaces::branches(&workspace, &heads);
    let project = projects::load_project(daemon, &place.project).ok();
    let obsolete = project.as_ref().is_some_and(|p| {
        p.obsolete
            .iter()
            .any(|o| o == flottille_core::project::OBSOLETE_FORGES)
    });
    let mut repositories = repositories_of(&workspace, project.as_ref()).await;
    if let Some(asked) = &asked.repository {
        if !repositories.iter().any(|r| &r.path == asked) {
            let names: Vec<&str> = repositories.iter().map(|r| r.path.as_str()).collect();
            return Outcome::Refused(format!(
                "refused: {asked} is not a repository of this agent's workspace: it has {}; \
                 forge reads only those",
                names.join(", ")
            ));
        }
        let at = repositories.iter().position(|r| &r.path == asked).unwrap();
        repositories = vec![repositories.remove(at)];
        branches = vec![branches.remove(at)];
    }
    let generation = daemon.forges.pulls.generation();
    // A round of the project running stores a read of its own; none starts during this one,
    // whose logs and runs are read after it.
    let held = crate::items::held_now(daemon, &place.project);
    let mut read = read(&repositories, &branches, obsolete).await;
    for repository in &mut read.repositories {
        if let (Some(forge), Some(pull)) = (&repository.forge, &mut repository.pull) {
            know_posts(daemon, &place.project, &repository.path, forge, pull);
        }
    }
    if held.is_some() {
        for repository in &read.repositories {
            if let (Some(forge), Some(pull)) = (&repository.forge, &repository.pull) {
                remember(daemon, &place.project, &repository.path, forge, pull);
            }
        }
    }
    drop(held);
    futures::future::join_all(read.repositories.iter_mut().filter_map(|repository| {
        match (&repository.forge, &mut repository.pull) {
            (Some(forge), Some(pull)) => Some(attached(forge, pull, full)),
            _ => None,
        }
    }))
    .await;
    for repository in &mut read.repositories {
        if let (Some(forge), Some(pull)) = (&repository.forge, &mut repository.pull) {
            know_threads(daemon, &place.project, &repository.path, forge, pull);
        }
    }
    for repository in &read.repositories {
        if let (Some(forge), Some(pull)) = (&repository.forge, &repository.pull) {
            daemon
                .forges
                .pulls
                .put(kept_key(forge, pull.number), pull.clone(), generation);
        }
    }
    Outcome::Done(read_text(
        &workspace,
        &read,
        full,
        asked.repository.as_deref(),
    ))
}

/// What blocks the merge of a pull request with these checks and this review; none when nothing
/// does. A pull request no check ran on, or whose checks were all skipped, is blocked as a failing
/// one is: nothing verified it. A head whose checks have not started yet (`not_started`, its short
/// commit) says so instead of saying none ran.
fn blocks(
    checks: &[(String, &'static str)],
    review: Option<&str>,
    not_started: Option<&str>,
) -> Option<String> {
    let named = |state: &str| {
        let names: Vec<&str> = checks
            .iter()
            .filter(|(_, s)| *s == state)
            .map(|(name, _)| name.as_str())
            .collect();
        (!names.is_empty()).then(|| names.join(", "))
    };
    let mut blocks = Vec::new();
    if checks.is_empty() {
        blocks.push(match not_started {
            Some(commit) => format!("its checks have not started yet for {commit}"),
            None => "no check ran on this pull request".to_owned(),
        });
    } else if let Some(names) = named("skipped")
        && checks.iter().all(|(_, s)| *s == "skipped")
    {
        blocks.push(format!(
            "all its checks were skipped ({names}), none passed"
        ));
    }
    if let Some(names) = named("failing") {
        blocks.push(format!("its checks fail ({names})"));
    }
    if let Some(names) = named("stopped") {
        blocks.push(format!(
            "its checks were stopped ({names}): run them again with forge rerun"
        ));
    }
    if let Some(names) = named("pending") {
        blocks.push(format!("its checks are still running ({names})"));
    }
    if review == Some("changes requested") {
        blocks.push("a review asks for changes".to_owned());
    }
    (!blocks.is_empty()).then(|| blocks.join(", "))
}

/// Refuses a branch the remote has not got up to its last commit, as the remote-tracking ref
/// says it (a push leaves it, with or without `-u`; nothing is fetched): a pull request opened
/// before has no source branch, or one without the work.
async fn on_remote(folder: &Path, remote: &str, branch: &str) -> Result<(), String> {
    let tracking = format!("refs/remotes/{remote}/{branch}");
    let push = format!("push the branch first: git push -u {remote} {branch}");
    let verified = git::run(
        folder,
        &["rev-parse", "--verify", "--quiet", &tracking],
        Class::Read,
    )
    .await;
    if !verified.is_ok_and(|said| said.success) {
        return Err(format!("refused: {branch} is not on {remote} yet: {push}"));
    }
    let range = format!("{tracking}..HEAD");
    let ahead = git::output(folder, &["rev-list", "--count", &range], Class::Read)
        .await
        .ok()
        .and_then(|said| said.trim().parse::<u64>().ok());
    match ahead {
        Some(0) => Ok(()),
        Some(commits) => Err(format!(
            "refused: {branch} is {commits} commit(s) ahead of {remote}: {push}"
        )),
        None => Err(format!(
            "refused: could not tell whether {branch} is on {remote}: {push}"
        )),
    }
}

/// `forge` `create`, `merge` and `rerun` (`forge_written`), whose answer, a refusal or a failure
/// too, says the base the workspace took from its pull request on the way.
async fn forge_write(daemon: &Arc<Daemon>, place: &Place, asked: ForgeCall) -> Outcome {
    let mut rebased = None;
    let written = forge_written(daemon, place, asked, &mut rebased).await;
    let Some(rebased) = rebased else {
        return written;
    };
    match written {
        Outcome::Done(said) => Outcome::Done(format!("{said} {rebased}")),
        Outcome::Refused(why) => Outcome::Refused(format!("{why}. {rebased}")),
        Outcome::Failed(why) => Outcome::Failed(format!("{why}. {rebased}")),
        Outcome::Unknown(why) => Outcome::Unknown(format!("{why}. {rebased}")),
        other => other,
    }
}

/// One write to the forge of one repository of a workspace, for the workspace's branch only,
/// through the user's own `gh` or `bkt`. `rebased` is given the sentence of a base moved whatever
/// becomes of the write.
async fn forge_written(
    daemon: &Arc<Daemon>,
    place: &Place,
    asked: ForgeCall,
    rebased: &mut Option<String>,
) -> Outcome {
    if let Some(why) = asked.malformed() {
        return Outcome::Refused(why);
    }
    let name = match workspace_named(daemon, place, asked.workspace.as_deref(), "forge") {
        Ok(name) => name,
        Err(refusal) => return refusal,
    };
    let workspace = match daemon.read(|store| store.workspace(&place.project, &name)) {
        Ok(Some(workspace)) => workspace,
        Ok(None) => return Outcome::Failed(format!("the workspace {name} is gone")),
        Err(error) => return Outcome::Failed(error.to_string()),
    };
    let (workspace, heads) = workspaces::follow(daemon, workspace).await;
    // The project's reviewers and declared forges, as its file says them now.
    let project = match projects::load_project(daemon, &place.project) {
        Ok(project) => project,
        Err(failure) => return Outcome::Failed(failure.message),
    };
    // Opened without a body, a pull request takes the project's template, as its card said.
    let mut asked = asked;
    if asked.action == "create" && asked.body.is_none() {
        asked.body = project.pull_requests.template.clone();
    }
    let repositories = repositories_of(&workspace, Some(&project)).await;
    // The only repository of the workspace needs no name.
    let asked_repository = match (asked.repository.clone(), repositories.as_slice()) {
        (Some(asked), _) => asked,
        (None, [only]) => only.path.clone(),
        (None, _) => {
            let names: Vec<&str> = repositories.iter().map(|r| r.path.as_str()).collect();
            return Outcome::Refused(format!(
                "refused: forge {} needs repository, one of {}",
                asked.action,
                names.join(", ")
            ));
        }
    };
    let found = repositories
        .iter()
        .zip(&workspace.repositories)
        .zip(&heads)
        .find(|((checkout, _), _)| checkout.path == asked_repository);
    let Some(((checkout, repository), head)) = found else {
        let names: Vec<&str> = repositories.iter().map(|r| r.path.as_str()).collect();
        return Outcome::Refused(format!(
            "refused: {asked_repository} is not a repository of the workspace {name}: it has \
             {}; forge writes only for those",
            names.join(", ")
        ));
    };
    if let (Head::Detached(hash), "create") = (head, asked.action.as_str()) {
        return Outcome::Refused(format!(
            "refused: {asked_repository} is on no branch (detached at {hash}): switch to a \
             branch first"
        ));
    }
    let forge = match declared_forge(checkout).await {
        Ok(forge) => forge,
        Err(None) => {
            return Outcome::Refused(format!(
                "refused: {asked_repository}: {NO_FORGE}; nothing was written: ask the user to \
                 set it"
            ));
        }
        Err(Some(why)) => return Outcome::Refused(why),
    };
    let branch = head.branch_or(&workspace.branch);
    // The pull request it opens is this call's while it runs: the round that sees it open does not
    // take it for one opened another way. Kept in the store once it is opened.
    let own = (asked.action == "create").then(|| Own::hold(&place.project, &checkout.path, branch));
    if asked.action == "create"
        && let Err(refusal) = on_remote(
            &workspace.folder_of(&checkout.path),
            &repository.base.remote,
            branch,
        )
        .await
    {
        return Outcome::Refused(refusal);
    }
    // The checks run in the place of the workspace written for, which an agent of main names.
    let target;
    let at = crate::message_checks::Where {
        daemon,
        place: match place.workspace.as_deref() == Some(name.as_str()) {
            true => place,
            false => {
                target = Place::of_workspace(&workspace, workspace.folder.clone());
                &target
            }
        },
        repository: &checkout.path,
        folder: &workspace.folder_of(&checkout.path),
    };
    if let Err(refusal) = messages_checked(&at, &asked).await {
        return Outcome::Refused(refusal);
    }
    // What an agent asked for is found among the forge's people; the project's own are the
    // forge's identifiers already.
    let mut reviewers_said = String::new();
    if asked.action == "create" {
        let given = asked.reviewers.clone().unwrap_or_default();
        match people::named(&forge, &[("reviewers", &given)]).await {
            Ok(mut found) => {
                let found = found.remove(0);
                asked.reviewers = Some(found.iter().map(|n| n.send.clone()).collect())
                    .filter(|sent: &Vec<String>| !sent.is_empty());
                reviewers_said = people::told(&found, &[]);
            }
            Err(refusal) => return refusal,
        }
    }
    let reviewers = without_twice(&project.pull_requests.reviewers, &asked.reviewers);
    let labels = asked.labels.clone().unwrap_or_default();
    if matches!(forge, Forge::Bitbucket { .. }) && asked.action == "create" && !labels.is_empty() {
        return Outcome::Refused(NO_LABELS.replace("{what}", "opened"));
    }
    // A branch the workspace resumed was the user's before, and another workspace on the same
    // branch still uses it: a merge never deletes either, whatever it was told, and a pull
    // request is not opened to have the forge delete it.
    let keep_because = keep_because(daemon, &place.project, &workspace, &checkout.path, branch);
    if asked.action == "create"
        && asked.delete_branch_on_merge == Some(true)
        && let Some(why) = &keep_because
    {
        return Outcome::Refused(format!(
            "refused: delete_branch_on_merge: the branch {} is never deleted: {why}; nothing was \
             opened: open it without delete_branch_on_merge",
            masked(branch)
        ));
    }
    let deletion = Deletion {
        asked: asked.delete_branch,
        setting: project
            .repositories
            .iter()
            .any(|r| r.path == checkout.path && r.delete_branch_on_merge),
        keep_because,
    };
    // The base a pull request goes into: the one a `create` asked for; else, when the recorded
    // one is gone from the forge, where it went or the project's base; else the recorded one. A
    // base that moved is recorded once the write is done.
    let recorded = repository.base.branch.clone();
    let mut base = recorded.clone();
    let mut followed = None;
    match (asked.action.as_str(), asked.base.as_deref()) {
        ("create", Some(chosen)) => {
            if let Err(refusal) = base_checked(&forge, chosen).await {
                return refusal;
            }
            base = chosen.to_owned();
        }
        ("create" | "merge", _) => {
            let rule = &repository_rule(&project, &checkout.path);
            // A `merge` goes into a branch of the rule or nowhere: only a stacked base that is gone
            // moves for it. A `create` has to open somewhere, whichever base is gone.
            if (asked.action == "create" || !rule.contains(&recorded))
                && let Some(moved) = stacked::moved(&forge, &recorded, rule).await
            {
                base = moved.to.clone();
                followed = Some(moved);
            }
            // The branch the merge was let through into. The base the pull request was moved onto
            // on the forge is followed while it is still there, whatever becomes of the merge, so
            // that the user is not asked for it again.
            if asked.action == "merge"
                && let Some([_, _, to]) = &asked.rebased
            {
                if base != *to && asked.rebases(&checkout.path, &recorded, to) {
                    match stacked::open_pulls(&forge, branch, asked.number).await {
                        Ok(open) if open.going_into(to).is_some() => {
                            *rebased = workspaces::move_base(
                                daemon,
                                &workspace,
                                &checkout.path,
                                (&recorded, to),
                                "its pull request was moved onto it on the forge",
                            );
                            base = to.clone();
                            followed = None;
                        }
                        Ok(_) => {}
                        Err(why) => return Outcome::Failed(why),
                    }
                }
                if base != *to {
                    return Outcome::Refused(format!(
                        "refused: this merge was let through into {}, where the pull request of \
                         {} or the base of its workspace does not go any more: nothing was \
                         merged; ask for the merge again, which says the branch it goes into now",
                        masked(to),
                        masked(branch)
                    ));
                }
            }
        }
        _ => {}
    }
    // The stacked base gone from the forge, and where it went.
    let gone = followed
        .as_ref()
        .map(|moved| (recorded.as_str(), moved.to.as_str()));
    let settle = |forge_said: &str| -> String {
        let Some(followed) = &followed else {
            return forge_said.to_owned();
        };
        let taken = match followed.by {
            stacked::By::Merged => None,
            stacked::By::Rule => Some("the repository's base rule"),
            stacked::By::Default => Some("the remote's default branch"),
        };
        let why = match taken {
            None => format!(
                "{} is gone from {}, merged and deleted",
                masked(&recorded),
                forge.slug()
            ),
            Some(taken) => format!(
                "{} was not found on {} and no merged pull request says where it went, so {taken} \
                 is taken",
                masked(&recorded),
                forge.slug()
            ),
        };
        let moved = workspaces::move_base(
            daemon,
            &workspace,
            &checkout.path,
            (&recorded, &followed.to),
            &why,
        );
        match moved {
            Some(moved) => format!("{forge_said} {moved}"),
            None => forge_said.to_owned(),
        }
    };
    if matches!(forge, Forge::Bitbucket { .. }) {
        let on = (daemon, place.project.as_str(), checkout.path.as_str());
        let written = bitbucket::write(
            on,
            &forge,
            (branch, base.as_str()),
            gone,
            &reviewers,
            &deletion,
            asked,
        )
        .await;
        return match written {
            Outcome::Done(said) => {
                if own.is_some() {
                    opened(daemon, &place.project, &checkout.path, branch);
                }
                Outcome::Done(settle(&(said + &reviewers_said)))
            }
            other => other,
        };
    }
    if let Err(problem) = signed_in_to_write().await {
        return Outcome::Failed(problem);
    }
    let slug = forge.slug();
    let repo = forge.gh_repository();
    match asked.action.as_str() {
        "create" => {
            let Some(title) = asked.title.filter(|t| !t.trim().is_empty()) else {
                return Outcome::Refused(
                    "refused: create needs a title: say what the pull request does".into(),
                );
            };
            let body = asked.body.unwrap_or_default();
            let mut args = vec![
                "pr", "create", "-R", &repo, "--head", branch, "--base", &base, "--title", &title,
                "--body", &body,
            ];
            if asked.draft == Some(true) {
                args.push("--draft");
            }
            for reviewer in &reviewers {
                args.extend(["--reviewer", reviewer]);
            }
            for label in &labels {
                args.extend(["--label", label]);
            }
            let since = cut_writes::since();
            let written = gh_write(&args).await.map(|said| (said, None));
            // `gh` puts the reviewers and the labels on once the pull request is there.
            let several = !reviewers.is_empty() || !labels.is_empty();
            let read = Box::pin(async {
                let link = match read_back::pull(&forge, (branch, &base), since).await? {
                    Back::Made(link) => link,
                    other => return Ok(other.map(|link| (link, None))),
                };
                if !several {
                    return Ok(Back::Made((link, None)));
                }
                let edit = read_back::Edit {
                    labels: (&labels, &[]),
                    people: (&reviewers, &[]),
                    ..Default::default()
                };
                let number = link.rsplit('/').next().unwrap_or_default().to_owned();
                let lacks = match read_back::edited(&forge, ("pr", &number), edit).await {
                    Ok(Back::Made(())) => None,
                    Ok(
                        Back::Unseen(said)
                        | Back::Part(said)
                        | Back::Unsure(said)
                        | Back::Not(said),
                    ) => Some(said),
                    Err(why) => Some(format!(
                        "its reviewers and labels could not be read ({why})"
                    )),
                };
                Ok(Back::Made((link, lacks)))
            });
            let what = format!("the pull request of {branch} into {base} was opened in {slug}");
            let ask = (what.as_str(), "look for it with forge list");
            match settled_in_steps(written, several, ask, read).await {
                Ok(((said, lacks), note)) => {
                    let note = match lacks {
                        Some(lacks) => format!("{note}Of what was asked with it: {lacks}. "),
                        None => note,
                    };
                    if own.is_some() {
                        opened(daemon, &place.project, &checkout.path, branch);
                    }
                    // `gh` prints the new pull request's link, which ends with its number.
                    let number = said.trim().rsplit('/').next().unwrap_or_default();
                    let numbered = number.parse::<u64>().is_ok();
                    let on = (
                        place.project.as_str(),
                        forge.kind(),
                        checkout.path.as_str(),
                        number,
                    );
                    if !body.trim().is_empty() && numbered {
                        crate::posts::record_body(daemon, on, &body);
                    }
                    let mut told = format!(
                        "{note}The pull request of {branch} into {base} was opened in {slug}: {}",
                        said.trim()
                    );
                    if asked.delete_branch_on_merge == Some(true) && numbered {
                        // GitHub has no such flag per pull request: Flottille keeps the wish
                        // and applies it when it merges the pull request.
                        crate::posts::record_delete_branch(daemon, on, branch);
                        told += &format!(
                            ". Flottille will delete the branch {} when it merges #{number}",
                            masked(branch)
                        );
                        if own_deletion(&repo).await {
                            told += ": the repository's own setting deletes head branches after \
                                a merge too";
                        }
                    }
                    Outcome::Done(settle(&(told + &reviewers_said)))
                }
                Err(why) => why.into(),
            }
        }
        "merge" => {
            let open = match stacked::open_pulls(&forge, branch, asked.number).await {
                Ok(open) => open,
                Err(why) => return Outcome::Failed(why),
            };
            let Some(number) = open.going_into(&base).map(|pull| pull.number) else {
                return open.refusal(&slug, branch, &base, gone);
            };
            // The session's exception is for one pull request: any other is merged as before.
            let held = asked.excepted.covers(&checkout.path, branch, number);
            let reading = asked.excepted.reads();
            let number_said = number;
            let number = number.to_string();
            let mut bypass = false;
            // The head the user read: a commit pushed between that read and the merge is not
            // merged past the protection.
            let mut bound: Option<String> = None;
            if asked.waive.is_none() || held || reading {
                let viewed =
                    match gh_json(&["pr", "view", &number, "-R", &repo, "--json", FIELDS]).await {
                        Ok(viewed) => viewed,
                        Err(why) => return Outcome::Failed(why),
                    };
                // A pull request that cannot be read is one nothing verified.
                let (blocked, head) = match Pull::of(&viewed) {
                    Some(pull) => (pull.blocks(), pull.head_commit),
                    None => (
                        Some("it could not be read, so nothing verified it".to_owned()),
                        None,
                    ),
                };
                if reading {
                    return MergeRead {
                        repository: checkout.path.clone(),
                        slug: slug.to_string(),
                        branch: branch.to_owned(),
                        base: base.clone(),
                        number: number_said,
                        head,
                        blocks: blocked,
                        bypass: true,
                    }
                    .said();
                }
                let covered = held && asked.excepted.as_read(head.as_deref(), blocked.as_deref());
                // Bypassed only where a block refuses it: a merge nothing blocks is a plain one.
                bypass = covered && blocked.is_some();
                if bypass {
                    bound = head;
                }
                if let Some(blocks) = &blocked
                    && held
                    && !covered
                    && asked.waive.is_none()
                {
                    return Outcome::Refused(asked.excepted.changed(
                        &number,
                        branch,
                        &slug.to_string(),
                        blocks,
                    ));
                }
                if let Some(blocks) = blocked
                    && !covered
                    && asked.waive.is_none()
                {
                    return Outcome::Refused(format!(
                        "refused: the pull request #{number} of {branch} in {slug} is not \
                         merged: {blocks}; wait for its checks, or have it waived by the user \
                         (waive, with their words)"
                    ));
                }
            }
            let method = asked.method();
            let flag = format!("--{method}");
            let on = (
                place.project.as_str(),
                forge.kind(),
                checkout.path.as_str(),
                number.as_str(),
            );
            let kept = deletion.decide(daemon, on);
            let mut args = vec!["pr", "merge", &number, "-R", &repo, &flag];
            // `-R` names the repository, so that `gh` never touches a local branch of a
            // checkout, which a workspace may be using.
            if matches!(kept, Branch::Delete) {
                args.push("--delete-branch");
            }
            // What the user could do by hand on the forge, they let this session do.
            if bypass {
                args.push("--admin");
            }
            if let Some(head) = &bound {
                args.extend(["--match-head-commit", head]);
            }
            let message = asked.message.as_deref().map(squash_message);
            if let Some((subject, body)) = &message {
                args.extend(["--subject", subject, "--body", body]);
            }
            let written = gh_write(&args).await.map(|_| None);
            let said = match &written {
                Err(Unwritten::Refused(why) | Unwritten::Cut(why)) => why.clone(),
                Ok(_) => String::new(),
            };
            // `gh` deletes the branch once the merge is done: it may have stopped between.
            let several = matches!(kept, Branch::Delete);
            let read = Box::pin(async {
                let by = match read_back::merged(&forge, &number).await? {
                    Ok(Some(by)) => format!("by {by}"),
                    Ok(None) => "GitHub does not say by whom".to_owned(),
                    Err(state) => {
                        let still = if state == "open" { "still " } else { "" };
                        return Ok(Back::Unseen(format!("read back, it is {still}{state}")));
                    }
                };
                if !several {
                    return Ok(Back::Made(Some(by)));
                }
                let there = match stacked::has_branch(&forge, branch).await {
                    Ok(false) => "is gone",
                    Ok(true) => "is still there",
                    Err(_) => "could not be read",
                };
                Ok(Back::Made(Some(format!(
                    "{by}; its branch {} {there}",
                    masked(branch)
                ))))
            });
            let what = format!("the pull request #{number} of {branch} in {slug} was merged");
            let ask = (what.as_str(), "read it with forge show");
            match settled_in_steps(written, several, ask, read).await {
                // The user may have merged it on the forge meanwhile: neither the method is said,
                // nor the merge recorded as the agent's.
                Ok((Some(read), _)) => Outcome::Done(settle(&format!(
                    "{said}. Read back, the pull request #{number} of {branch} in {slug} is \
                     merged, {read}. This call may not be what merged it."
                ))),
                Ok((None, note)) => {
                    crate::posts::record_change(daemon, on, &asked.agent, crate::who::MERGED);
                    // `gh` was told to leave it, but the repository's own setting may not.
                    let said = match &kept {
                        Branch::Left(why) if own_deletion(&repo).await => format!(
                            ", and the repository's own setting deletes head branches: GitHub \
                             deletes {} although {why}; gh cannot stop it",
                            masked(branch)
                        ),
                        _ => kept.said(branch),
                    };
                    Outcome::Done(settle(&format!(
                        "{note}The pull request #{number} of {branch} was merged by {method} into \
                         {base} in {slug}{said}."
                    )))
                }
                Err(Undone::Failed(why)) => {
                    // Refused by the forge: when the repository forbids the method, say which
                    // ones it allows rather than GitHub's own sentence.
                    let fields = "squashMergeAllowed,mergeCommitAllowed,rebaseMergeAllowed";
                    match gh_json(&["repo", "view", &repo, "--json", fields]).await {
                        Ok(allows) => {
                            let allowed: Vec<&str> = MERGE_METHODS
                                .into_iter()
                                .zip(fields.split(','))
                                .filter(|(_, field)| allows[*field] == true)
                                .map(|(method, _)| method)
                                .collect();
                            if allowed.contains(&method) {
                                Outcome::Failed(why)
                            } else {
                                Outcome::Refused(format!(
                                    "refused: {}",
                                    method_refused(&slug, method, &allowed, &[])
                                ))
                            }
                        }
                        Err(_) => Outcome::Failed(why),
                    }
                }
                Err(why) => why.into(),
            }
        }
        "rerun" => {
            let runs = match gh_json(&[
                "run",
                "list",
                "-R",
                &repo,
                "--branch",
                branch,
                "--limit",
                "50",
                "--json",
                "databaseId,headSha,conclusion,workflowName,createdAt",
            ])
            .await
            {
                Ok(runs) => runs,
                Err(why) => return Outcome::Failed(why),
            };
            let runs = runs.as_array().cloned().unwrap_or_default();
            // The runs of the branch's last commit, the newest listed first; of each workflow, its
            // latest run alone, as the pull request's checks count them.
            let head = runs.first().and_then(|run| run["headSha"].as_str());
            let of_head: Vec<&Value> = runs
                .iter()
                .filter(|run| run["headSha"].as_str() == head)
                .rev()
                .collect();
            let workflow = |run: &&Value| run["workflowName"].as_str().unwrap_or("").to_owned();
            let created = |run: &&Value| {
                run["createdAt"]
                    .as_str()
                    .and_then(crate::session_read::form)
            };
            let failed: Vec<&Value> = latest(of_head, workflow, created)
                .into_iter()
                .filter(|run| run["conclusion"] == "failure")
                .collect();
            if failed.is_empty() {
                return Outcome::Refused(format!(
                    "refused: no pipeline of {branch}'s last commit failed in {slug}: there is \
                     nothing to re-run"
                ));
            }
            let mut done = Vec::new();
            for run in failed {
                let id = run["databaseId"].as_u64().unwrap_or(0).to_string();
                if let Err(why) = gh_write(&["run", "rerun", &id, "-R", &repo, "--failed"]).await {
                    let what = format!("the failed jobs of the run {id} were started again");
                    return why.unread(&what, "look at forge runs").into();
                }
                done.push(format!(
                    "{} ({id})",
                    masked(run["workflowName"].as_str().unwrap_or("pipeline"))
                ));
            }
            Outcome::Done(format!(
                "The failed jobs of {} were started again in {slug}.",
                done.join(", ")
            ))
        }
        action => Outcome::Refused(format!("refused: forge {action} writes nothing here")),
    }
}

/// Whether the repository itself deletes the head branch of a pull request once merged
/// (GitHub's "automatically delete head branches"); false when it cannot be read.
async fn own_deletion(repo: &str) -> bool {
    gh_json(&["repo", "view", repo, "--json", "deleteBranchOnMerge"])
        .await
        .is_ok_and(|viewed| viewed["deleteBranchOnMerge"] == true)
}

/// The project's message checks on what a write gives the forge: the title of a pull request
/// it opens, the message of a squash merge (`crate::message_checks`).
async fn messages_checked(
    at: &crate::message_checks::Where<'_>,
    asked: &ForgeCall,
) -> Result<(), String> {
    use crate::message_checks::{Checked, check};
    match (asked.action.as_str(), &asked.title, &asked.message) {
        ("create", Some(title), _) if !title.trim().is_empty() => {
            check(at, Checked::Title, title).await
        }
        ("merge", _, Some(message)) => check(at, Checked::Squash, message).await,
        _ => Ok(()),
    }
}

/// A squash message as `gh pr merge` takes it: its first line, the subject, and the rest, the
/// body, from its first line that is not blank.
fn squash_message(message: &str) -> (&str, &str) {
    let (subject, body) = message.split_once('\n').unwrap_or((message, ""));
    (
        subject.trim_end(),
        body.trim_start_matches(['\n', '\r']).trim_end(),
    )
}

/// `gh <args>`'s output, masked, or a sentence saying why it failed.
pub(crate) async fn gh_text(args: &[&str]) -> Result<String, String> {
    gh_write(args).await.map_err(Unwritten::of_a_read)
}

/// `gh_text` for a call that writes: one that was cut is told from one GitHub refused.
pub(crate) async fn gh_write(args: &[&str]) -> Result<String, Unwritten> {
    let shown = format!("gh {}", args[..2].join(" "));
    let said = cut_writes::answered(&shown, gh(args).await, "Flottille cannot find gh")?;
    Ok(masked(&said))
}

/// `gh_write`'s answer as JSON. One that is none says as little of what was done as no answer.
pub(crate) async fn gh_write_json(args: &[&str]) -> Result<Value, Unwritten> {
    let shown = args[..2].join(" ");
    serde_json::from_str(&gh_write(args).await?)
        .map_err(|error| Unwritten::Cut(format!("gh {shown} answered what is not JSON: {error}")))
}

/// What `forge show` answers for a workspace: the texts of the comments and reviews only when `full`, otherwise
/// their number and the way to get them, for the `repository` that was asked when one was.
fn read_text(workspace: &Workspace, read: &Read, full: bool, asked: Option<&str>) -> String {
    let again = match asked {
        Some(repository) => format!(
            "{{\"action\": \"show\", \"workspace\": {}, \"repository\": {}, \"detail\": \
             \"full\"}}",
            Value::from(workspace.name.as_str()),
            Value::from(repository)
        ),
        None => format!(
            "{{\"action\": \"show\", \"workspace\": {}, \"detail\": \"full\"}}",
            Value::from(workspace.name.as_str())
        ),
    };
    let mut text = format!(
        "The pull requests of workspace {}, branch {}:\n",
        workspace.name, workspace.branch
    );
    if let Some(problem) = &read.problem {
        text.push_str(&format!("{problem}.\n"));
    }
    for repository in &read.repositories {
        let named = match &repository.forge {
            Some(forge) => format!("{} ({})", repository.path, forge.slug()),
            None => repository.path.clone(),
        };
        if let Some(note) = &repository.note {
            text.push_str(&format!("\n{named}: {note}.\n"));
            continue;
        }
        if let Some(error) = &repository.error {
            text.push_str(&format!(
                "\n{named}: the forge could not be read: {error}\n"
            ));
            continue;
        }
        if repository.blocked {
            continue;
        }
        let Some(pull) = &repository.pull else {
            text.push_str(&format!(
                "\n{named}: no pull request for {}.\n",
                repository.branch
            ));
            continue;
        };
        pull_text(
            &mut text,
            &named,
            &repository.path,
            pull,
            full,
            &again,
            None,
        );
    }
    text
}

/// A comment's text as `forge show` says it, cut, its lines indented under the one that names its
/// author, and whether an agent of Flottille posted it. What a user wrote may lead the agent to a
/// page; what an agent wrote never does.
fn comment_body(comment: &Comment) -> (String, bool) {
    let (body, agent) = comment.unmarked();
    let body: String = body.chars().take(COMMENT_CHARS).collect();
    if !agent {
        crate::web::shown(&body, crate::web::Source::Link);
    }
    (body.replace('\n', "\n    "), agent)
}

/// A pull request, as `forge show` says it: the texts of its comments and reviews only when
/// `full`, otherwise their number and `again`, the call that gives them.
fn pull_text(
    text: &mut String,
    named: &str,
    repository: &str,
    pull: &Pull,
    full: bool,
    again: &str,
    age: Option<u64>,
) {
    // The forge's own fields may lead the agent to a page; what it asked with never does, nor a
    // title, which an agent may have written.
    crate::web::shown(&pull.url, crate::web::Source::Link);
    text.push_str(&format!(
        "\n{named}: pull request #{}, {}, {} into {}: {}\n  {}\n",
        pull.number, pull.state, pull.head, pull.base, pull.title, pull.url
    ));
    if let Some(age) = age {
        text.push_str(&format!(
            "  ({}; \"fresh\": true reads it again)\n",
            reads::age_text(age)
        ));
    }
    match pull.mergeable {
        Some(true) => text.push_str(&format!(
            "  mergeable: yes, no conflict with {}\n",
            pull.base
        )),
        Some(false) => text.push_str(&format!(
            "  mergeable: no, it conflicts with {}\n",
            pull.base
        )),
        None => text.push_str("  mergeable: not known yet\n"),
    }
    text.push_str(&format!("  review: {}\n", pull.review.unwrap_or("none")));
    if !pull.reviewers.is_empty() {
        let each: Vec<String> = pull
            .reviewers
            .iter()
            .map(|(name, state, handle)| match handle.is_empty() {
                true => format!("{name} {state}"),
                false => format!("{name} ({handle}) {state}"),
            })
            .collect();
        text.push_str(&format!("  reviewers: {}\n", each.join(", ")));
    }
    match pull.mark() {
        None => match &pull.not_started {
            Some(commit) => text.push_str(&format!(
                "  checks: not started yet for {commit}, ask again in a moment\n"
            )),
            None => text.push_str("  checks: none ran on this pull request\n"),
        },
        Some(mark) => {
            let each: Vec<String> = pull
                .checks
                .iter()
                .map(|(name, state)| format!("{name} {state}"))
                .collect();
            text.push_str(&format!("  checks: {mark} ({})\n", each.join(", ")));
        }
    }
    text.push_str(&logs::text(&pull.jobs, repository));
    if let Some(ci) = &pull.ci {
        text.push_str(&format!("  {}\n", ci.line()));
    }
    if let Some(closing) = &pull.closing {
        let (body, agent) = comment_body(closing);
        let who = match (closing.author.as_str(), agent) {
            ("", false) => String::new(),
            ("", true) => format!(" ({BY_AGENT})"),
            (author, false) => format!(" ({author})"),
            (author, true) => format!(" ({author}, {BY_AGENT})"),
        };
        text.push_str(&format!("  closing comment{who}: {body}\n"));
    }
    // Bitbucket gives a thread's comments among the others: they are said in their thread.
    let in_threads: Vec<&str> = match &pull.threads {
        Some(Ok((threads, _))) => threads
            .iter()
            .flat_map(|t| &t.comments)
            .filter_map(|c| c.id.as_deref())
            .collect(),
        _ => Vec::new(),
    };
    let comments: Vec<Comment> = pull
        .comments
        .iter()
        .filter(|c| !full || c.id.as_deref().is_none_or(|id| !in_threads.contains(&id)))
        .cloned()
        .collect();
    for (title, comments) in [("comments", &comments), ("reviews", &pull.reviews)] {
        let said: Vec<&Comment> = comments.iter().filter(|c| !c.body.is_empty()).collect();
        if said.is_empty() {
            continue;
        }
        if !full {
            text.push_str(&format!(
                "  {title}: {}, read them with forge {again}\n",
                said.len()
            ));
            continue;
        }
        text.push_str(&format!("  {title} ({}):\n", said.len()));
        for comment in said {
            let state = comment
                .state
                .as_deref()
                .map_or(String::new(), |s| format!(", {s}"));
            let (body, agent) = comment_body(comment);
            let agent = if agent {
                format!(" ({BY_AGENT})")
            } else {
                String::new()
            };
            text.push_str(&format!("  - {}{agent}{state}: {body}\n", comment.author));
        }
    }
    threads_text(text, pull, full, again);
}

/// A pull request's review threads, as `forge show` says them: with `full`, each with its file,
/// line, side and state, then its comments with their author and date; otherwise how many, and
/// how many are unresolved.
fn threads_text(text: &mut String, pull: &Pull, full: bool, again: &str) {
    let (threads, more) = match &pull.threads {
        None => return,
        Some(Err(why)) => {
            text.push_str(&format!("  review threads: could not be read: {why}\n"));
            return;
        }
        Some(Ok((threads, _))) if threads.is_empty() => return,
        Some(Ok((threads, more))) => (threads, *more),
    };
    let open = threads.iter().filter(|t| t.resolved == Some(false)).count();
    let counted = match more {
        true => format!("{} read, the forge has more", threads.len()),
        false => threads.len().to_string(),
    };
    if !full {
        text.push_str(&format!(
            "  review threads: {counted}, {open} unresolved, read them with forge {again}\n"
        ));
        return;
    }
    text.push_str(&format!(
        "  review threads ({counted}, {open} unresolved; reply {{thread, body}} answers in one, \
         resolve {{thread, resolved}} marks it):\n"
    ));
    for thread in threads {
        // A thread with more comments than were read says so: its last ones are not shown.
        let cut = match thread.comments_total {
            Some(total) if total > thread.comments.len() as u64 => format!(
                " ({total} comments, only the first {} shown)",
                thread.comments.len()
            ),
            _ => String::new(),
        };
        text.push_str(&format!(
            "  - thread {} on {}, {}{cut}:\n",
            thread.id,
            thread.place(),
            thread.state()
        ));
        for comment in &thread.comments {
            let (body, agent) = comment_body(comment);
            let agent = match agent {
                true => format!(" ({BY_AGENT})"),
                false => String::new(),
            };
            let at = comment.at.map_or(String::new(), |at| {
                format!(", {}", crate::session_read::shown_date(at))
            });
            let body = body.replace("\n    ", "\n      ");
            text.push_str(&format!("    - {}{agent}{at}: {body}\n", comment.author));
        }
    }
}

/// What `gh pr list` is asked of each pull request a round of the items lists: the cheap fields
/// alone. The checks, reviews and comments nested in a list of a whole history are what makes
/// GitHub's GraphQL time out; they are read one pull request at a time (`Pulls::detail`).
const LIST_FIELDS: &str = "number,title,state,isDraft,headRefName,headRefOid,baseRefName,\
    mergeCommit,isCrossRepository,url,author,assignees,labels,updatedAt,createdAt,reviewRequests,\
    mergedAt,mergedBy";
/// The most pull requests or issues one list asks `gh` for.
pub(crate) const ALL: &str = "1000";
const ALL_COUNT: usize = 1000;

/// What a gh read says of something the forge does not have, or no longer has.
pub(crate) fn not_found(error: &str) -> bool {
    ["no pull requests found", "Could not resolve to", "404"]
        .iter()
        .any(|said| error.contains(said))
}

/// The names a list of GitHub objects holds under `key`, masked.
pub(crate) fn names_of(list: &Value, key: &str) -> Vec<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item[key].as_str())
        .map(masked)
        .collect()
}

/// The pull requests of one repository of a project as the items read them (`docs/items.md`):
/// its forge, checked to agree with the remote, and the context `bkt` is given, found once.
pub(crate) struct Pulls {
    forge: Forge,
    path: String,
    context: Option<String>,
    /// Read now, whatever the daemon keeps of them: the user asked.
    now: bool,
}

impl Pulls {
    /// Ready to read: the forge declared and agreeing with the remote, its command line there and
    /// signed in.
    pub(crate) async fn open(checkout: &Checkout, now: bool) -> Result<Pulls, String> {
        let forge = match declared_forge(checkout).await {
            Ok(forge) => forge,
            Err(None) => return Err(NO_FORGE.into()),
            Err(Some(why)) => return Err(why),
        };
        let context = match &forge {
            Forge::GitHub { .. } => {
                match now {
                    true => signed_in().await?,
                    false => shared::signed_in().await?,
                }
                None
            }
            Forge::Bitbucket { .. } => Some(bitbucket::Contexts::default().of(&forge).await?),
        };
        Ok(Pulls {
            forge,
            path: checkout.path.clone(),
            context,
            now,
        })
    }

    pub(crate) fn forge(&self) -> &Forge {
        &self.forge
    }

    /// Whether the forge can say who the user is: Bitbucket Data Center cannot.
    pub(crate) fn knows_me(&self) -> bool {
        !matches!(self.forge, Forge::Bitbucket { .. }) || bitbucket::cloud(&self.forge)
    }

    /// The pull requests that changed since `since` (RFC 3339, UTC), all of them without it, with
    /// their cheap fields only. `stored` are those kept of the repository: on Data Center, which
    /// lists its open pull requests alone, one that left the list is read by itself.
    pub(crate) async fn list(
        &self,
        since: Option<&str>,
        stored: &[flottille_core::item::Item],
    ) -> Result<crate::items::Listing, String> {
        let context = self.context.as_deref().unwrap_or_default();
        if let Forge::Bitbucket { .. } = self.forge {
            return bitbucket::list_pulls(&self.forge, context, &self.path, since, stored).await;
        }
        let repo = self.forge.gh_repository();
        let search = since.map(|since| format!("updated:>={since}"));
        let mut args = vec!["pr", "list", "-R", &repo, "--state", "all", "--limit", ALL];
        if let Some(search) = &search {
            args.extend(["--search", search]);
        }
        args.extend(["--json", LIST_FIELDS]);
        let listed = gh_json(&args).await?;
        let values = listed.as_array().cloned().unwrap_or_default();
        let note = (values.len() >= ALL_COUNT).then(|| {
            format!("only the newest {ALL} pull requests are listed; older ones, if any, are not")
        });
        let items = values
            .iter()
            .filter_map(|value| listed_pull(&self.path, value))
            .collect();
        Ok(crate::items::Listing {
            items,
            note,
            details: true,
            log: Vec::new(),
        })
    }

    /// The pull request `number`, which GitHub says changed at `updated_at`, as a list says it:
    /// what `detail` says of it is read with it.
    pub(crate) async fn one(
        &self,
        number: u64,
        updated_at: Option<&str>,
    ) -> Result<Option<crate::items::Fetched>, String> {
        let moved = shared::Moved::at(updated_at);
        match shared::view(&self.forge, number, moved).await {
            Ok(value) => Ok(listed_pull(&self.path, &value)),
            Err(error) if not_found(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// The stored open pull requests that GitHub no longer lists open, each read alone
    /// (`swept`). Bitbucket has none to find: Data Center reads its own at every round, and
    /// Cloud deletes no pull request.
    pub(crate) async fn swept(
        &self,
        stored: &[flottille_core::item::Item],
        listed: &[crate::items::Fetched],
    ) -> Result<Vec<crate::items::Fetched>, String> {
        if let Forge::Bitbucket { .. } = self.forge {
            return Ok(Vec::new());
        }
        let repo = self.forge.gh_repository();
        swept("pr", &repo, LIST_FIELDS, stored, listed, |value| {
            listed_pull(&self.path, value)
        })
        .await
    }

    /// Reads the checks, reviews and comments of a listed pull request, as `forge show` reads
    /// them; false when the forge no longer has it. True without `detailed` when a part of it
    /// could not be found: what is stored of it is kept.
    pub(crate) async fn detail(&self, fetched: &mut crate::items::Fetched) -> Result<bool, String> {
        let context = self.context.as_deref().unwrap_or_default();
        if let Forge::Bitbucket { .. } = self.forge {
            return bitbucket::detail(&self.forge, context, fetched).await;
        }
        let number = fetched.item.key.clone();
        let asked: u64 = number.parse().unwrap_or_default();
        let read = match self.now {
            true => view(&self.forge, asked).await,
            false => {
                let moved = shared::Moved::at(fetched.item.updated_at.as_deref());
                shared::view(&self.forge, asked, moved).await
            }
        };
        let viewed = match read {
            Ok(viewed) => viewed,
            Err(error) if not_found(&error) => return Ok(false),
            Err(error) => return Err(error),
        };
        let pull = Pull::of(&viewed)
            .ok_or_else(|| format!("gh pr view {number} answered no pull request"))?;
        let read = fetched_pull(&self.path, "github", &pull, true);
        // What the list said of it that `gh pr view` is not asked: whom a review waits on.
        let requested = fetched.item.details["requested"].take();
        fetched.item.details = read.item.details;
        // Whose review is asked, as read now when `gh pr view` says it, else as the list said it.
        let requested = match viewed["reviewRequests"].is_array() {
            true => self::requested(&viewed["reviewRequests"]).into(),
            false => requested,
        };
        if !requested.is_null() {
            fetched.item.details["requested"] = requested;
        }
        say_merge(&mut fetched.item, &viewed);
        fetched.item.checks = github_checks(&viewed);
        fetched.comments = read.comments;
        fetched.reviews = read.reviews;
        fetched.detailed = true;
        fetched.merged_by = read.merged_by;
        Ok(true)
    }

    /// The checks of the pull request `number` now, which its forge last said changed at
    /// `updated_at`: they move without it.
    pub(crate) async fn checks(
        &self,
        number: u64,
        updated_at: Option<&str>,
    ) -> Result<Vec<flottille_core::item::Check>, String> {
        let context = self.context.as_deref().unwrap_or_default();
        if let Forge::Bitbucket { .. } = self.forge {
            return bitbucket::checks_now(&self.forge, context, number).await;
        }
        if !self.now {
            let moved = shared::Moved::at(updated_at);
            let viewed = shared::view(&self.forge, number, moved).await?;
            return Ok(github_checks(&viewed));
        }
        let number = number.to_string();
        let repo = self.forge.gh_repository();
        let viewed = gh_json(&[
            "pr",
            "view",
            &number,
            "-R",
            &repo,
            "--json",
            "statusCheckRollup",
        ])
        .await?;
        Ok(github_checks(&viewed))
    }
}

/// A pull request as `gh pr list --json LIST_FIELDS` says it, its cheap fields alone.
fn listed_pull(path: &str, value: &Value) -> Option<crate::items::Fetched> {
    let pull = Pull::of(value)?;
    let mut fetched = fetched_pull(path, "github", &pull, false);
    let item = &mut fetched.item;
    item.author = value["author"]["login"].as_str().map(masked);
    item.assignees = names_of(&value["assignees"], "login");
    item.labels = names_of(&value["labels"], "name");
    item.updated_at = value["updatedAt"].as_str().map(masked);
    item.details["requested"] = requested(&value["reviewRequests"]).into();
    say_merge(item, value);
    fetched.created_at = value["createdAt"]
        .as_str()
        .and_then(crate::session_read::form);
    Some(fetched)
}

/// When `item` was merged and by whom, as `gh` says it of a pull request: kept as null when it says
/// no date, so that one stored before the date was kept is told from it.
fn say_merge(item: &mut flottille_core::item::Item, value: &Value) {
    if item.state == "merged" {
        item.details["merged_at"] = json!(value["mergedAt"].as_str().map(masked));
        item.details["merged_by"] = json!(value["mergedBy"]["login"].as_str().map(masked));
    }
}

/// When a stored pull request was merged, in milliseconds, when its forge said it.
pub(crate) fn merged_at(item: &flottille_core::item::Item) -> Option<u64> {
    crate::session_read::form(item.details["merged_at"].as_str()?)
}

/// The people a review is asked of and not given yet, as `gh pr list --json reviewRequests` says
/// them (GitHub drops a reviewer from it once they reviewed): each `{name, login}`, by the name
/// they set, else their login, never their account's id or an e-mail. The login is only compared
/// with the user's (`blocked`). A team or a bot is no person: gh says which (`__typename`).
fn requested(list: &Value) -> Vec<Value> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter(|who| who["__typename"].as_str().is_none_or(|kind| kind == "User"))
        .filter(|who| who["login"].as_str().is_some_and(|login| !login.is_empty()) && !is_bot(who))
        .map(|who| {
            let login = masked(who["login"].as_str().unwrap_or_default());
            let name = who["name"].as_str().unwrap_or_default();
            let name = match name.is_empty() || name.contains('@') {
                true => login.clone(),
                false => masked(name),
            };
            json!({"name": name, "login": login})
        })
        .collect()
}

/// The stored open pull requests or issues (`kind`: `pr`, `issue`) of `repo` that its open list
/// no longer holds and that this round did not list, each read alone with `gh <kind> view
/// --json <fields>` and made an item by `read`: what a search of what changed never shows again
/// (an issue deleted or transferred, an update its index missed). One not found, or that `read`
/// refuses (moved to another repository), is closed and removed. Nothing is read alone when the
/// open list is cut at its cap: those missing from it may still be open.
pub(crate) async fn swept(
    kind: &str,
    repo: &str,
    fields: &str,
    stored: &[flottille_core::item::Item],
    listed: &[crate::items::Fetched],
    read: impl Fn(&Value) -> Option<crate::items::Fetched>,
) -> Result<Vec<crate::items::Fetched>, String> {
    let open = gh_json(&[
        kind, "list", "-R", repo, "--state", "open", "--limit", ALL, "--json", "number",
    ])
    .await?;
    let open: Vec<String> = open
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|value| value["number"].as_u64())
        .map(|number| number.to_string())
        .collect();
    if open.len() >= ALL_COUNT {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    for old in stored.iter().filter(|old| {
        matches!(old.state.as_str(), "open" | "draft")
            && !open.contains(&old.key)
            && !listed.iter().any(|l| l.item.key == old.key)
    }) {
        let alone = match gh_json(&[kind, "view", &old.key, "-R", repo, "--json", fields]).await {
            Ok(value) => read(&value),
            Err(error) if not_found(&error) => None,
            Err(error) => return Err(error),
        };
        found.push(alone.unwrap_or_else(|| crate::items::Fetched::removed(old.clone())));
    }
    Ok(found)
}

/// Who closed, merged or reopened the Bitbucket pull request `number` (`who`, "Who did it").
pub(crate) async fn bitbucket_history(forge: &Forge, number: &str) -> Result<Vec<Value>, String> {
    bitbucket::history(forge, number).await
}

/// Whom the forge says the user is signed in as: GitHub's login, Bitbucket Cloud's display name
/// (the name its pull requests say); none when it does not say, Data Center included.
pub(crate) async fn me(forge: &Forge) -> Option<String> {
    match forge {
        Forge::GitHub { .. } => gh_json(&["api", "user"]).await.ok()?["login"]
            .as_str()
            .map(masked),
        Forge::Bitbucket { .. } if bitbucket::cloud(forge) => {
            let context = bitbucket::Contexts::default().of(forge).await.ok()?;
            bitbucket::me(&context).await
        }
        Forge::Bitbucket { .. } => None,
    }
}

/// A pull request as an item: what is proper to a pull request in its details. Listed only
/// (`detailed` false), what a list does not say is left out, not said as none.
fn fetched_pull(path: &str, source: &str, pull: &Pull, detailed: bool) -> crate::items::Fetched {
    let mut details = json!({
        "head": pull.head,
        "base": pull.base,
        "head_commit": pull.head_commit,
        "cross": pull.cross,
    });
    if let Some(merge) = &pull.merge_commit {
        details["merge_commit"] = json!(merge);
    }
    if let Some((by, at)) = &pull.ended {
        details["merged_at"] = json!(crate::session_read::shown_date(*at));
        details["merged_by"] = json!(by);
    }
    // Bitbucket's list says the description, GitHub's does not.
    if detailed || source == "bitbucket" {
        details["description"] = json!(pull.description);
    }
    if detailed {
        details["mergeable"] = json!(pull.mergeable);
        details["review"] = json!(pull.review);
        details["comments"] = json!(pull.comments.len());
        details["reviews"] = json!(pull.reviews.len());
    }
    if !pull.reviewers.is_empty() {
        details["reviewers"] = pull.reviewers.iter().map(reviewer_json).collect();
    }
    crate::items::Fetched {
        item: flottille_core::item::Item {
            project: String::new(),
            kind: "pull".into(),
            source: source.into(),
            repository: path.into(),
            key: pull.number.to_string(),
            title: pull.title.clone(),
            state: pull.state.into(),
            author: None,
            assignees: Vec::new(),
            labels: Vec::new(),
            url: Some(pull.url.clone()).filter(|url| !url.is_empty()),
            updated_at: None,
            seen_at: 0,
            mine: false,
            details,
            checks: pull
                .checks
                .iter()
                .map(|(name, state)| flottille_core::item::Check {
                    name: name.clone(),
                    state: (*state).into(),
                    started_at: None,
                    ended_at: None,
                    link: None,
                    outcome: None,
                })
                .collect(),
        },
        comments: pull.comments.iter().map(crate::items::Said::of).collect(),
        reviews: pull.reviews.iter().map(crate::items::Said::of).collect(),
        created_at: None,
        detailed,
        merged_by: pull.ended.as_ref().map(|(login, _)| login.clone()),
    }
}

/// The checks of `statusCheckRollup`, with when each started and ended and its link. A check run
/// not completed says its end as the year 1, which is no end.
fn github_checks(value: &Value) -> Vec<flottille_core::item::Check> {
    let time = |check: &Value, key: &str| {
        check[key]
            .as_str()
            .filter(|at| !at.starts_with("0001-"))
            .map(masked)
    };
    rollup(value)
        .into_iter()
        .map(|check| {
            let (name, state) = check_of(check);
            flottille_core::item::Check {
                name,
                state: state.into(),
                started_at: time(check, "startedAt").or_else(|| time(check, "createdAt")),
                ended_at: time(check, "completedAt"),
                link: check["detailsUrl"]
                    .as_str()
                    .or(check["targetUrl"].as_str())
                    .filter(|link| !link.is_empty())
                    .map(masked),
                outcome: outcome_of(check, state),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `gh auth status` prints when its API call fails with `cause` (cli/cli,
    /// `auth/status/status.go`): the shape of a bad token, whatever the cause.
    fn gh_failing(cause: &str) -> Result<(bool, String, String), Gh> {
        Ok((
            false,
            String::new(),
            format!(
                "github.com\n  X Failed to log in to github.com account octocat (keyring)\n  - \
                 Active account: true\n  - The token in keyring is invalid.\n  - Error: {cause}\n"
            ),
        ))
    }

    #[test]
    fn gh_failing_on_its_api_is_judged_by_its_error_line_not_by_its_bad_token_shape() {
        for cause in [
            "Get \"https://api.github.com/user\": dial tcp: lookup api.github.com: no such host",
            "HTTP 502: Bad Gateway (https://api.github.com/graphql)",
            "HTTP 403: API rate limit exceeded (https://api.github.com/graphql)",
        ] {
            assert_eq!(
                auth_of("gh", gh_failing(cause)),
                Auth::Unchecked(cause.to_owned()),
                "{cause}"
            );
        }
        for cause in [
            "HTTP 401: Bad credentials (https://api.github.com/graphql)",
            "HTTP 401: The token has expired",
        ] {
            assert_eq!(
                auth_of("gh", gh_failing(cause)),
                Auth::NotSignedIn,
                "{cause}"
            );
        }
    }

    #[test]
    fn a_reason_never_shows_the_login_of_an_account() {
        // gh's timeout has no `- Error:` line: its first line names the account.
        let ran = Ok((
            false,
            String::new(),
            "github.com\n  X Timeout trying to log in to github.com account octocat (keyring)\n"
                .to_owned(),
        ));
        let Auth::Unchecked(why) = auth_of("gh", ran) else {
            panic!("a timeout says nothing of the login");
        };
        assert!(!why.contains("octocat"), "{why}");
        assert!(why.contains("Timeout"), "{why}");
    }

    #[test]
    fn glab_s_reason_is_its_failed_call_not_its_host() {
        let ran = Ok((
            false,
            String::new(),
            "gitlab.com\n  x gitlab.com: API call failed: 502 Bad Gateway\n".to_owned(),
        ));

        assert_eq!(
            auth_of("glab", ran),
            Auth::Unchecked("API call failed: 502 Bad Gateway".to_owned())
        );
    }

    #[test]
    fn a_reason_is_masked_before_it_is_cut() {
        let token = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
        // The token starts before the cut and ends after it: cut first, it would be half shown.
        let line = format!("Error: {} {token}", "x".repeat(180));

        let said = error_line(&line, "").unwrap();

        assert!(!said.contains("ghp_"), "{said}");
        assert!(!said.contains("abcdefghij"), "{said}");
    }

    #[test]
    fn a_recorded_url_keeps_no_credentials() {
        for (url, kept) in [
            (
                "https://someone:ghp_secret@github.com/acme/app.git",
                "https://github.com/acme/app.git",
            ),
            (
                "https://ghp_secret@github.com/acme/app.git",
                "https://github.com/acme/app.git",
            ),
            (
                "ssh://git@github.com/acme/app.git",
                "ssh://github.com/acme/app.git",
            ),
            ("git@github.com:acme/app.git", "git@github.com:acme/app.git"),
            ("/srv/git/app.git", "/srv/git/app.git"),
        ] {
            assert_eq!(without_credentials(url), kept, "{url}");
        }
    }

    #[test]
    fn the_checks_make_one_mark() {
        let pull = |checks: Value| {
            Pull::of(&json!({"number": 1, "state": "OPEN", "statusCheckRollup": checks})).unwrap()
        };
        let run = |status: &str, conclusion: &str| json!({"__typename": "CheckRun", "name": "build", "status": status, "conclusion": conclusion});
        let status =
            |state: &str| json!({"__typename": "StatusContext", "context": "ci", "state": state});
        assert_eq!(pull(json!([])).mark(), None);
        assert_eq!(
            pull(json!([
                run("COMPLETED", "SUCCESS"),
                run("COMPLETED", "SKIPPED")
            ]))
            .mark(),
            Some("passing")
        );
        assert_eq!(
            pull(json!([run("COMPLETED", "SUCCESS"), run("IN_PROGRESS", "")])).mark(),
            Some("pending")
        );
        assert_eq!(
            pull(json!([run("IN_PROGRESS", ""), status("ERROR")])).mark(),
            Some("failing")
        );
        assert_eq!(
            pull(json!([status("SUCCESS")])).checks,
            [("ci".to_owned(), "passing")]
        );
    }

    #[test]
    fn nothing_that_passed_blocks_the_merge_as_much_as_a_failure() {
        let blocked = |checks: &[(&str, &'static str)]| {
            let checks: Vec<(String, &'static str)> =
                checks.iter().map(|(n, s)| ((*n).to_owned(), *s)).collect();
            blocks(&checks, None, None)
        };
        assert_eq!(
            blocked(&[]).as_deref(),
            Some("no check ran on this pull request")
        );
        assert_eq!(
            blocked(&[("build", "skipped"), ("lint", "skipped")]).as_deref(),
            Some("all its checks were skipped (build, lint), none passed")
        );
        assert_eq!(blocked(&[("build", "passing"), ("lint", "skipped")]), None);
        assert_eq!(
            blocked(&[("build", "skipped"), ("lint", "failing")]).as_deref(),
            Some("its checks fail (lint)")
        );
    }

    #[test]
    fn a_stopped_check_blocks_the_merge_and_says_how_to_run_it_again() {
        let blocked = |checks: &[(&str, &'static str)]| {
            let checks: Vec<(String, &'static str)> =
                checks.iter().map(|(n, s)| ((*n).to_owned(), *s)).collect();
            blocks(&checks, None, None)
        };
        assert_eq!(
            blocked(&[("build", "stopped"), ("lint", "passing")]).as_deref(),
            Some("its checks were stopped (build): run them again with forge rerun")
        );
        // A stop is not a failure, nor a check that runs.
        assert_eq!(
            blocked(&[("build", "stopped"), ("lint", "pending")]).as_deref(),
            Some(
                "its checks were stopped (build): run them again with forge rerun, \
                 its checks are still running (lint)"
            )
        );
    }

    #[test]
    fn a_pull_request_s_state_says_draft_merged_and_closed() {
        let state = |value: Value| Pull::of(&value).unwrap().state;
        assert_eq!(state(json!({"number": 1, "state": "OPEN"})), "open");
        assert_eq!(
            state(json!({"number": 1, "state": "OPEN", "isDraft": true})),
            "draft"
        );
        assert_eq!(state(json!({"number": 1, "state": "MERGED"})), "merged");
        assert_eq!(state(json!({"number": 1, "state": "CLOSED"})), "closed");
    }

    #[test]
    fn a_text_with_the_old_mark_is_read_back_without_it_as_an_agent_s() {
        for posted in [
            "Rebased\n\n<!-- flottille -->",
            "Rebased\n\n— posted by a Flottille agent",
            "Rebased\n\n<!-- flottille -->\n",
        ] {
            assert_eq!(unmarked(posted), ("Rebased", true), "{posted:?}");
        }
        assert_eq!(unmarked("<!-- flottille -->"), ("", true));
        assert_eq!(unmarked("Thanks"), ("Thanks", false));
        // Only the end counts: a mark quoted in the middle of a person's text is theirs.
        let quoted = "Do not add <!-- flottille --> to it";
        assert_eq!(unmarked(quoted), (quoted, false));
    }
}
