//! Bitbucket, through the user's own `bkt` (<https://github.com/avivsinai/bitbucket-cli>):
//! Cloud and Data Center, read and written the way GitHub is through `gh` (`docs/forges.md`).
//! Spawned without a shell, with the user's own sign-in: Flottille never reads, keeps nor prints
//! a token, never runs `bkt auth`, and of the user's sign-in it reads the names and hosts of
//! `bkt`'s contexts, which hold no secret.
//!
//! What `bkt` prints is taken from its source at the release `docs/forges.md` pins, and from
//! Atlassian's REST documentation for what `bkt api` passes through.

use std::sync::Arc;
use std::time::Duration;

use flottille_core::approval;
use serde_json::{Value, json};

use super::ending::{Ending, Rerun};
use super::markdown::for_bitbucket;
use super::merged::Merged;
use super::stacked::{OpenPull, OpenPulls};
use super::{
    Branch, Comment, Deletion, Forge, ForgeCall, Gh, MERGE_METHODS, Pull, Reviewer, Seen, after,
    blocks, commit_hash, gh_time, masked, method_refused, run, run_within,
};
use crate::cut_writes::{self, Back, Before, Candidate, Unwritten, same_list, same_text, settled};
use crate::daemon::Daemon;
use crate::done::people::Who;
use crate::done::{Memo, at_once, one};
use crate::mcp::Outcome;

/// The size of every page asked of Bitbucket: its pull request list takes 50 at most (`bkt` v0.37.0
/// passes `--limit` as `pagelen`, and Cloud answers `400 Bad Request: Invalid pagelen` above it),
/// while Atlassian's REST documentation gives 100 as the global maximum, says "some APIs" differ
/// and names none for the comments and the diffstat
/// (<https://developer.atlassian.com/cloud/bitbucket/rest/intro/#pagination>): 50 is the size no
/// endpoint refuses.
pub(super) const PAGE: usize = 50;
/// How many pull requests one list asks for: the newest ones. `bkt` follows `next` only up to its
/// `--limit`, which is the page size, so one page is all it can read.
const LISTED: usize = PAGE;
/// How many comments (Data Center: activities) one read follows the pages up to.
const COMMENTS: usize = 100;
/// How many changed files one read of a Cloud pull request's conflicts follows the pages up to.
const DIFFSTAT: usize = 500;

/// `bkt <args>`: whether it succeeded, its output and its errors.
async fn bkt(args: &[&str]) -> Result<(bool, String, String), Gh> {
    run("bkt", BKT_SET, BKT_REMOVE, args).await
}

/// What `bkt` is run with: no colour in what it prints.
const BKT_SET: &[(&str, &str)] = &[("NO_COLOR", "1")];
/// What `bkt` is run without: it would print its requests, headers included.
const BKT_REMOVE: &[&str] = &["BKT_HTTP_DEBUG"];

/// What `bkt pr merge` came to.
enum Merging {
    Merged,
    /// The server took it and merges in the background, as a newer `bkt` says it.
    Queued,
    /// It answered an error: what it said, masked.
    Refused(String),
    /// It was cut before it answered, which says nothing of what the server did: how.
    Slow(String),
    /// It could not run.
    Failed(String),
}

/// `bkt pr merge`, with a call that outlasts the time of the forge's calls told from one the
/// server refused.
async fn merging(args: &[&str]) -> Merging {
    match run_within("bkt", gh_time(), BKT_SET, BKT_REMOVE, args).await {
        Ok(Some((true, stdout, _))) if stdout.trim_start().starts_with("Merge queued") => {
            Merging::Queued
        }
        Ok(Some((true, ..))) => Merging::Merged,
        Ok(Some((false, stdout, stderr))) => {
            // The whole message, as the server's reason may take several lines, and what it says
            // on its output when it says nothing on its errors.
            let said = if stderr.trim().is_empty() {
                &stdout
            } else {
                &stderr
            };
            let said = masked(said.trim())
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            Merging::Refused(said.chars().take(MERGE_SAID).collect())
        }
        Ok(None) => Merging::Slow(format!(
            "the merge did not answer within {} s",
            gh_time().as_secs()
        )),
        Err(Gh::Cut(why)) => Merging::Slow(format!("the merge was cut off ({why})")),
        Err(Gh::Missing) => Merging::Failed(missing()),
        Err(Gh::Failed(why)) => Merging::Failed(format!("bkt pr merge: {why}")),
    }
}

/// How much of what a refused `bkt pr merge` said is kept.
const MERGE_SAID: usize = 600;

/// Whether the error of `bkt pr merge` leaves a merge that may go on: Bitbucket Cloud merges in the
/// background (`202 Accepted`), and `bkt` could not read the task it answered, or follow it to its
/// end. A task that ended failed is a refusal, as any other error is.
fn goes_on(said: &str) -> bool {
    [
        "mergeTaskStatus",
        "polling merge task",
        "may still be running",
        "completion is unknown",
    ]
    .iter()
    .any(|sign| said.contains(sign))
}

/// A merge that goes on is read back this often (seconds), this many times: 5 minutes, what `bkt`
/// itself gives a merge task.
const MERGE_WAIT: u64 = 5;
const MERGE_READS: u32 = 60;

/// The wait before a read of a merge that goes on; tests shorten it.
fn merge_wait() -> Duration {
    std::env::var("FLOTTILLE_MERGE_WAIT_MS")
        .ok()
        .and_then(|ms| ms.parse().ok())
        .map_or(Duration::from_secs(MERGE_WAIT), Duration::from_millis)
}

/// How long a merge that goes on is followed, as it is said.
fn merge_bound() -> String {
    format!("{} min", MERGE_WAIT * u64::from(MERGE_READS) / 60)
}

/// Reads the page of the pull request until its merge ended or the bound is over: how it ended,
/// and whether it merged. A read that fails is tried again at the next one.
async fn merge_end(forge: &Forge, number: u64) -> (bool, String) {
    let mut last = Err("it was not read".to_owned());
    for _ in 0..MERGE_READS {
        tokio::time::sleep(merge_wait()).await;
        last = page_now(forge, number).await.map(|(state, _)| state);
        match last {
            Ok("merged") => return (true, "was merged".into()),
            Ok("open") | Err(_) => {}
            Ok(state) => return (false, format!("was not merged: it is {state}")),
        }
    }
    let bound = merge_bound();
    let ended = match last {
        Ok(state) => format!(
            "is still {state} {bound} after its merge was asked: it was not merged, and Flottille \
             follows it no more; read it with forge show before you ask for the merge again"
        ),
        Err(why) => format!(
            "could not be read back {bound} after its merge was asked ({why}): whether it merged \
             is not known, and Flottille follows it no more; read it with forge show"
        ),
    };
    (false, ended)
}

/// `bkt <args>`'s output, or a sentence saying why there is none, masked.
pub(super) async fn text(args: &[&str]) -> Result<String, String> {
    write_text(args).await.map_err(Unwritten::of_a_read)
}

/// `text` for a call that writes: one that was cut is told from one Bitbucket refused.
pub(super) async fn write_text(args: &[&str]) -> Result<String, Unwritten> {
    let shown = format!("bkt {}", args[..2].join(" "));
    let said = cut_writes::answered(&shown, bkt(args).await, &missing())?;
    Ok(masked(&said))
}

/// `write_text`'s answer as JSON. One that is none says as little of what was done as no answer.
pub(super) async fn write_json(args: &[&str]) -> Result<Value, Unwritten> {
    let shown = args[..2].join(" ");
    serde_json::from_str(&write_text(args).await?)
        .map_err(|error| Unwritten::Cut(format!("bkt {shown} answered what is not JSON: {error}")))
}

/// `bkt <args>`'s JSON.
pub(super) async fn json(args: &[&str]) -> Result<Value, String> {
    let shown = args[..2].join(" ");
    serde_json::from_str(&text(args).await?)
        .map_err(|error| format!("bkt {shown} answered what is not JSON: {error}"))
}

fn missing() -> String {
    "Flottille cannot find bkt, Bitbucket's command line: install it \
     (https://github.com/avivsinai/bitbucket-cli) and sign in with `bkt auth login <url>` to see \
     the pull requests; the rest of Flottille works without it"
        .into()
}

/// A context of `bkt`: a name for a host and defaults, which a command takes with `--context`.
struct Context {
    name: String,
    /// The host's key: its name, with the port when it has one.
    host: String,
    active: bool,
}

/// The contexts `bkt` has, listed once per read.
#[derive(Default)]
pub(super) struct Contexts(Option<Result<Vec<Context>, String>>);

impl Contexts {
    /// The context to give `bkt` for the forge's host (`--context`): the active one when it is on
    /// that host, else the first. `bkt` takes its host from a context alone, and the daemon never
    /// depends on which one the user left active. A sentence saying what to do when `bkt` is
    /// missing or has none.
    pub(super) async fn of(&mut self, forge: &Forge) -> Result<String, String> {
        if self.0.is_none() {
            self.0 = Some(list().await.map_err(|error| match error == missing() {
                true => error,
                false => super::unchecked("bkt", &error, false),
            }));
        }
        let all = self.0.as_ref().unwrap().as_ref().map_err(Clone::clone)?;
        let Forge::Bitbucket { host, .. } = forge else {
            return Err("not a Bitbucket repository".into());
        };
        let on_host = |context: &&Context| on_host(context, host);
        let found = all
            .iter()
            .filter(on_host)
            .find(|context| context.active)
            .or_else(|| all.iter().find(on_host));
        // A failure through it is Atlassian's to say only on Cloud (`incidents`).
        if let Some(context) = found {
            crate::incidents::bitbucket_context(&context.name, host);
        }
        found.map(|context| context.name.clone()).ok_or_else(|| {
            format!(
                "bkt has no context for {host}: sign in with `bkt auth login https://{host}`, \
                 then give it a context with `bkt context create <name> --host {host}`; the rest \
                 of Flottille works without it"
            )
        })
    }
}

/// Whether the context is on `host`: Cloud's contexts name `api.bitbucket.org`.
fn on_host(context: &Context, host: &str) -> bool {
    let named = hostname(&context.host);
    named == host || (host == "bitbucket.org" && named == "api.bitbucket.org")
}

/// Whether `bkt` has a context for `host`, which is what signed in means for it; the sentence of
/// why it could not be said when `bkt` could not list them.
pub(crate) async fn has_context(host: &str) -> Result<bool, String> {
    Ok(list().await?.iter().any(|context| on_host(context, host)))
}

/// Whether `bkt context list --json`'s answer names a context on `host` (`sign_in`).
pub(crate) fn lists_host(listed: &Value, host: &str) -> bool {
    listed["contexts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|context| context["host"].as_str())
        .any(|named| {
            on_host(
                &Context {
                    name: String::new(),
                    host: named.to_owned(),
                    active: false,
                },
                host,
            )
        })
}

/// A host key without its port, lowercase.
fn hostname(key: &str) -> String {
    key.split(':').next().unwrap_or(key).to_ascii_lowercase()
}

/// `bkt context list --json`: names, hosts and defaults, no secret.
async fn list() -> Result<Vec<Context>, String> {
    // A failure of the listing says nothing of who is signed in: never advice to sign in.
    let listed = json(&["context", "list", "--json"]).await?;
    Ok(listed["contexts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|context| {
            Some(Context {
                name: context["name"].as_str()?.to_owned(),
                host: context["host"].as_str()?.to_owned(),
                active: context["active"] == true,
            })
        })
        .collect())
}

/// `--workspace <w>` for Cloud, `--project <key>` for Data Center, then `--repo`.
fn place(forge: &Forge) -> [&str; 4] {
    match forge {
        Forge::Bitbucket {
            host, owner, name, ..
        } => [
            if host == "bitbucket.org" {
                "--workspace"
            } else {
                "--project"
            },
            owner,
            "--repo",
            name,
        ],
        Forge::GitHub { .. } => unreachable!("a Bitbucket repository"),
    }
}

pub(super) fn cloud(forge: &Forge) -> bool {
    matches!(forge, Forge::Bitbucket { host, .. } if host == "bitbucket.org")
}

/// The seconds the newest finished pipelines of a Cloud repository took, newest first: from the
/// moment each was created to the moment it completed, among the 50 `bkt pipeline list` gives. A
/// stopped pipeline, one still running and one with no end measure nothing.
pub(super) async fn pipelines(forge: &Forge, context: &str) -> Result<Vec<u64>, String> {
    let limit = LISTED.to_string();
    let listed = json(&command(
        forge,
        context,
        &["pipeline", "list"],
        &["--limit", &limit, "--json"],
    ))
    .await?;
    Ok(listed["pipelines"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| {
            matches!(
                p["state"]["result"]["name"].as_str(),
                Some("SUCCESSFUL" | "FAILED" | "ERROR")
            )
        })
        .filter_map(|p| super::ci::between(&p["created_on"], &p["completed_on"]))
        .collect())
}

/// `head`, then the context and the repository's flags, then `tail`.
pub(super) fn command<'a>(
    forge: &'a Forge,
    context: &'a str,
    head: &[&'a str],
    tail: &[&'a str],
) -> Vec<&'a str> {
    let mut args = head.to_vec();
    args.extend(["--context", context]);
    args.extend(place(forge));
    args.extend(tail);
    args
}

/// A pull request of `bkt pr list --json`, in Cloud's shape (`source`, `destination`) or Data
/// Center's (`fromRef`, `toRef`).
struct Listed {
    id: u64,
    title: String,
    state: &'static str,
    branch: String,
    /// The commit the source branch was at (Cloud `source.commit.hash`, Data Center
    /// `fromRef.latestCommit`), when `bkt` says one as a hash.
    head_commit: Option<String>,
    /// The commit its merge made (Cloud `merge_commit.hash`, Data Center
    /// `properties.mergeCommit.id`), once merged, when `bkt` says one as a hash.
    merge_commit: Option<String>,
    base: String,
    url: String,
    /// What its author wrote of it.
    description: String,
    /// From the repository itself, not from a fork of it.
    own: bool,
    /// When Cloud says the pull request last changed (a push does), in milliseconds.
    updated: Option<u64>,
    /// Data Center says its reviewers in the list; Cloud does not.
    reviewers: Vec<Reviewer>,
    author: Option<String>,
    /// When it was merged, in milliseconds: Data Center's list says it, Cloud's does not.
    merged_at: Option<u64>,
    /// When it was opened, in milliseconds, when `bkt` says it.
    created: Option<u64>,
}

fn listed(forge: &Forge, pull: &Value) -> Option<Listed> {
    let text = |value: &Value| masked(value.as_str().unwrap_or_default());
    let state = match pull["state"].as_str() {
        Some("MERGED") => "merged",
        Some("DECLINED" | "SUPERSEDED") => "closed",
        _ => "open",
    };
    let id = pull["id"].as_u64()?;
    let title = text(&pull["title"]);
    if cloud(forge) {
        let (from, to) = (
            pull["source"]["repository"]["full_name"].as_str(),
            pull["destination"]["repository"]["full_name"].as_str(),
        );
        return Some(Listed {
            id,
            title,
            state,
            branch: text(&pull["source"]["branch"]["name"]),
            head_commit: commit_hash(&pull["source"]["commit"]["hash"]),
            merge_commit: commit_hash(&pull["merge_commit"]["hash"]),
            base: text(&pull["destination"]["branch"]["name"]),
            url: text(&pull["links"]["html"]["href"]),
            description: text(&pull["description"]),
            own: matches!((from, to), (Some(from), Some(to))
                if !from.is_empty() && from.eq_ignore_ascii_case(to)),
            updated: pull["updated_on"]
                .as_str()
                .and_then(crate::session_read::form),
            reviewers: Vec::new(),
            author: said_person(&pull["author"], &["display_name", "nickname"]),
            merged_at: None,
            created: pull["created_on"]
                .as_str()
                .and_then(crate::session_read::form),
        });
    }
    let repository = |side: &Value| {
        (
            side["repository"]["slug"]
                .as_str()
                .unwrap_or_default()
                .to_ascii_lowercase(),
            side["repository"]["project"]["key"]
                .as_str()
                .unwrap_or_default()
                .to_ascii_lowercase(),
        )
    };
    let (from, to) = (repository(&pull["fromRef"]), repository(&pull["toRef"]));
    Some(Listed {
        id,
        title,
        state,
        branch: text(&pull["fromRef"]["displayId"]),
        head_commit: commit_hash(&pull["fromRef"]["latestCommit"]),
        merge_commit: commit_hash(&pull["properties"]["mergeCommit"]["id"]),
        base: text(&pull["toRef"]["displayId"]),
        url: text(&pull["links"]["self"][0]["href"]),
        description: text(&pull["description"]),
        own: !from.0.is_empty() && from == to,
        updated: None,
        reviewers: pull["participants"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| p["role"] == "REVIEWER")
            .map(|p| {
                let state = match p["status"].as_str() {
                    Some("NEEDS_WORK") => "changes requested",
                    Some("APPROVED") => "approved",
                    _ if p["approved"] == true => "approved",
                    _ => "pending",
                };
                (
                    person(&p["user"], &["displayName", "name"]),
                    state,
                    handle_of(&p["user"], &["name"]),
                )
            })
            .collect(),
        author: said_person(&pull["author"]["user"], &["displayName", "name"]),
        merged_at: pull["closedDate"].as_u64().filter(|_| state == "merged"),
        created: pull["createdDate"].as_u64(),
    })
}

/// `person`, none when Bitbucket names no one.
fn said_person(user: &Value, keys: &[&str]) -> Option<String> {
    user.is_object().then(|| person(user, keys))
}

/// What a person is named by besides their display name, masked: the first of `keys` that says
/// one, else empty.
fn handle_of(user: &Value, keys: &[&str]) -> String {
    keys.iter()
        .find_map(|key| user[*key].as_str().filter(|name| !name.is_empty()))
        .map_or_else(String::new, masked)
}

/// `handle_of` as a comment keeps it.
fn handle_in(user: &Value, keys: &[&str]) -> Option<String> {
    Some(handle_of(user, keys)).filter(|handle| !handle.is_empty())
}

/// A person's name, masked: the first of `keys` that says one.
fn person(user: &Value, keys: &[&str]) -> String {
    keys.iter()
        .find_map(|key| user[*key].as_str().filter(|name| !name.is_empty()))
        .map_or_else(|| "someone".to_owned(), masked)
}

/// The values of a Cloud collection read through `bkt api`, `PAGE` at a time: the following pages
/// are asked by the `next` link the server gives, up to `total` values. Whether the collection
/// goes on past what was read.
async fn cloud_values(
    context: &str,
    path: &str,
    total: usize,
) -> Result<(Vec<Value>, bool), String> {
    cloud_values_with(context, path, total, &[]).await
}

/// `cloud_values` with more query parameters on the first page, each given as `--param`: the path
/// never holds a `?`, `bkt api` is not known to merge a param into one.
pub(super) async fn cloud_values_with(
    context: &str,
    path: &str,
    total: usize,
    params: &[&str],
) -> Result<(Vec<Value>, bool), String> {
    let size = format!("pagelen={PAGE}");
    let mut args = vec!["api", path, "--context", context, "--param", &size];
    for param in params {
        args.extend(["--param", param]);
    }
    let mut page = json(&args).await?;
    let mut values = Vec::new();
    loop {
        values.extend(page["values"].as_array().into_iter().flatten().cloned());
        let Some(next) = page["next"].as_str() else {
            return Ok((values, false));
        };
        if values.len() >= total {
            values.truncate(total);
            return Ok((values, true));
        }
        // The link is followed on the API's own host only: `bkt api` sends the sign-in to any
        // address it is given.
        let Some(rest) = next.strip_prefix("https://api.bitbucket.org/") else {
            return Ok((values, true));
        };
        page = json(&["api", &format!("/{rest}"), "--context", context]).await?;
    }
}

/// The activities of a Data Center pull request, `PAGE` at a time up to `total`, from where each
/// page says the next starts; `params` are more query parameters, each `key=value`.
pub(super) async fn dc_values(
    context: &str,
    path: &str,
    total: usize,
    params: &[&str],
) -> Result<Vec<Value>, String> {
    dc_values_cut(context, path, total, params)
        .await
        .map(|(values, _)| values)
}

/// `dc_values`, and whether the collection holds more than the `total` that was read.
pub(super) async fn dc_values_cut(
    context: &str,
    path: &str,
    total: usize,
    params: &[&str],
) -> Result<(Vec<Value>, bool), String> {
    let size = format!("limit={PAGE}");
    let mut values = Vec::new();
    let mut start = 0;
    let mut cut = false;
    loop {
        let from = format!("start={start}");
        let mut args = vec!["api", path, "--context", context, "--param", &size];
        for param in params {
            args.extend(["--param", param]);
        }
        if start > 0 {
            args.extend(["--param", &from]);
        }
        let page = json(&args).await?;
        let read = page["values"].as_array().map_or(0, |values| values.len());
        values.extend(page["values"].as_array().into_iter().flatten().cloned());
        match page["nextPageStart"].as_u64() {
            Some(next) if page["isLastPage"] != true && read > 0 => {
                if values.len() >= total {
                    cut = true;
                    break;
                }
                start = next as usize
            }
            _ => break,
        }
    }
    cut |= values.len() > total;
    values.truncate(total);
    Ok((values, cut))
}

/// The pull requests in `state` (`all`, `OPEN`…), the newest `LISTED`.
async fn pulls(forge: &Forge, context: &str, state: &str) -> Result<Vec<Listed>, String> {
    let limit = LISTED.to_string();
    let args = command(
        forge,
        context,
        &["pr", "list"],
        &["--state", state, "--limit", &limit, "--json"],
    );
    let said = json(&args).await?;
    Ok(said["pull_requests"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|pull| listed(forge, pull))
        .collect())
}

/// `forge list` of a Bitbucket repository: its newest pull requests in `state`, of `branch` when
/// given, and whether the repository may hold older ones `bkt` did not list. `bkt` filters by
/// state and not by branch, so the branch is picked from them; it has no draft and no state for
/// `closed` and `merged` together.
pub(super) async fn pulls_in(
    forge: &Forge,
    context: &str,
    state: &str,
    branch: Option<&str>,
) -> Result<(Vec<super::Listed>, bool), String> {
    let asked = match state {
        "open" => "OPEN",
        "merged" => "MERGED",
        "closed" => "DECLINED",
        _ => "all",
    };
    let all = pulls(forge, context, asked).await?;
    let cut = all.len() >= LISTED;
    let listed = all
        .into_iter()
        .filter(|pull| branch.is_none_or(|branch| pull.branch == branch))
        .map(|pull| super::Listed {
            number: pull.id,
            title: pull.title,
            state: pull.state,
            branch: pull.branch,
            base: pull.base,
            url: pull.url,
            author: pull.author,
            merged_at: pull.merged_at,
            merged_by: None,
        })
        .collect();
    Ok((listed, cut))
}

/// The pull request of `branch`, the newest when there are several; none when there is none.
/// `bkt` filters by state and not by branch, so the newest are listed and the branch is picked
/// from them.
pub(super) async fn pull_of(
    forge: &Forge,
    context: &str,
    branch: &str,
) -> Result<Option<Pull>, String> {
    let found = pulls(forge, context, "all")
        .await?
        .into_iter()
        .filter(|pull| pull.branch == branch)
        .max_by_key(|pull| pull.id);
    match found {
        Some(found) => detailed(forge, context, found).await.map(Some),
        None => Ok(None),
    }
}

/// The pull request numbered `number`, among the newest; none when they do not hold it, and an
/// error when they may not, since `bkt` lists no more of them.
pub(super) async fn pull_numbered(
    forge: &Forge,
    context: &str,
    number: u64,
) -> Result<Option<Pull>, String> {
    let all = pulls(forge, context, "all").await?;
    let cut = all.len() >= LISTED;
    match all.into_iter().find(|pull| pull.id == number) {
        Some(found) => detailed(forge, context, found).await.map(Some),
        None if cut => Err(format!(
            "the pull request #{number} is not among the newest {LISTED} of {}, the most `bkt` lists: it may be older",
            forge.slug()
        )),
        None => Ok(None),
    }
}

/// A listed pull request with its checks, reviewers and comments.
async fn detailed(forge: &Forge, context: &str, found: Listed) -> Result<Pull, String> {
    detailed_with(forge, context, found)
        .await
        .map(|(pull, _)| pull)
}

/// `detailed`, with the commit statuses its checks are of.
async fn detailed_with(
    forge: &Forge,
    context: &str,
    found: Listed,
) -> Result<(Pull, Vec<Value>), String> {
    let id = found.id.to_string();
    // The statuses, the conflicts and what people said do not depend on one another: read
    // together, a failure is still the first of the statuses, the page and the comments, as when
    // they were read one after the other.
    let people = async {
        if cloud(forge) {
            let base = cloud_page(forge, &id);
            let comments_path = format!("{base}/comments");
            let page_args = ["api", &base, "--context", context];
            let (page, comments) = futures::join!(
                json(&page_args),
                cloud_values(context, &comments_path, COMMENTS)
            );
            let page = page?;
            let (values, cut) = comments?;
            let closing = cloud_closing(found.state, &page);
            let comments = named_mentions(context, cloud_comments(&values)).await;
            let threads = super::threads::cloud(&values, &comments);
            Ok::<_, String>((cloud_reviewers(&page), comments, closing, (threads, cut)))
        } else {
            let Forge::Bitbucket { owner, name, .. } = forge else {
                unreachable!()
            };
            let (activities, cut) = dc_values_cut(
                context,
                &format!(
                    "/rest/api/1.0/projects/{owner}/repos/{name}/pull-requests/{id}/activities"
                ),
                COMMENTS,
                &[],
            )
            .await?;
            let closing = dc_closing(found.state, &activities);
            let comments = dc_comments(&activities);
            let threads = super::threads::data_center(&activities, &comments);
            Ok((found.reviewers.clone(), comments, closing, (threads, cut)))
        }
    };
    let (statuses, mergeable, people) = futures::join!(
        statuses_of(forge, context, &id),
        mergeable(forge, context, &id),
        people
    );
    let statuses = statuses?;
    let checks: Vec<_> = statuses.iter().map(check_of).collect();
    let not_started = match (&found.head_commit, found.updated) {
        (Some(head), Some(updated)) if checks.is_empty() => {
            not_started(forge, context, head, updated).await
        }
        _ => None,
    };
    let (reviewers, comments, closing, threads) = people?;
    let jobs = checks_of_statuses(&statuses)
        .iter()
        .filter(|check| matches!(check.state.as_str(), "failing" | "stopped"))
        .map(super::Job::of)
        .collect();
    let pull = Pull {
        number: found.id,
        title: found.title,
        state: found.state,
        head: found.branch,
        head_commit: found.head_commit,
        merge_commit: found.merge_commit,
        base: found.base,
        cross: !found.own,
        url: found.url,
        description: found.description,
        mergeable,
        review: decision(&reviewers),
        checks,
        not_started,
        comments,
        reviews: Vec::new(),
        reviewers,
        jobs,
        ci: None,
        closing,
        ended: None,
        threads: Some(Ok(threads)),
    };
    Ok((pull, statuses))
}

/// The states Bitbucket Cloud lists a pull request in: all of them, since it lists the open ones
/// alone unless asked (Atlassian's REST documentation, "List pull requests": the `state`
/// parameter is repeated for several).
const CLOUD_STATES: [&str; 4] = [
    "state=OPEN",
    "state=MERGED",
    "state=DECLINED",
    "state=SUPERSEDED",
];
/// The most pull requests one round of the items lists of a repository.
const ALL: usize = 1000;

/// A listed pull request as an item, its cheap fields alone.
fn cheap(forge: &Forge, path: &str, found: Listed) -> crate::items::Fetched {
    let merged_at = found.merged_at;
    let pull = Pull {
        number: found.id,
        title: found.title,
        state: found.state,
        head: found.branch,
        head_commit: found.head_commit,
        merge_commit: found.merge_commit,
        base: found.base,
        cross: !found.own,
        url: found.url,
        description: found.description,
        mergeable: None,
        review: None,
        checks: Vec::new(),
        not_started: None,
        comments: Vec::new(),
        reviews: Vec::new(),
        reviewers: found.reviewers,
        jobs: Vec::new(),
        ci: None,
        closing: None,
        ended: None,
        threads: None,
    };
    let mut fetched = super::fetched_pull(path, "bitbucket", &pull, false);
    if !cloud(forge) {
        // Data Center says its reviewers in the list: their verdicts are its review.
        fetched.item.details["review"] = serde_json::json!(decision(&pull.reviewers));
    }
    if let Some(at) = merged_at {
        fetched.item.details["merged_at"] = json!(crate::session_read::shown_date(at));
    }
    fetched
}

/// A time Bitbucket says, an RFC 3339 text (Cloud) or milliseconds (Data Center), as a text.
fn time_of(value: &Value) -> Option<String> {
    match value {
        Value::String(at) => Some(masked(at)),
        Value::Number(at) => Some(at.to_string()),
        _ => None,
    }
}

/// The pull requests of the repository the items list (`docs/items.md`), their cheap fields
/// alone. Cloud is asked through `bkt api` with Bitbucket's own filter, `q=updated_on>="<since>"`,
/// newest change first, the filter and the order given as `--param` (never in the path: `bkt
/// api` is not known to merge them). Data Center has no such filter: every open pull request is
/// listed, page after page, and one stored open that left the list is read by itself, to say
/// whether it was merged or declined.
pub(super) async fn list_pulls(
    forge: &Forge,
    context: &str,
    path: &str,
    since: Option<&str>,
    stored: &[flottille_core::item::Item],
) -> Result<crate::items::Listing, String> {
    let Forge::Bitbucket { owner, name, .. } = forge else {
        unreachable!("a Bitbucket repository")
    };
    let mut items = Vec::new();
    if cloud(forge) {
        let filter = since.map(|since| format!("q=updated_on>=\"{since}\""));
        let mut params = vec!["sort=-updated_on"];
        params.extend(CLOUD_STATES);
        if let Some(filter) = &filter {
            params.push(filter);
        }
        let (values, more) = cloud_values_with(
            context,
            &format!("/repositories/{owner}/{name}/pullrequests"),
            ALL,
            &params,
        )
        .await?;
        for value in values {
            let Some(found) = listed(forge, &value) else {
                continue;
            };
            let mut fetched = cheap(forge, path, found);
            fetched.item.author = value["author"]["display_name"].as_str().map(masked);
            // Cloud's list says who merged it and never when: its date is read with a period.
            if fetched.item.state == "merged"
                && let Some(by) = said_person(&value["closed_by"], &["display_name", "nickname"])
            {
                fetched.item.details["merged_by"] = json!(by);
            }
            fetched.item.updated_at = value["updated_on"].as_str().map(masked);
            fetched.created_at = value["created_on"]
                .as_str()
                .and_then(crate::session_read::form);
            items.push(fetched);
        }
        return Ok(crate::items::Listing {
            items,
            note: more
                .then(|| format!("only the {ALL} most recently changed pull requests are listed")),
            details: true,
            log: Vec::new(),
        });
    }
    let base = format!("/rest/api/1.0/projects/{owner}/repos/{name}/pull-requests");
    // The open ones: the endpoint's default state.
    let values = dc_values(context, &base, ALL, &[]).await?;
    let mut notes =
        vec!["mine is not known on Bitbucket Data Center: bkt says no user there".to_owned()];
    if values.len() >= ALL {
        notes.push(format!("only {ALL} open pull requests are listed"));
    }
    let dc_item = |value: &Value| {
        let found = listed(forge, value)?;
        let mut fetched = cheap(forge, path, found);
        fetched.item.author = Some(person(&value["author"]["user"], &["displayName", "name"]));
        fetched.item.updated_at = time_of(&value["updatedDate"]);
        fetched.item.details["version"] = value["version"].clone();
        fetched.created_at = value["createdDate"].as_u64();
        Some(fetched)
    };
    items.extend(values.iter().filter_map(dc_item));
    let left: Vec<&flottille_core::item::Item> = stored
        .iter()
        .filter(|item| {
            matches!(item.state.as_str(), "open" | "draft")
                && !items.iter().any(|listed| listed.item.key == item.key)
        })
        .collect();
    for gone in left {
        let fetched =
            match json(&["api", &format!("{base}/{}", gone.key), "--context", context]).await {
                Ok(value) => dc_item(&value),
                Err(error) if super::not_found(&error) => {
                    Some(crate::items::Fetched::removed(gone.clone()))
                }
                Err(error) => return Err(error),
            };
        items.extend(fetched);
    }
    Ok(crate::items::Listing {
        items,
        note: Some(notes.join("; ")),
        details: true,
        log: Vec::new(),
    })
}

/// What a listed pull request is, as `detailed` takes it, from what the items keep of it.
fn listed_of(item: &flottille_core::item::Item) -> Option<Listed> {
    let text = |key: &str| item.details[key].as_str().unwrap_or_default().to_owned();
    let state = match item.state.as_str() {
        "merged" => "merged",
        "closed" => "closed",
        _ => "open",
    };
    let verdict = |state: &str| match state {
        "approved" => "approved",
        "changes requested" => "changes requested",
        _ => "pending",
    };
    Some(Listed {
        id: item.key.parse().ok()?,
        title: item.title.clone(),
        state,
        branch: text("head"),
        head_commit: item.details["head_commit"].as_str().map(str::to_owned),
        merge_commit: item.details["merge_commit"].as_str().map(str::to_owned),
        base: text("base"),
        url: item.url.clone().unwrap_or_default(),
        description: text("description"),
        own: item.details["cross"] != true,
        updated: item
            .updated_at
            .as_deref()
            .and_then(crate::session_read::form),
        reviewers: item.details["reviewers"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|r| {
                (
                    r["name"].as_str().unwrap_or_default().to_owned(),
                    verdict(r["state"].as_str().unwrap_or_default()),
                    r["handle"].as_str().unwrap_or_default().to_owned(),
                )
            })
            .collect(),
        author: item.author.clone(),
        merged_at: super::merged_at(item),
        created: None,
    })
}

/// Reads the checks, reviewers and comments of a listed pull request, as `forge show` reads
/// them; false when Bitbucket no longer has it. A part of it not found (its checks, its
/// comments) while the pull request itself is found leaves it not `detailed`: what is stored of
/// it is kept, and it is said.
pub(super) async fn detail(
    forge: &Forge,
    context: &str,
    fetched: &mut crate::items::Fetched,
) -> Result<bool, String> {
    let Some(found) = listed_of(&fetched.item) else {
        return Ok(true);
    };
    let id = found.id;
    let (pull, statuses) = match detailed_with(forge, context, found).await {
        Ok(read) => read,
        Err(error) if super::not_found(&error) => {
            let page = match cloud(forge) {
                true => cloud_page(forge, &id.to_string()),
                false => {
                    let Forge::Bitbucket { owner, name, .. } = forge else {
                        unreachable!()
                    };
                    format!("/rest/api/1.0/projects/{owner}/repos/{name}/pull-requests/{id}")
                }
            };
            return match json(&["api", &page, "--context", context]).await {
                Ok(_) => {
                    eprintln!(
                        "flottille daemon: items: a part of the pull request #{id} of {} was not \
                         found ({error}); what is kept of it stays",
                        forge.slug()
                    );
                    Ok(true)
                }
                Err(gone) if super::not_found(&gone) => Ok(false),
                Err(other) => Err(other),
            };
        }
        Err(error) => return Err(error),
    };
    // What the list says and the page read here does not.
    let listed: Vec<(&str, Value)> = ["version", "merged_at", "merged_by"]
        .into_iter()
        .map(|key| (key, fetched.item.details[key].take()))
        .collect();
    let read = super::fetched_pull(&fetched.item.repository, "bitbucket", &pull, true);
    fetched.item.details = read.item.details;
    for (key, value) in listed.into_iter().filter(|(_, value)| !value.is_null()) {
        fetched.item.details[key] = value;
    }
    fetched.item.checks = checks_of_statuses(&statuses);
    fetched.comments = read.comments;
    fetched.reviews = read.reviews;
    fetched.detailed = true;
    Ok(true)
}

/// The checks of the pull request `number` now.
pub(super) async fn checks_now(
    forge: &Forge,
    context: &str,
    number: u64,
) -> Result<Vec<flottille_core::item::Check>, String> {
    let statuses = statuses_of(forge, context, &number.to_string()).await?;
    Ok(checks_of_statuses(&statuses))
}

/// Commit statuses as the items keep them: when each was made, when it last changed once it
/// ended, and its link.
fn checks_of_statuses(statuses: &[Value]) -> Vec<flottille_core::item::Check> {
    let time = |status: &Value, keys: [&str; 2]| keys.iter().find_map(|key| time_of(&status[*key]));
    statuses
        .iter()
        .map(|status| {
            let (name, state) = check_of(status);
            flottille_core::item::Check {
                name,
                state: state.into(),
                started_at: time(status, ["created_on", "dateAdded"]),
                ended_at: match state {
                    "pending" => None,
                    _ => time(status, ["updated_on", "dateAdded"]),
                },
                link: status["url"]
                    .as_str()
                    .filter(|link| !link.is_empty())
                    .map(masked),
                outcome: matches!(state, "failing" | "stopped")
                    .then(|| status["state"].as_str().map(str::to_ascii_lowercase))
                    .flatten(),
            }
        })
        .collect()
}

/// The display name Bitbucket Cloud knows the signed-in user by (`/user`, assumed from
/// Atlassian's REST documentation).
pub(super) async fn me(context: &str) -> Option<String> {
    let user = json(&["api", "/user", "--context", context]).await.ok()?;
    user["display_name"].as_str().map(masked)
}

/// The checks of the pull request `id`: the commit statuses of its source commit.
async fn checks_of(
    forge: &Forge,
    context: &str,
    id: &str,
) -> Result<Vec<(String, &'static str)>, String> {
    let statuses = statuses_of(forge, context, id).await?;
    Ok(statuses.iter().map(check_of).collect())
}

/// The commit statuses of the pull request `id`, as `bkt pr checks --json` gives them, on Cloud
/// only the ones that count (`counted`).
async fn statuses_of(forge: &Forge, context: &str, id: &str) -> Result<Vec<Value>, String> {
    let said = json(&command(forge, context, &["pr", "checks", id], &["--json"])).await?;
    let statuses = match said.get("statuses") {
        // A commit with no status: `bkt` answers `null` (a nil Go slice), and no check ran.
        Some(Value::Null) => Vec::new(),
        Some(Value::Array(statuses)) => statuses.clone(),
        // Without its `statuses` (or in another shape), `bkt` said nothing about them.
        _ => {
            return Err(format!(
                "the checks of the pull request #{id} could not be read: `bkt pr checks --json` \
                 answered without `statuses`"
            ));
        }
    };
    let statuses = if statuses
        .iter()
        .any(|s| build_of(forge, s["url"].as_str()).is_some())
        && let Some(pipelines) = recent_pipelines(forge, context).await
    {
        counted(forge, statuses, &pipelines)
    } else {
        statuses
    };
    Ok(latest(forge, statuses))
}

/// Each check of the head once, its latest status (`super::latest`, by when it was made): another
/// CI that posts a status per run of the same check. A pipeline's step is a check of that build
/// alone: `counted` already keeps the latest build of each pipeline, and two pipelines that both
/// count (a branch's and a pull request's, two destinations) are two checks.
fn latest(forge: &Forge, statuses: Vec<Value>) -> Vec<Value> {
    let check = |status: &Value| {
        let build = build_of(forge, status["url"].as_str());
        // By its key, which Bitbucket keeps one status of: two jobs showing one name are two checks.
        let key = status["key"].as_str().or(status["name"].as_str());
        format!("{}\0{build:?}", key.unwrap_or("check"))
    };
    let made = |status: &Value| match &status["created_on"] {
        Value::String(at) => crate::session_read::form(at),
        _ => status["dateAdded"].as_u64(),
    };
    super::latest(statuses, check, made)
}

/// The newest 50 pipelines of a Cloud repository, as the API gives them; none on Data Center and
/// when they cannot be read, which leaves the statuses as `bkt` gave them.
async fn recent_pipelines(forge: &Forge, context: &str) -> Option<Vec<Value>> {
    if !cloud(forge) {
        return None;
    }
    let path = format!("{}/pipelines/", cloud_repository(forge));
    let (pipelines, _) = cloud_values_with(context, &path, PAGE, &["sort=-created_on"])
        .await
        .ok()?;
    Some(pipelines)
}

/// Which pipeline a build is of, so that a rerun is told from another pipeline: the pull request's
/// own (by its destination and the pattern it was selected by), or any other (a branch's push, a
/// tag, a custom one: by its target and its pattern). A pull request's pipeline has a destination
/// of its own: one branch can be the source of two pull requests.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct Pipeline {
    target: String,
    destination: String,
    pattern: String,
}

/// How a pipeline ended, in the word of a commit status, when it ended or stopped: its result when
/// `COMPLETED`, `STOPPED` while it is `IN_PROGRESS` in the stage `STOPPING`. None for one that
/// runs (a `PAUSED` or `HALTED` stage waits: it is not over) and for a result no status word says
/// (`EXPIRED`).
///
/// `HALTED` is resumable (Bitbucket's API: the `pipeline:write` scope can "resume halted
/// pipelines"; its pipeline `status` filter lists it beside `PAUSED`), so it stays pending and
/// blocks. `STOPPING` is assumed to end `STOPPED`: it is not in Bitbucket's published API schema,
/// which lists the stages `RUNNING` and `PAUSED` only.
fn ended_of(pipeline: &Value) -> Option<&'static str> {
    let state = &pipeline["state"];
    match (state["name"].as_str(), state["stage"]["name"].as_str()) {
        (Some("COMPLETED"), _) => match state["result"]["name"].as_str() {
            Some("SUCCESSFUL") => Some("SUCCESSFUL"),
            Some("FAILED") => Some("FAILED"),
            Some("ERROR") => Some("ERROR"),
            Some("STOPPED") => Some("STOPPED"),
            _ => None,
        },
        (Some("IN_PROGRESS"), Some("STOPPING")) => Some("STOPPED"),
        _ => None,
    }
}

fn pipeline_of(pipeline: &Value) -> Pipeline {
    let target = &pipeline["target"];
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let selector = &target["selector"];
    let kind = match target["type"].as_str() {
        Some("pipeline_pullrequest_target") => "pull request".to_owned(),
        // A run started by `bkt pipeline run --selector-type pull-requests`, which is how Flottille
        // runs a pull request's pipeline again: a branch run, without a destination.
        _ if selector["type"] == "pull-requests" => "pull request rerun".to_owned(),
        other => format!(
            "{} {} {} {}",
            other.unwrap_or_default(),
            text(&target["ref_type"]),
            text(&target["ref_name"]),
            text(&selector["type"])
        ),
    };
    Pipeline {
        target: kind,
        destination: text(&target["destination"]),
        pattern: text(&selector["pattern"]),
    }
}

/// The statuses that count on the pull request: every pipeline that ran on its head counts, a
/// branch's own as well (Bitbucket's own merge check counts every status of the source commit), but
/// only the latest build of each. A status that no pipeline of the list explains (another CI's, or a
/// build older than the 50 newest pipelines) is kept.
///
/// A rerun is a new build of the same pipeline with new statuses, and the earlier build's stay on
/// the commit: they are what made a fixed run still count as failed. A run that `forge` `rerun`
/// started again has no destination: it replaces the run of the one pull request pipeline of its
/// pattern, and with two (two destinations) it is not known which it ran for, so it replaces
/// none and the failed one still counts.
fn counted(forge: &Forge, statuses: Vec<Value>, pipelines: &[Value]) -> Vec<Value> {
    let known: Vec<Option<(u64, Pipeline, Option<&'static str>)>> = statuses
        .iter()
        .map(|status| {
            let build = build_of(forge, status["url"].as_str())?;
            let found = pipelines
                .iter()
                .find(|p| p["build_number"].as_u64() == Some(build))?;
            Some((build, pipeline_of(found), ended_of(found)))
        })
        .collect();
    let own = |pattern: &str| {
        let destinations: std::collections::HashSet<&str> = known
            .iter()
            .flatten()
            .filter(|(_, p, _)| p.target == "pull request" && p.pattern == pattern)
            .map(|(_, p, _)| p.destination.as_str())
            .collect();
        (destinations.len() == 1).then(|| destinations.into_iter().next().unwrap().to_owned())
    };
    let keyed: Vec<Option<(u64, Pipeline, Option<&'static str>)>> = known
        .iter()
        .map(|known| {
            let (build, mut pipeline, ended) = known.clone()?;
            if pipeline.target == "pull request rerun"
                && let Some(destination) = own(&pipeline.pattern)
            {
                pipeline.target = "pull request".to_owned();
                pipeline.destination = destination;
            }
            Some((build, pipeline, ended))
        })
        .collect();
    // A stop is not a verdict, but a failed step of a stopped build is: a build the user stopped,
    // none of whose statuses failed, does not take the place of the latest build of its pipeline
    // while another one, which ran to its end or still runs, has statuses on the head. A stopped
    // build counts as the latest when it is the only one, or when one of its steps failed.
    let failed: std::collections::HashSet<u64> = statuses
        .iter()
        .zip(&keyed)
        .filter(|(status, _)| check_of(status).1 == "failing")
        .filter_map(|(_, keyed)| keyed.as_ref().map(|(build, _, _)| *build))
        .collect();
    let mut latest: std::collections::HashMap<&Pipeline, u64> = Default::default();
    let mut stopped: std::collections::HashMap<&Pipeline, u64> = Default::default();
    for (build, pipeline, ended) in keyed.iter().flatten() {
        let map = if *ended == Some("STOPPED") && !failed.contains(build) {
            &mut stopped
        } else {
            &mut latest
        };
        let newest = map.entry(pipeline).or_default();
        *newest = (*newest).max(*build);
    }
    statuses
        .into_iter()
        .zip(&keyed)
        .filter_map(|(mut status, keyed)| {
            let Some((build, pipeline, ended)) = keyed else {
                return Some(status);
            };
            let counted = latest.get(pipeline).or(stopped.get(pipeline));
            if counted != Some(build) {
                return None;
            }
            // A status left at `INPROGRESS` by a build that ended or stopped: the pipeline's word
            // is the truth (Bitbucket does not always settle its steps' statuses).
            if let Some(word) = ended
                && check_of(&status).1 == "pending"
            {
                status["state"] = json!(word);
            }
            Some(status)
        })
        .collect()
}

/// How long after a pull request last changed its head may still be waiting for its pipeline: past
/// it, a head with no check is one nothing ran for.
const STARTING: u64 = 10 * 60 * 1000;

/// The short commit whose checks have not started yet: the head of a Cloud pull request that
/// changed a moment ago, in a repository that runs pipelines (one of its newest pipelines exists),
/// with no check yet. None when it is rather that none ran.
async fn not_started(forge: &Forge, context: &str, head: &str, updated: u64) -> Option<String> {
    if !cloud(forge) || flottille_core::store::now_ms().saturating_sub(updated) > STARTING {
        return None;
    }
    let pipelines = recent_pipelines(forge, context).await?;
    (!pipelines.is_empty()).then(|| head.chars().take(7).collect())
}

/// Whether the pull request `id` merges without conflict: on Cloud, no file of its diffstat is
/// `merge conflict` (a diffstat that goes on past the `DIFFSTAT` files read, and no conflict among
/// them, says nothing); on Data Center, its merge's page is not `conflicted`. None when it cannot
/// be read: the rest of the pull request is still shown.
async fn mergeable(forge: &Forge, context: &str, id: &str) -> Option<bool> {
    let Forge::Bitbucket { owner, name, .. } = forge else {
        unreachable!()
    };
    if cloud(forge) {
        let path = format!("{}/diffstat", cloud_page(forge, id));
        let (files, more) = cloud_values(context, &path, DIFFSTAT).await.ok()?;
        if files.iter().any(|file| file["status"] == "merge conflict") {
            return Some(false);
        }
        // More files may hold the conflict: without it, nothing is known.
        return (!more).then_some(true);
    }
    let path = format!("/rest/api/1.0/projects/{owner}/repos/{name}/pull-requests/{id}/merge");
    let page = json(&["api", &path, "--context", context]).await.ok()?;
    page["conflicted"].as_bool().map(|conflicted| !conflicted)
}

/// The strategy `bkt pr merge --strategy` takes for a method, by host: none when `bkt` has none
/// (a Cloud rebase: it knows `merge_commit`, `squash` and `fast_forward` only).
fn strategy(forge: &Forge, method: &str) -> Option<&'static str> {
    match (cloud(forge), method) {
        (_, "squash") => Some("squash"),
        (true, "merge") => Some("merge_commit"),
        (false, "merge") => Some("no-ff"),
        (false, "rebase") => Some("rebase-ff-only"),
        _ => None,
    }
}

/// The methods the repository allows its pull request `id` to be merged by: Cloud says them on
/// the pull request's destination branch, Data Center in the repository's pull request settings.
/// Then the strategies it allows that no method reaches (`ff`, `squash-ff-only`, `fast_forward`…),
/// as it names them. None when the repository does not say its strategies (the field is absent or
/// empty, and a shape that is assumed is not taken for "none allowed").
async fn allowed(
    forge: &Forge,
    context: &str,
    id: &str,
) -> Result<Option<(Vec<&'static str>, Vec<String>)>, String> {
    let Forge::Bitbucket { owner, name, .. } = forge else {
        unreachable!()
    };
    let strategies: Vec<String> = if cloud(forge) {
        let page = json(&["api", &cloud_page(forge, id), "--context", context]).await?;
        page["destination"]["branch"]["merge_strategies"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| s.as_str().map(str::to_owned))
            .collect()
    } else {
        let path = format!("/rest/api/1.0/projects/{owner}/repos/{name}/settings/pull-requests");
        let page = json(&["api", &path, "--context", context]).await?;
        page["mergeConfig"]["strategies"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|s| s["enabled"] == true)
            .filter_map(|s| s["id"].as_str().map(str::to_owned))
            .collect()
    };
    if strategies.is_empty() {
        return Ok(None);
    }
    let reached = |strategy: &String| {
        MERGE_METHODS
            .into_iter()
            .any(|method| self::strategy(forge, method) == Some(strategy.as_str()))
    };
    let others = strategies.iter().filter(|s| !reached(s)).cloned().collect();
    let methods = MERGE_METHODS
        .into_iter()
        .filter(|method| strategy(forge, method).is_some_and(|s| strategies.iter().any(|t| t == s)))
        .collect();
    Ok(Some((methods, others)))
}

/// The path of a Cloud repository, for `bkt api`.
pub(super) fn cloud_repository(forge: &Forge) -> String {
    let Forge::Bitbucket { owner, name, .. } = forge else {
        unreachable!()
    };
    format!("/repositories/{owner}/{name}")
}

/// The branch a pipeline of Bitbucket's API ran for: the branch's own (`ref_name`), or the source
/// branch of the pull request.
pub(super) fn pipeline_branch(pipeline: &Value) -> Option<&str> {
    let target = &pipeline["target"];
    match target["type"].as_str()? {
        "pipeline_pullrequest_target" => target["source"].as_str(),
        _ => target["ref_name"].as_str(),
    }
}

/// The build a check's link names: `https://bitbucket.org/<workspace>/<repo>/pipelines/results/<n>`
/// of this very repository.
pub(super) fn build_of(forge: &Forge, link: Option<&str>) -> Option<u64> {
    let Forge::Bitbucket { owner, name, .. } = forge else {
        return None;
    };
    let prefix = format!("https://bitbucket.org/{owner}/{name}/pipelines/results/").to_lowercase();
    let link = link?.to_lowercase();
    let rest = link.strip_prefix(&prefix)?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok().filter(|build| *build > 0)
}

/// What a Cloud build says: its failed step's log, and how it ended when that was not the code.
pub(super) struct Built {
    /// The uuid of the first failed step and its log, or why there is none.
    pub log: Result<(String, String), String>,
    /// A step in `ERROR` (Bitbucket's system error) or a pipeline that ended outside any step is
    /// the CI's, not the code's; a pipeline that was stopped, by whom when it says it.
    pub ending: Option<Ending>,
    /// The call that runs the build's pipeline again, when the build failed (`forge` `rerun`
    /// refuses a pipeline that did not) and the tool accepts a call for that pipeline.
    pub rerun: Option<Rerun>,
}

/// The log of the first failed step of the build `build`: `bkt pipeline view` names the steps,
/// `bkt pipeline logs --step` prints one. The step's uuid and its log, masked.
pub(super) async fn failed_step_log(forge: &Forge, context: &str, build: u64) -> Built {
    let build = build.to_string();
    let seen = match json(&command(
        forge,
        context,
        &["pipeline", "view", &build],
        &["--json"],
    ))
    .await
    {
        Ok(seen) => seen,
        Err(why) => {
            return Built {
                log: Err(why),
                ending: None,
                rerun: None,
            };
        }
    };
    // Its selector, its branch and who stopped it are on the API's own page alone.
    let page = super::pipelines::page_of(forge, context, &seen["pipeline"]["uuid"]).await;
    let pipeline = page.as_ref().unwrap_or(&seen["pipeline"]);
    fn result(step: &Value) -> Option<&str> {
        step["state"]["result"]["name"]
            .as_str()
            .or(step["result"]["name"].as_str())
    }
    let failed = seen["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|step| matches!(result(step), Some("FAILED" | "ERROR")));
    // The uuid goes to a command line: only what a uuid is made of.
    let uuid = failed
        .and_then(|step| step["uuid"].as_str())
        .filter(|uuid| {
            uuid.chars()
                .all(|c| c.is_ascii_hexdigit() || "{}-".contains(c))
        });
    let ending = match failed {
        Some(step) if result(step) == Some("ERROR") => Some(Ending::Ci(format!(
            "the step {} ended in error",
            masked(step["name"].as_str().unwrap_or("?"))
        ))),
        Some(_) => None,
        None => match pipeline["state"]["result"]["name"].as_str() {
            Some("STOPPED") => Some(Ending::Stopped(
                pipeline["state"]["result"]["terminator"]["display_name"]
                    .as_str()
                    .map(masked),
            )),
            _ => Some(Ending::Ci(format!(
                "the pipeline #{build} ended outside any step"
            ))),
        },
    };
    let rerun = rerun_of(pipeline);
    let Some(uuid) = uuid else {
        return Built {
            log: Err(format!("the pipeline #{build} has no failed step")),
            ending,
            rerun,
        };
    };
    let log = text(&command(
        forge,
        context,
        &["pipeline", "logs", &build],
        &["--step", uuid],
    ))
    .await
    .map(|log| (uuid.to_owned(), log));
    Built { log, ending, rerun }
}

/// The call that runs the failed `pipeline` again. Bitbucket runs a whole pipeline, never a step.
/// A pull request's pipeline (`bkt` starts one only as the branch run `forge` `rerun` makes);
/// another one (a branch's push, a custom one) is `forge` `run` of its selector on its branch.
/// None when it did not fail (`rerun` refuses it), or when `forge` `run` would refuse it or run
/// something else: a tag's pipeline, which `bkt pipeline run` starts as a branch run.
fn rerun_of(pipeline: &Value) -> Option<Rerun> {
    if !matches!(
        pipeline["state"]["result"]["name"].as_str(),
        Some("FAILED" | "ERROR")
    ) {
        return None;
    }
    let target = &pipeline["target"];
    if target["type"] == "pipeline_pullrequest_target"
        || target["selector"]["type"] == "pull-requests"
    {
        return Some(Rerun::Failed);
    }
    let branch = target["ref_name"]
        .as_str()
        .filter(|b| !b.is_empty() && !b.starts_with('-'))?;
    if !matches!(target["ref_type"].as_str(), None | Some("branch")) {
        return None;
    }
    let pipeline = super::pipelines::pipeline_named(pipeline);
    super::pipelines::bitbucket_selector(&pipeline).ok()?;
    Some(Rerun::Run {
        pipeline,
        branch: branch.to_owned(),
    })
}

/// The path of a Cloud pull request's own page, for `bkt api`.
fn cloud_page(forge: &Forge, id: &str) -> String {
    let Forge::Bitbucket { owner, name, .. } = forge else {
        unreachable!()
    };
    format!("/repositories/{owner}/{name}/pullrequests/{id}")
}

/// The reviewers' verdicts as one: `changes requested` when one asks for it, else `approved` when
/// every one approved, else `review required`; none without reviewers.
fn decision(reviewers: &[Reviewer]) -> Option<&'static str> {
    let any = |state| reviewers.iter().any(|(_, s, _)| *s == state);
    if reviewers.is_empty() {
        None
    } else if any("changes requested") {
        Some("changes requested")
    } else if any("pending") {
        Some("review required")
    } else {
        Some("approved")
    }
}

/// A commit status of `bkt pr checks --json` (`statuses`): `SUCCESSFUL`, `FAILED`, `INPROGRESS`
/// or `STOPPED`, which is `stopped`: a stop is neither a failure nor a check that runs.
fn check_of(status: &Value) -> (String, &'static str) {
    let name = status["name"]
        .as_str()
        .filter(|name| !name.is_empty())
        .or(status["key"].as_str())
        .unwrap_or("check");
    let state = match status["state"]
        .as_str()
        .map(str::to_ascii_uppercase)
        .as_deref()
    {
        Some("SUCCESSFUL" | "SUCCESS") => "passing",
        Some("STOPPED") => "stopped",
        Some("FAILED" | "FAILURE" | "ERROR" | "CANCELLED") => "failing",
        _ => "pending",
    };
    (masked(name), state)
}

/// The reviewers of a Cloud pull request's own page (`participants`).
fn cloud_reviewers(pull: &Value) -> Vec<Reviewer> {
    pull["participants"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["role"] == "REVIEWER")
        .map(|p| {
            let state = match p["state"].as_str() {
                Some("changes_requested") => "changes requested",
                Some("approved") => "approved",
                _ if p["approved"] == true => "approved",
                _ => "pending",
            };
            (
                person(&p["user"], &["display_name", "nickname"]),
                state,
                handle_of(&p["user"], &["nickname", "account_id"]),
            )
        })
        .collect()
}

/// The comments of a Cloud pull request, the deleted ones left out.
fn cloud_comments(comments: &[Value]) -> Vec<Comment> {
    comments
        .iter()
        .filter(|c| c["deleted"] != true)
        .map(|c| Comment {
            author: person(&c["user"], &["display_name", "nickname"]),
            handle: handle_in(&c["user"], &["nickname", "account_id"]),
            state: None,
            body: masked(c["content"]["raw"].as_str().unwrap_or_default()),
            // What says a Bitbucket bot is not read: every author is taken for a person.
            bot: false,
            at: c["created_on"].as_str().and_then(crate::session_read::form),
            id: id_of(&c["id"]),
            recorded: false,
        })
        .collect()
}

/// How many accounts one pull request's mentions are looked up for; the others read as someone.
const MENTIONED: usize = 30;

/// The account ids a Cloud text mentions: Cloud writes a mention as `@{<account id>}`.
fn mentioned_in(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("@{") {
        let after = &rest[at + 2..];
        let Some(end) = after.find('}') else { break };
        found.push(&after[..end]);
        rest = &after[end + 1..];
    }
    found
}

/// A Cloud comment's mentions written as the names of the accounts (`@Ada Lovelace`), as a person
/// reads them: each account is asked of Cloud once (`GET /users/<account id>`), and one it does
/// not give, or whose id is no account id, reads as `@someone`. Never an id in the text.
async fn named_mentions(context: &str, mut comments: Vec<Comment>) -> Vec<Comment> {
    let mut ids: Vec<String> = Vec::new();
    for comment in &comments {
        for id in mentioned_in(&comment.body) {
            if !ids.iter().any(|known| known == id) && ids.len() < MENTIONED {
                ids.push(id.to_owned());
            }
        }
    }
    if ids.is_empty() {
        return comments;
    }
    let asked = ids.iter().map(|id| async move {
        // The id goes into a path: an account id is letters, digits, `:`, `-` and `_`.
        if id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || ":-_".contains(c))
        {
            return None;
        }
        let user = json(&["api", &format!("/users/{id}"), "--context", context])
            .await
            .ok()?;
        let name = user["display_name"].as_str()?.trim();
        (!name.is_empty()).then(|| masked(name).replace(['\n', '\r'], " "))
    });
    let names = futures::future::join_all(asked).await;
    for comment in &mut comments {
        let mut said = String::with_capacity(comment.body.len());
        let mut rest = comment.body.as_str();
        while let Some(at) = rest.find("@{") {
            let after = &rest[at + 2..];
            let Some(end) = after.find('}') else { break };
            let name = ids
                .iter()
                .position(|id| id == &after[..end])
                .and_then(|at| names[at].as_deref())
                .unwrap_or("someone");
            said.push_str(&rest[..at]);
            said.push('@');
            said.push_str(name);
            rest = &after[end + 1..];
        }
        said.push_str(rest);
        comment.body = said;
    }
    comments
}

/// A comment's number, as Bitbucket gives it, to tell it from another of the same words.
fn id_of(id: &Value) -> Option<String> {
    id.as_u64().map(|id| id.to_string())
}

/// What a merged or declined Cloud pull request was closed with, from its own page: the reason it
/// was declined with (`reason`), said without an author when the page names no `closed_by`. Cloud
/// keeps no comment as the one a pull request was closed with, and gives no time of the closing to
/// tell one from the others, so no comment stands in for it. None for an open one, or with no
/// reason.
fn cloud_closing(state: &str, page: &Value) -> Option<Comment> {
    let reason = page["reason"].as_str().filter(|r| !r.trim().is_empty());
    let reason = reason.filter(|_| state != "open")?;
    Some(Comment {
        author: if page["closed_by"].is_object() {
            person(&page["closed_by"], &["display_name", "nickname"])
        } else {
            String::new()
        },
        handle: handle_in(&page["closed_by"], &["nickname", "account_id"]),
        state: None,
        body: masked(reason),
        bot: false,
        at: None,
        id: None,
        recorded: false,
    })
}

/// What a merged or declined Data Center pull request was closed with: the newest comment of whoever
/// merged or declined it, written in the minute before that activity (`createdDate`, in
/// milliseconds, on both). `activities` come newest first. None for an open one, when they wrote
/// none then, or when the activities give no time.
fn dc_closing(state: &str, activities: &[Value]) -> Option<Comment> {
    if state == "open" {
        return None;
    }
    let ended = activities
        .iter()
        .find(|a| matches!(a["action"].as_str(), Some("MERGED" | "DECLINED")))?;
    let at = ended["createdDate"].as_u64()?;
    let closer = person(&ended["user"], &["displayName", "name"]);
    activities
        .iter()
        .filter(|a| a["action"] == "COMMENTED")
        .find(|a| {
            let comment = &a["comment"];
            person(&comment["author"], &["displayName", "name"]) == closer
                && !comment["text"].as_str().unwrap_or_default().is_empty()
                && a["createdDate"]
                    .as_u64()
                    .is_some_and(|w| w <= at && at - w <= super::closing::WITHIN_MS)
        })
        .map(|a| Comment {
            author: closer.clone(),
            handle: handle_in(&ended["user"], &["name"]),
            state: None,
            body: masked(a["comment"]["text"].as_str().unwrap_or_default()),
            bot: false,
            at: a["comment"]["createdDate"].as_u64(),
            // The same comment as the one among the comments: it is told by its id.
            id: id_of(&a["comment"]["id"]),
            recorded: false,
        })
}

/// What the pull request `id` says of who closed, merged or reopened it, as the events of the
/// history `who` reads (`event`, `at` in milliseconds, `actor.login`), oldest first. Cloud's page
/// names who closed the pull request (`closed_by`, which `cloud_closing` reads too) and when it
/// was last updated; Data Center's activities say `MERGED`, `DECLINED` and `REOPENED` with their
/// user and time. What neither says is not here.
pub(crate) async fn history(forge: &Forge, id: &str) -> Result<Vec<Value>, String> {
    let context = Contexts::default().of(forge).await?;
    let Forge::Bitbucket { owner, name, .. } = forge else {
        unreachable!()
    };
    let event = |event: &str, at: Option<u64>, login: String| json!({"event": event, "at": at, "actor": {"login": login, "type": "User"}});
    if cloud(forge) {
        let page = json(&["api", &cloud_page(forge, id), "--context", &context]).await?;
        let closed = match page["state"].as_str() {
            Some("MERGED") => "merged",
            Some("DECLINED") => "closed",
            _ => return Ok(Vec::new()),
        };
        if !page["closed_by"].is_object() {
            return Ok(Vec::new());
        }
        let login = person(&page["closed_by"], &["display_name", "nickname"]);
        let at = page["updated_on"]
            .as_str()
            .and_then(crate::session_read::form);
        return Ok(vec![event(closed, at, login)]);
    }
    let path = format!("/rest/api/1.0/projects/{owner}/repos/{name}/pull-requests/{id}/activities");
    let activities = dc_values(&context, &path, COMMENTS, &[]).await?;
    Ok(activities
        .iter()
        .rev()
        .filter_map(|activity| {
            let named = match activity["action"].as_str()? {
                "MERGED" => "merged",
                "DECLINED" => "closed",
                "REOPENED" => "reopened",
                _ => return None,
            };
            let login = person(&activity["user"], &["displayName", "name"]);
            Some(event(named, activity["createdDate"].as_u64(), login))
        })
        .collect())
}

/// An account of Bitbucket as `done` matches it: Cloud's by its Atlassian account, the one its
/// Jira knows too, Data Center's by its login and its e-mail. A Cloud nickname is no login: two
/// people may have the same.
fn who(forge: &Forge, user: &Value) -> Option<Who> {
    let text = |key: &str| masked(user[key].as_str().unwrap_or_default());
    let known = |text: String| (!text.is_empty()).then_some(text).into_iter().collect();
    let who = match cloud(forge) {
        true => Who {
            name: text("display_name"),
            source: "Bitbucket".into(),
            ids: known(text("account_id")),
            ..Who::default()
        },
        false => Who {
            name: text("displayName"),
            source: "Bitbucket".into(),
            emails: known(text("emailAddress")),
            logins: known(text("name")),
            ..Who::default()
        },
    };
    who.is_said().then_some(who)
}

/// Who merged a Cloud pull request and when, among its activity: its last update to `MERGED`.
fn cloud_merge(activity: &[Value]) -> Option<(&Value, u64)> {
    activity
        .iter()
        .map(|entry| &entry["update"])
        .filter(|update| update["state"] == "MERGED")
        .filter_map(|update| {
            let at = crate::session_read::form(update["date"].as_str()?)?;
            Some((&update["author"], at))
        })
        // An update to a merged pull request says its state again: the first one merged it.
        .min_by_key(|(_, at)| *at)
}

/// The merged pull request `value` lists, with who merged it and when; none for one that says no
/// number.
async fn one_merged(forge: &Forge, context: &str, value: &Value) -> Result<Option<Merged>, String> {
    // Merged once, it stays so: its activity is read once for the daemon's life.
    static READ: Memo<Option<Merged>> = Memo::new();
    let key = format!("{forge:?}\t{}", value["id"]);
    READ.of(&key, merged_page(forge, context, value)).await
}

async fn merged_page(
    forge: &Forge,
    context: &str,
    value: &Value,
) -> Result<Option<Merged>, String> {
    let Some(found) = listed(forge, value) else {
        return Ok(None);
    };
    let id = found.id.to_string();
    let (author, by, at) = if cloud(forge) {
        let path = format!("{}/activity", cloud_page(forge, &id));
        let (activity, _) = cloud_values(context, &path, COMMENTS).await?;
        let (by, at) =
            cloud_merge(&activity).ok_or_else(|| format!("the activity of #{id} says no merge"))?;
        (&value["author"], who(forge, by), at)
    } else {
        let path = format!("{}/pull-requests/{id}/activities", dc_repository(forge));
        let activities = dc_values(context, &path, COMMENTS, &[]).await?;
        let merge = activities.iter().find(|a| a["action"] == "MERGED");
        (
            &value["author"]["user"],
            merge.and_then(|merge| who(forge, &merge["user"])),
            value["closedDate"].as_u64().unwrap_or_default(),
        )
    };
    Ok(Some(Merged {
        number: found.id,
        title: found.title,
        url: found.url,
        head: found.branch,
        base: found.base,
        body: found.description,
        author: who(forge, author).unwrap_or_else(|| Who::unnamed("Bitbucket")),
        by,
        at,
        commit: found.merge_commit,
    }))
}

/// The pull requests merged since `from`, and what of them could not be read. Cloud's list says
/// when each last changed, never when it was merged: its activity does, read for each that changed
/// since. Data Center says when each was closed, and its activities by whom.
pub(super) async fn merged(
    forge: &Forge,
    context: &str,
    from: u64,
) -> Result<(Vec<Merged>, Option<String>), String> {
    let Forge::Bitbucket { owner, name, .. } = forge else {
        unreachable!("a Bitbucket repository")
    };
    let (values, cut) = if cloud(forge) {
        let since = format!(
            "q=state=\"MERGED\" AND updated_on>=\"{}\"",
            crate::session_read::shown_date(from)
        );
        one(cloud_values_with(
            context,
            &format!("/repositories/{owner}/{name}/pullrequests"),
            ALL,
            &["sort=-updated_on", "state=MERGED", &since],
        ))
        .await?
    } else {
        let path = format!("{}/pull-requests", dc_repository(forge));
        let (mut values, cut) = one(dc_values_cut(context, &path, ALL, &["state=MERGED"])).await?;
        values.retain(|pull| pull["closedDate"].as_u64().is_some_and(|at| at >= from));
        (values, cut)
    };
    let read = at_once(values.iter().map(|value| one_merged(forge, context, value))).await;
    let mut notes = Vec::new();
    if cut {
        notes.push(format!(
            "only {ALL} of its pull requests are read: take a shorter period"
        ));
    }
    let failed: Vec<&String> = read.iter().filter_map(|read| read.as_ref().err()).collect();
    if let Some(why) = failed.first() {
        notes.push(format!(
            "when {} of its pull requests {} merged could not be read ({why})",
            failed.len(),
            if failed.len() == 1 { "was" } else { "were" }
        ));
    }
    let note = (!notes.is_empty()).then(|| notes.join("; "));
    Ok((
        read.into_iter().filter_map(Result::ok).flatten().collect(),
        note,
    ))
}

/// Whether the commit `sha` came to `base` with a pull request merged into it: asked of the
/// server, which Cloud answers once it has indexed the repository's commits.
pub(super) async fn came_with_a_pull(forge: &Forge, base: &str, sha: &str) -> Result<bool, String> {
    let context = Contexts::default().of(forge).await?;
    let Forge::Bitbucket { owner, name, .. } = forge else {
        unreachable!("a Bitbucket repository")
    };
    let found = match cloud(forge) {
        true => {
            let path = format!("/repositories/{owner}/{name}/commit/{sha}/pullrequests");
            // What this list leaves out of each without being asked.
            let fields = ["fields=+values.state,+values.destination.branch.name"];
            cloud_values_with(&context, &path, PAGE, &fields).await?.0
        }
        false => {
            let path = format!("{}/commits/{sha}/pull-requests", dc_repository(forge));
            dc_values(&context, &path, PAGE, &[]).await?
        }
    };
    Ok(found.iter().any(|pull| was_merged_into(pull, base)))
}

/// Whether a listed pull request, Cloud's or Data Center's, was merged into `base`.
fn was_merged_into(pull: &Value, base: &str) -> bool {
    pull["state"] == "MERGED"
        && (pull["destination"]["branch"]["name"] == base || pull["toRef"]["displayId"] == base)
}

/// The account `bkt` is signed in with on Cloud.
pub(super) async fn my_account(forge: &Forge) -> Result<Who, String> {
    let context = Contexts::default().of(forge).await?;
    let user = json(&["api", "/user", "--context", &context]).await?;
    who(forge, &user).ok_or_else(|| "Bitbucket did not say whom it is signed in as".to_owned())
}

/// The comments among a Data Center pull request's activities, replies after what they answer.
fn dc_comments(activities: &[Value]) -> Vec<Comment> {
    fn walk(comment: &Value, out: &mut Vec<Comment>) {
        out.push(Comment {
            author: person(&comment["author"], &["displayName", "name"]),
            handle: handle_in(&comment["author"], &["name"]),
            state: None,
            body: masked(comment["text"].as_str().unwrap_or_default()),
            bot: false,
            at: comment["createdDate"].as_u64(),
            id: id_of(&comment["id"]),
            recorded: false,
        });
        for reply in comment["comments"].as_array().into_iter().flatten() {
            walk(reply, out);
        }
    }
    let mut comments = Vec::new();
    for activity in activities {
        if activity["action"] == "COMMENTED" {
            walk(&activity["comment"], &mut comments);
        }
    }
    comments
}

/// `forge comment` and `forge edit` of a Bitbucket pull request: `bkt pr comment <id> --text` and
/// `bkt pr edit <id> --title --description` (`pkg/cmd/pr/pr.go:1654-1669`, `:719-762`).
pub(super) async fn note(
    forge: &Forge,
    action: &str,
    number: &str,
    title: Option<&str>,
    body: Option<&str>,
) -> Result<(), Unwritten> {
    let context = Contexts::default().of(forge).await?;
    let body = body.map(for_bitbucket);
    let mut flags = Vec::new();
    match action {
        "comment" => flags.extend(["--text", body.as_deref().unwrap_or_default()]),
        _ => {
            if let Some(title) = title {
                flags.extend(["--title", title]);
            }
            if let Some(body) = &body {
                flags.extend(["--description", body]);
            }
        }
    }
    write_text(&command(forge, &context, &["pr", action, number], &flags))
        .await
        .map(|_| ())
}

/// `forge edit` of a Bitbucket pull request: `bkt pr edit <id> --title --description --reviewer
/// --remove-reviewer`, `bkt pr publish <id> [--undo]` for the draft, and on Cloud the destination
/// through the API.
pub(super) async fn edit(
    forge: &Forge,
    number: &str,
    asked: &ForgeCall,
    title: Option<&str>,
    body: Option<&str>,
) -> Result<(), Unwritten> {
    let context = Contexts::default().of(forge).await?;
    let body = body.map(for_bitbucket);
    let mut flags = Vec::new();
    if let Some(title) = title {
        flags.extend(["--title", title]);
    }
    if let Some(body) = &body {
        flags.extend(["--description", body]);
    }
    for name in asked.reviewers_add.iter().flatten() {
        flags.extend(["--reviewer", name.as_str()]);
    }
    for name in asked.reviewers_remove.iter().flatten() {
        flags.extend(["--remove-reviewer", name.as_str()]);
    }
    let mut done = Vec::new();
    if !flags.is_empty() {
        write_text(&command(forge, &context, &["pr", "edit", number], &flags)).await?;
        done.push("bkt pr edit");
    }
    if let Some(draft) = asked.draft {
        let flags: &[&str] = if draft { &["--undo"] } else { &[] };
        write_text(&command(forge, &context, &["pr", "publish", number], flags))
            .await
            .map_err(|why| why.refused_as(|why| after(why, &done)))?;
        done.push("bkt pr publish");
    }
    if let Some(base) = &asked.base {
        // Cloud's pull request page takes a new destination (assumed shape, `docs/forges.md`).
        let path = cloud_page(forge, number);
        let input = json!({"destination": {"branch": {"name": base}}}).to_string();
        let args = [
            "api",
            &path,
            "--context",
            &context,
            "--method",
            "PUT",
            "--input",
            &input,
        ];
        write_text(&args)
            .await
            .map_err(|why| why.refused_as(|why| after(why, &done)))?;
    }
    Ok(())
}

/// A comment of a pull request and the line of the diff it is on, its new side; none for a general
/// one.
type Placed = (Comment, Option<(String, u64)>);

/// The newest comments of the pull request `number`, each with its line.
async fn placed_comments(forge: &Forge, context: &str, number: u64) -> Result<Vec<Placed>, String> {
    let page = page_of(forge, number);
    let on = |anchor: &Value, line: &Value| {
        let path = anchor["path"].as_str()?.to_owned();
        Some((path, line.as_u64().unwrap_or_default()))
    };
    if cloud(forge) {
        let path = format!("{page}/comments");
        let (values, _) = cloud_values_with(context, &path, PAGE, &["sort=-created_on"]).await?;
        return Ok(values
            .iter()
            .flat_map(|value| {
                let place = on(&value["inline"], &value["inline"]["to"]);
                cloud_comments(std::slice::from_ref(value))
                    .into_iter()
                    .map(move |comment| (comment, place.clone()))
            })
            .collect());
    }
    let path = format!("{page}/activities");
    let activities = dc_values(context, &path, PAGE, &[]).await?;
    Ok(activities
        .iter()
        .flat_map(|activity| {
            let anchor = &activity["commentAnchor"];
            let place = on(anchor, &anchor["line"]);
            dc_comments(std::slice::from_ref(activity))
                .into_iter()
                .map(move |comment| (comment, place.clone()))
        })
        .collect())
}

/// The user's comment of `body` on the pull request `number`, on the line `place` of its diff when
/// given, that was not there `before`, for a write that was cut (`cut_writes`): its id. Its author
/// is compared where Bitbucket says who is signed in (Cloud).
pub(super) async fn commented(
    forge: &Forge,
    number: u64,
    (body, place): (&str, Option<(&str, u64)>),
    before: Before<'_>,
) -> Result<Back<Option<String>>, String> {
    let context = Contexts::default().of(forge).await?;
    let sent = for_bitbucket(body);
    let comments = placed_comments(forge, &context, number).await?;
    let me = match cloud(forge) {
        true => me(&context).await,
        false => None,
    };
    let found = comments
        .into_iter()
        .filter(|(_, on)| on.as_ref().map(|(path, line)| (path.as_str(), *line)) == place)
        .map(|(comment, _)| comment)
        .filter(|comment| me.as_ref().is_none_or(|me| comment.author == *me))
        .filter(|comment| same_text(&comment.body, &sent))
        .filter(|comment| !before.recorded.holds(comment.id.as_deref()))
        .map(|comment| Candidate {
            name: format!("the comment {}", comment.id.as_deref().unwrap_or("?")),
            at: comment.at,
            made: comment.id,
        })
        .collect();
    let known = before.posted + before.recorded.unnamed_since(body, before.since);
    let none = "it is not among the comments read back";
    Ok(Back::since(found, (before.since, known), none))
}

/// Whether the merge of the pull request `number`, read back as merged, is the user's and was made
/// since. Told on Cloud alone, whose page says who closed it (`closed_by`).
async fn merged_by_us(forge: &Forge, number: u64, since: u64) -> bool {
    if !cloud(forge) {
        return false;
    }
    let read = async {
        let context = Contexts::default().of(forge).await?;
        let page = json(&["api", &page_of(forge, number), "--context", &context]).await?;
        let me = me(&context).await;
        let at = page["updated_on"]
            .as_str()
            .and_then(crate::session_read::form);
        let by = said_person(&page["closed_by"], &["display_name"]);
        Ok::<bool, String>(by.is_some() && by == me && at.is_some_and(|at| at >= since))
    };
    read.await.unwrap_or(false)
}

/// When the pull request `number` was opened, from its own page, for one the list gives no date.
async fn created_on(forge: &Forge, context: &str, number: u64) -> Option<u64> {
    let page = json(&["api", &page_of(forge, number), "--context", context])
        .await
        .ok()?;
    page["created_on"]
        .as_str()
        .and_then(crate::session_read::form)
        .or(page["createdDate"].as_u64())
}

/// Whether the pull request `number` is now as an `edit` asked, part by part, for one that was cut.
pub(super) async fn edited(
    forge: &Forge,
    number: u64,
    asked: &ForgeCall,
    title: Option<&str>,
    body: Option<&str>,
) -> Result<Back<()>, String> {
    let context = Contexts::default().of(forge).await?;
    let page = json(&["api", &page_of(forge, number), "--context", &context]).await?;
    let same = |held: &Value, sent: &str| same_text(held.as_str().unwrap_or_default(), sent);
    let mut parts = Vec::new();
    if let Some(title) = title {
        parts.push(("its title", Some(same(&page["title"], title))));
    }
    if let Some(body) = body {
        parts.push((
            "its text",
            Some(same(&page["description"], &for_bitbucket(body))),
        ));
    }
    let add = asked.reviewers_add.as_deref().unwrap_or_default();
    let remove = asked.reviewers_remove.as_deref().unwrap_or_default();
    if !add.is_empty() || !remove.is_empty() {
        // Whatever names a reviewer: the identifier sent is one of them. Data Center's are
        // participants, the person under `user`.
        let held: Option<Vec<String>> = page["reviewers"].as_array().map(|reviewers| {
            reviewers
                .iter()
                .flat_map(|reviewer| [reviewer, &reviewer["user"]])
                .filter_map(Value::as_object)
                .flat_map(|person| person.values())
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        });
        parts.push((
            "its reviewers",
            held.map(|held| same_list(&held, add, remove)),
        ));
    }
    if let Some(draft) = asked.draft {
        parts.push((
            "its draft state",
            page["draft"].as_bool().map(|held| held == draft),
        ));
    }
    if let Some(base) = asked.base.as_deref() {
        let held = page["destination"]["branch"]["name"].as_str();
        parts.push(("its base", held.map(|held| held == base)));
    }
    Ok(Back::as_asked(&parts))
}

/// Whether the user's verdict on the pull request `number` is `state` (`approved`,
/// `changes_requested`), for a review that was cut: told on Cloud alone, which says who they are.
pub(super) async fn judged(forge: &Forge, number: u64, state: &str) -> Result<Back<()>, String> {
    let context = Contexts::default().of(forge).await?;
    let page = json(&["api", &page_of(forge, number), "--context", &context]).await?;
    let held = match cloud(forge) {
        true => me(&context).await.map(|me| {
            page["participants"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|p| person(&p["user"], &["display_name"]) == me)
                .any(|p| p["state"] == state || (state == "approved" && p["approved"] == true))
        }),
        false => None,
    };
    Ok(Back::as_asked(&[("your verdict on it", held)]))
}

/// Whether the branch `name` exists in a Bitbucket Cloud repository: an error saying `404` when
/// it does not.
pub(super) async fn branch_exists(forge: &Forge, name: &str) -> Result<(), String> {
    let context = Contexts::default().of(forge).await?;
    let path = format!("{}/refs/branches/{name}", cloud_repository(forge));
    json(&["api", &path, "--context", &context])
        .await
        .map(|_| ())
}

/// The path of a Data Center repository, for `bkt api`.
fn dc_repository(forge: &Forge) -> String {
    let Forge::Bitbucket { owner, name, .. } = forge else {
        unreachable!()
    };
    format!("/rest/api/1.0/projects/{owner}/repos/{name}")
}

/// Whether a Data Center repository has the branch `name`, among those the server lists as holding
/// that text. A listing that fails, or is cut before the branch is seen, says nothing.
pub(super) async fn dc_has_branch(forge: &Forge, name: &str) -> Result<bool, String> {
    let context = Contexts::default().of(forge).await?;
    let path = format!("{}/branches", dc_repository(forge));
    let filter = format!("filterText={name}");
    let (listed, cut) = dc_values_cut(&context, &path, ALL, &[&filter]).await?;
    let found = listed.iter().any(|branch| branch["displayId"] == name);
    match cut && !found {
        true => Err(format!(
            "{} lists too many branches to say whether it has {}",
            forge.slug(),
            masked(name)
        )),
        false => Ok(found),
    }
}

/// The default branch of a repository, Cloud's `mainbranch` or Data Center's; none when it could
/// not be read.
pub(super) async fn default_branch(forge: &Forge) -> Option<String> {
    let context = Contexts::default().of(forge).await.ok()?;
    let (path, name) = match cloud(forge) {
        true => (cloud_repository(forge), "/mainbranch/name"),
        false => (
            format!("{}/default-branch", dc_repository(forge)),
            "/displayId",
        ),
    };
    let said = json(&["api", &path, "--context", &context]).await.ok()?;
    said.pointer(name)?.as_str().map(str::to_owned)
}

/// The base of the merged pull request of `branch`, from the repository itself.
pub(super) async fn merged_into(forge: &Forge, branch: &str) -> Result<Option<String>, String> {
    let context = Contexts::default().of(forge).await?;
    Ok(pulls(forge, &context, "MERGED")
        .await?
        .into_iter()
        .find(|pull| pull.own && pull.branch == branch)
        .map(|pull| pull.base))
}

/// The open pull requests of `branch`, a fork's too, among the newest `LISTED`, and whether there
/// may be older ones. The one numbered `number`, when they do not hold it, is read by its own page.
async fn open_of(
    forge: &Forge,
    context: &str,
    branch: &str,
    number: Option<u64>,
) -> Result<(Vec<Listed>, bool), String> {
    let open = pulls(forge, context, "OPEN").await?;
    let cut = open.len() >= LISTED;
    let mut found: Vec<Listed> = open.into_iter().filter(|p| p.branch == branch).collect();
    if cut
        && let Some(number) = number
        && !found.iter().any(|pull| pull.id == number)
    {
        let older = by_page(forge, context, number).await?;
        found.extend(older.filter(|pull| pull.state == "open" && pull.branch == branch));
    }
    Ok((found, cut))
}

/// The pull request `number` as its own page says it, for one older than the list; none when
/// there is none.
async fn by_page(forge: &Forge, context: &str, number: u64) -> Result<Option<Listed>, String> {
    match json(&["api", &page_of(forge, number), "--context", context]).await {
        Ok(page) => Ok(listed(forge, &page)),
        Err(why) if super::not_found(&why) => Ok(None),
        Err(why) => Err(why),
    }
}

/// `open_of` as a merge picks from them.
fn opened(open: &[Listed], cut: bool, number: Option<u64>) -> OpenPulls {
    let pulls = open.iter().map(|pull| OpenPull {
        number: pull.id,
        base: pull.base.clone(),
        own: pull.own,
    });
    OpenPulls::of(pulls, cut, number)
}

/// The open pull requests of `branch`, for `stacked::open_pulls`.
pub(super) async fn open_pulls(
    forge: &Forge,
    branch: &str,
    number: Option<u64>,
) -> Result<OpenPulls, String> {
    let context = Contexts::default().of(forge).await?;
    let (open, cut) = open_of(forge, &context, branch, number).await?;
    Ok(opened(&open, cut, number))
}

/// `forge` `create`, `merge` and `rerun` for a Bitbucket repository, once the gate let it
/// through and the remote was found where the workspace was created: the same actions and the
/// same checks as for GitHub, through `bkt`. `gone` is a stacked base gone from the forge, and
/// where it went.
pub(super) async fn write(
    (daemon, project, path): (&Arc<Daemon>, &str, &str),
    forge: &Forge,
    (branch, base): (&str, &str),
    gone: Option<(&str, &str)>,
    reviewers: &[String],
    deletion: &Deletion,
    asked: ForgeCall,
) -> Outcome {
    let slug = forge.slug();
    let context = match Contexts::default().of(forge).await {
        Ok(context) => context,
        Err(problem) => return Outcome::Failed(problem),
    };
    let context = context.as_str();
    match asked.action.as_str() {
        "create" => {
            let Some(title) = asked.title.filter(|t| !t.trim().is_empty()) else {
                return Outcome::Refused(
                    "refused: create needs a title: say what the pull request does".into(),
                );
            };
            if asked.draft == Some(true) {
                return Outcome::Refused(
                    "refused: bkt opens no draft pull request: open it without `draft`, and the \
                     user makes it a draft on Bitbucket"
                        .into(),
                );
            }
            let body = asked.body.unwrap_or_default();
            let sent = for_bitbucket(&body);
            let mut flags = vec![
                "--source",
                branch,
                "--target",
                base,
                "--title",
                &title,
                "--description",
                &sent,
            ];
            for reviewer in reviewers {
                flags.extend(["--reviewer", reviewer.as_str()]);
            }
            let close_source = asked.delete_branch_on_merge == Some(true);
            if close_source {
                flags.push("--close-source");
            }
            let args = command(forge, context, &["pr", "create"], &flags);
            let since = cut_writes::since();
            // `bkt` says `✓ Created pull request #12` and no link: the link is read back.
            let written = write_text(&args).await.map(|said| {
                let number = said
                    .split('#')
                    .nth(1)
                    .map(|rest| {
                        rest.chars()
                            .take_while(char::is_ascii_digit)
                            .collect::<String>()
                    })
                    .and_then(|digits| digits.parse::<u64>().ok());
                (number, None, said)
            });
            let read = Box::pin(async {
                let open = pulls(forge, context, "OPEN").await?;
                let mut found = Vec::new();
                for pull in open {
                    if !pull.own || pull.branch != branch || pull.base != base {
                        continue;
                    }
                    let at = match pull.created {
                        Some(at) => Some(at),
                        None => created_on(forge, context, pull.id).await,
                    };
                    found.push(Candidate {
                        name: format!("#{} {}", pull.id, pull.url),
                        at,
                        made: (Some(pull.id), Some(pull.url), String::new()),
                    });
                }
                let none = "no open pull request of the branch made since was found";
                Ok(Back::since(found, (since, 0), none))
            });
            let what = format!("the pull request of {branch} into {base} was opened in {slug}");
            let look = "look for it with forge list";
            let ((number, found, said), note) = match settled(written, (&what, look), read).await {
                Ok(made) => made,
                Err(why) => return why.into(),
            };
            if let Some(number) = number {
                let number = number.to_string();
                let on = (project, "bitbucket", path, number.as_str());
                if !body.trim().is_empty() {
                    crate::posts::record_body(daemon, on, &body);
                }
                // The pull request's own "close source branch": a merge then says it again,
                // since `bkt pr merge` sends its own with every merge.
                if close_source {
                    crate::posts::record_delete_branch(daemon, on, branch);
                }
            }
            let url = match found {
                Some(url) => Some(url),
                None => match pulls(forge, context, "all").await {
                    Ok(listed) => listed
                        .into_iter()
                        .find(|pull| Some(pull.id) == number)
                        .map(|pull| pull.url),
                    Err(_) => None,
                },
            };
            Outcome::Done(format!(
                "{note}The pull request of {branch} into {base} was opened in {slug}: {}",
                url.unwrap_or_else(|| said.trim().to_owned())
            ))
        }
        "merge" => {
            let method = asked.method();
            let Some(strategy) = strategy(forge, method) else {
                return Outcome::Refused(format!(
                    "refused: bkt merges a Bitbucket Cloud pull request by squash or merge, never \
                     by {method}: its strategies are merge_commit, squash and fast_forward; \
                     nothing was merged"
                ));
            };
            let (on_branch, cut) = match open_of(forge, context, branch, asked.number).await {
                Ok(open) => open,
                Err(why) => return Outcome::Failed(why),
            };
            // The branch's name is also that of a branch in any fork of the repository.
            let named = asked.number;
            let ours = |pull: &&Listed| {
                pull.own && pull.base == base && named.is_none_or(|number| pull.id == number)
            };
            let Some(pull) = on_branch.iter().find(ours) else {
                return opened(&on_branch, cut, named).refusal(&slug, branch, base, gone);
            };
            let number = pull.id.to_string();
            // Bitbucket has no bypass of its own: an exception lifts Flottille's refusal for the
            // pull request it is for, and the forge's merge checks still answer.
            let held = asked.excepted.covers(path, branch, pull.id);
            let reading = asked.excepted.reads();
            if asked.waive.is_none() || held || reading {
                let checks = match checks_of(forge, context, &number).await {
                    Ok(checks) => checks,
                    Err(why) => return Outcome::Failed(why),
                };
                // Data Center says the reviewers in the list; Cloud on the pull request's page.
                let reviewers = if cloud(forge) {
                    let page = cloud_page(forge, &number);
                    match json(&["api", &page, "--context", context]).await {
                        Ok(page) => cloud_reviewers(&page),
                        Err(why) => return Outcome::Failed(why),
                    }
                } else {
                    pull.reviewers.clone()
                };
                let starting = match (&pull.head_commit, pull.updated) {
                    (Some(head), Some(updated)) if checks.is_empty() => {
                        not_started(forge, context, head, updated).await
                    }
                    _ => None,
                };
                let blocked = blocks(&checks, decision(&reviewers), starting.as_deref());
                if reading {
                    return super::MergeRead {
                        repository: path.to_owned(),
                        slug: slug.to_string(),
                        branch: branch.to_owned(),
                        base: base.to_owned(),
                        number: pull.id,
                        head: pull.head_commit.clone(),
                        blocks: blocked,
                        bypass: false,
                    }
                    .said();
                }
                let covered = held
                    && asked
                        .excepted
                        .as_read(pull.head_commit.as_deref(), blocked.as_deref());
                if let Some(blocks) = &blocked
                    && held
                    && !covered
                    && asked.waive.is_none()
                {
                    let slug = slug.to_string();
                    return Outcome::Refused(
                        asked.excepted.changed(&number, branch, &slug, blocks),
                    );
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
            // `bkt` closes the source branch unless told not to; `gh pr merge` leaves it.
            let kept = deletion.decide(daemon, (project, "bitbucket", path, number.as_str()));
            let close = match kept {
                Branch::Delete => "--close-source=true",
                _ => "--close-source=false",
            };
            let mut flags = vec!["--strategy", strategy, close];
            if let Some(message) = &asked.message {
                flags.extend(["--message", message.as_str()]);
            }
            let args = command(forge, context, &["pr", "merge", &number], &flags);
            let merged = |daemon: &Daemon| {
                let on = (project, "bitbucket", path, number.as_str());
                crate::posts::record_change(daemon, on, &asked.agent, crate::who::MERGED);
            };
            let since = cut_writes::since();
            // What was said of a merge that is not known to be done, what refused it when it is not
            // known to go on either, and whether Bitbucket took it: merged later, it is ours.
            let (said, refused, taken) = match merging(&args).await {
                Merging::Merged => {
                    merged(daemon);
                    return Outcome::Done(format!(
                        "The pull request #{number} of {branch} was merged by {method} into \
                         {base} in {slug}{}.",
                        kept.said(branch)
                    ));
                }
                Merging::Failed(why) => return Outcome::Failed(why),
                Merging::Slow(said) => (said, false, false),
                Merging::Queued => {
                    let said = "Bitbucket merges it in the background".to_owned();
                    (said, false, true)
                }
                Merging::Refused(said) => {
                    let taken = goes_on(&said);
                    let refused = !taken && !cut_writes::lost(&said);
                    (format!("bkt pr merge failed: {said}"), refused, taken)
                }
            };
            // It may have gone through: the page of the pull request tells before anything else
            // is said.
            let check = "it may have happened; check the pull request";
            let read = Box::pin(async {
                let (state, _) = page_now(forge, pull.id).await?;
                let ours =
                    state == "merged" && (taken || merged_by_us(forge, pull.id, since).await);
                Ok((state, ours))
            });
            match cut_writes::within(read).await {
                Ok(("merged", false)) => Outcome::Done(format!(
                    "The pull request #{number} of {branch} is merged into {base} in {slug}: {said}, \
                     and its page, read back, does not say that you merged it since, so this call \
                     may not be what did."
                )),
                Ok(("merged", _)) => {
                    merged(daemon);
                    Outcome::Done(format!(
                        "The pull request #{number} of {branch} was merged into {base} in \
                         {slug}: {said}, and its page, read back, says merged."
                    ))
                }
                // Refused by the server: what it said comes first, then Flottille's reading of
                // it, from the methods the repository allows.
                _ if refused => match allowed(forge, context, &number).await {
                    Ok(Some((allowed, others))) if !allowed.contains(&method) => {
                        let reading = method_refused(&slug, method, &allowed, &others);
                        Outcome::Refused(format!("refused: {said}; {reading}"))
                    }
                    Ok(Some(_)) => Outcome::Failed(said),
                    _ => Outcome::Failed(format!(
                        "{said}; which merge methods the repository allows could not be read"
                    )),
                },
                Ok(("open", _)) => {
                    let (daemon, forge) = (daemon.clone(), forge.clone());
                    let (project, path) = (project.to_owned(), path.to_owned());
                    let (agent, id) = (asked.agent.clone(), pull.id);
                    let named = format!("The pull request #{number} of {branch} in {slug}");
                    let into = format!(" by {method} into {base}{}", kept.said(branch));
                    tokio::spawn(async move {
                        let (done, mut ended) = merge_end(&forge, id).await;
                        if done && !taken && !merged_by_us(&forge, id, since).await {
                            ended =
                                "is merged; its page does not say that it was by this merge".into();
                        } else if done {
                            let number = id.to_string();
                            let on = (project.as_str(), "bitbucket", path.as_str(), &*number);
                            crate::posts::record_change(&daemon, on, &agent, crate::who::MERGED);
                            ended += &into;
                        }
                        daemon.forges.wrote();
                        crate::deliveries::deliver(
                            &daemon,
                            &agent,
                            "forge",
                            None,
                            &format!("{named} {ended}."),
                            approval::BETWEEN_TURNS,
                        );
                    });
                    Outcome::Done(format!(
                        "The pull request #{number} of {branch} is merging into {base} in {slug}, \
                         not merged yet: {said}, and its page, read back, still says open. \
                         Flottille follows it for up to {} and a delivery tells you how it ends: \
                         do not ask for the merge again meanwhile.",
                        merge_bound()
                    ))
                }
                Ok((state, _)) => Outcome::Failed(format!(
                    "{said}: {check}; its page, read back, says the pull request #{number} is \
                     {state}, so it was not merged"
                )),
                Err(why) => cut_writes::unknown(
                    "it merged",
                    &format!(
                        "{said}: {check}; the pull request #{number} could not be read back ({why})"
                    ),
                    "read it with forge show",
                )
                .into(),
            }
        }
        "rerun" => {
            if !cloud(forge) {
                return Outcome::Refused(format!(
                    "refused: Bitbucket Data Center has no pipelines bkt can run, and {slug} is \
                     on a Data Center host: its builds are another tool's"
                ));
            }
            let path = format!("{}/pipelines/", cloud_repository(forge));
            let pipelines =
                match cloud_values_with(context, &path, PAGE, &["sort=-created_on"]).await {
                    Ok((pipelines, _)) => pipelines,
                    Err(why) => return Outcome::Failed(why),
                };
            // The newest pipeline of the branch, whether it ran for a push or for a pull request:
            // `bkt pipeline list` leaves the branch out (`target.ref.name` is always empty), the
            // API's own targets name it.
            let last = pipelines
                .iter()
                .filter(|p| pipeline_branch(p) == Some(branch))
                .max_by_key(|p| p["build_number"].as_u64().unwrap_or(0));
            let Some(last) = last else {
                return Outcome::Refused(format!(
                    "refused: no pipeline of {branch} in {slug}: there is nothing to re-run"
                ));
            };
            let number = last["build_number"].as_u64().unwrap_or(0);
            // A stopped pipeline is run again too: nothing of it counts, and a lone one is what
            // refuses the merge.
            // As `counted` reads it, so that what the merge refusal calls stopped can be run again.
            let ended = match ended_of(last) {
                Some("FAILED" | "ERROR") => "failed",
                Some("STOPPED") => "was stopped",
                _ => {
                    return Outcome::Refused(format!(
                        "refused: the last pipeline of {branch} in {slug} (#{number}) neither \
                         failed nor was stopped: there is nothing to re-run"
                    ));
                }
            };
            // A pull request's pipeline is started again by its own selector.
            let pattern = last["target"]["selector"]["pattern"]
                .as_str()
                .unwrap_or("**");
            let mut flags = vec!["--ref", branch];
            if last["target"]["type"] == "pipeline_pullrequest_target" {
                flags.extend([
                    "--selector-type",
                    "pull-requests",
                    "--selector-pattern",
                    pattern,
                ]);
            }
            match write_text(&command(forge, context, &["pipeline", "run"], &flags)).await {
                Ok(_) => Outcome::Done(format!(
                    "The pipeline of {branch} was started again in {slug}, after #{number} \
                     {ended}."
                )),
                Err(why) => why
                    .unread(
                        &format!("the pipeline of {branch} was started again in {slug}"),
                        "look at forge runs",
                    )
                    .into(),
            }
        }
        action => Outcome::Refused(format!("refused: forge {action} writes nothing here")),
    }
}

/// The state, source branch, base and origin of the pull request `number`, for `forge edit` and
/// `close`: one older than the newest `bkt` lists is read by its own page.
pub(super) async fn seen(forge: &Forge, number: u64) -> Result<Option<Seen>, String> {
    let context = Contexts::default().of(forge).await?;
    let all = pulls(forge, &context, "all").await?;
    let cut = all.len() >= LISTED;
    let found = match all.into_iter().find(|pull| pull.id == number) {
        None if cut => by_page(forge, &context, number).await?,
        found => found,
    };
    Ok(found.map(|pull| Seen {
        state: pull.state,
        branch: pull.branch,
        base: pull.base,
        own: pull.own,
    }))
}

/// The state of the pull request `number` from its own page, not from the list's newest: `open`,
/// `merged`, `declined` or `superseded`. None when it cannot be read (no context, no such page, a
/// state not known), which `forge edit` takes for a pull request it may write to.
pub(super) async fn state_now(forge: &Forge, number: u64) -> Option<&'static str> {
    page_now(forge, number).await.ok().map(|(state, _)| state)
}

/// The path of the page of the pull request `number` in the API.
fn page_of(forge: &Forge, number: u64) -> String {
    let id = number.to_string();
    if cloud(forge) {
        return cloud_page(forge, &id);
    }
    let Forge::Bitbucket { owner, name, .. } = forge else {
        unreachable!()
    };
    format!("/rest/api/1.0/projects/{owner}/repos/{name}/pull-requests/{id}")
}

/// The state of the pull request `number` from its own page, and the commit its source branch is
/// at (Cloud `source.commit.hash`, Data Center `fromRef.latestCommit`) when the page says one. An
/// error saying why when the page cannot be read or its state is not known.
pub(super) async fn page_now(
    forge: &Forge,
    number: u64,
) -> Result<(&'static str, Option<String>), String> {
    let context = Contexts::default().of(forge).await?;
    let page = json(&["api", &page_of(forge, number), "--context", &context]).await?;
    let state = match page["state"].as_str() {
        Some("OPEN") => "open",
        Some("MERGED") => "merged",
        Some("DECLINED") => "declined",
        Some("SUPERSEDED") => "superseded",
        _ => {
            return Err(format!(
                "the state of its page is not one it knows: {}",
                page["state"]
            ));
        }
    };
    let head = [
        &page["source"]["commit"]["hash"],
        &page["fromRef"]["latestCommit"],
    ]
    .into_iter()
    .find_map(|hash| hash.as_str().filter(|hash| !hash.is_empty()))
    .map(str::to_owned);
    Ok((state, head))
}

/// `forge close` of a Bitbucket pull request: `bkt pr decline <id> [--comment T]
/// [--delete-source]` (v0.37.0, `pkg/cmd/pr/pr.go`, `newDeclineCmd`).
pub(super) async fn decline(
    forge: &Forge,
    number: &str,
    comment: Option<&str>,
    delete_source: bool,
) -> Result<(), Unwritten> {
    let context = Contexts::default().of(forge).await?;
    let comment = comment.map(for_bitbucket);
    let mut flags = Vec::new();
    if let Some(comment) = &comment {
        flags.extend(["--comment", comment]);
    }
    if delete_source {
        flags.push("--delete-source");
    }
    write_text(&command(
        forge,
        &context,
        &["pr", "decline", number],
        &flags,
    ))
    .await
    .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn forge(host: &str) -> Forge {
        Forge::Bitbucket {
            host: host.into(),
            owner: "acme".into(),
            name: "app".into(),
        }
    }

    #[test]
    fn a_cloud_pull_request_was_merged_when_its_activity_first_says_so() {
        let activity = [
            json!({"update": {"state": "MERGED", "date": "2026-12-09T08:00:00+00:00",
                "author": {"display_name": "Someone"}}}),
            json!({"approval": {"date": "2026-12-02T09:00:00+00:00"}}),
            json!({"update": {"state": "MERGED", "date": "2026-12-02T10:00:00+00:00",
                "author": {"display_name": "Maya Lind", "account_id": "5b10a2844c20165700ede21a"}}}),
            json!({"update": {"state": "OPEN", "date": "2026-12-01T10:00:00+00:00"}}),
        ];
        let (author, at) = cloud_merge(&activity).unwrap();
        assert_eq!(crate::session_read::shown_date(at), "2026-12-02T10:00:00Z");
        let maya = who(&forge("bitbucket.org"), author).unwrap();
        assert_eq!(maya.ids, ["5b10a2844c20165700ede21a"]);
        assert!(cloud_merge(&activity[3..]).is_none());
    }

    #[test]
    fn a_commit_came_with_a_pull_request_merged_into_its_base_alone() {
        let cloud = |state: &str, base: &str| json!({"state": state, "destination": {"branch": {"name": base}}});
        assert!(was_merged_into(&cloud("MERGED", "main"), "main"));
        assert!(!was_merged_into(&cloud("OPEN", "main"), "main"));
        assert!(!was_merged_into(&cloud("MERGED", "release"), "main"));
        let dc = json!({"state": "MERGED", "toRef": {"displayId": "main"}});
        assert!(was_merged_into(&dc, "main"));
    }

    #[test]
    fn a_data_center_account_is_its_login_and_its_e_mail() {
        let user = json!({"displayName": "Maya Lind", "name": "mlind",
            "emailAddress": "maya@example.com"});
        let maya = who(&forge("git.example.com"), &user).unwrap();
        assert_eq!(maya.logins, ["mlind"]);
        assert_eq!(maya.emails, ["maya@example.com"]);
        assert!(who(&forge("git.example.com"), &Value::Null).is_none());
    }

    #[test]
    fn a_merged_pull_request_says_its_merge_commit() {
        let merge = "4e1c9a0b4e1c9a0b4e1c9a0b4e1c9a0b4e1c9a0b";
        let cloud = json!({"id": 212, "title": "Retry", "state": "MERGED",
            "merge_commit": {"hash": merge}});
        assert_eq!(
            listed(&forge("bitbucket.org"), &cloud)
                .unwrap()
                .merge_commit
                .as_deref(),
            Some(merge)
        );
        let data_center = json!({"id": 212, "title": "Retry", "state": "MERGED",
            "properties": {"mergeCommit": {"id": merge}}});
        assert_eq!(
            listed(&forge("git.example.com"), &data_center)
                .unwrap()
                .merge_commit
                .as_deref(),
            Some(merge)
        );
    }
}
