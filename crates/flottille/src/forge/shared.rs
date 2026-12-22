//! What the daemon keeps of GitHub for every reader of its own (`docs/forges.md`, "One read for
//! every reader"): the items' rounds of every project, the watched workspaces, the followed runs
//! and the routines. A thing is read again only when it moved, which conditional requests say:
//! `gh api -i` with the `ETag` of the last answer is answered "304 Not Modified" while nothing
//! changed, and that does not count against GitHub's limit. GraphQL, which `gh pr` uses, has no
//! such request: it is asked once a REST answer changed.

use std::collections::HashMap;
use std::sync::Arc;

use flottille_core::store::now_ms;
use serde_json::{Value, json};

use super::{Forge, Gh, Pull, budget, gh, number_of, shown_as};
use crate::locks::Lock;

/// How long an answer serves the other readers with nothing asked: the readers of one minute.
const FRESH_MS: u64 = 30_000;
/// How long the sign-in is not checked again, while every call works.
const SIGNED_IN_MS: u64 = 10 * 60_000;
/// An open pull request that does not move is read whole again after this: whether it merges
/// without conflict changes with its base, which moves nothing of it.
const WHOLE_MS: u64 = 15 * 60_000;
/// How long a path GitHub refuses (no right to it, not there) is not asked again.
const REFUSED_MS: u64 = 10 * 60_000;
/// What nobody asked for this long is forgotten.
const FORGOTTEN_MS: u64 = 6 * 60 * 60_000;
/// How many pull requests or issues, the last changed first, one answer says.
const PAGE: usize = 30;

#[derive(Clone)]
struct Answer {
    etag: String,
    body: Arc<Value>,
    at: u64,
}

/// A pull request as `gh pr view` said it.
struct Viewed {
    value: Arc<Value>,
    /// When it last changed, as that answer says it.
    updated_at: Option<String>,
    /// When it was read whole, and when it was last known not to have moved.
    read_at: u64,
    at: u64,
    /// What told its checks' state just before it was read.
    checks: Option<String>,
}

/// The pull request of a branch: its number, none without one, and the newest change of the
/// repository known then.
struct Branch {
    number: Option<u64>,
    newest: String,
    at: u64,
}

#[derive(Default)]
struct Kept {
    answers: HashMap<String, Answer>,
    refused: HashMap<String, u64>,
    pulls: HashMap<String, Viewed>,
    branches: HashMap<String, Branch>,
    signed_in_at: u64,
    /// One read of a thing at a time: those that come meanwhile are given what it read.
    turns: HashMap<String, Arc<tokio::sync::Mutex<()>>>,
}

static KEPT: std::sync::LazyLock<Lock<Kept>> =
    std::sync::LazyLock::new(|| Lock::named("GITHUB_KEPT", Kept::default()));

fn turn(key: &str) -> Arc<tokio::sync::Mutex<()>> {
    let mut kept = KEPT.lock().unwrap();
    // One nobody holds is only its name.
    if kept.turns.len() > 1000 {
        kept.turns.retain(|_, turn| Arc::strong_count(turn) > 1);
    }
    kept.turns.entry(key.to_owned()).or_default().clone()
}

/// A call of `gh` failed: the sign-in is checked again before the next one, unless the answer was
/// GitHub's about one thing.
pub(super) fn failed(stderr: &str) {
    if !stderr.contains("HTTP 304") && !super::not_found(stderr) {
        KEPT.lock().unwrap().signed_in_at = 0;
    }
}

/// Something was written on the forge, or the user wants it read now: what is kept is no longer fresh, and is asked again,
/// conditionally, by the next reader.
pub(crate) fn wrote() {
    let stale = now_ms().saturating_sub(FRESH_MS);
    let mut kept = KEPT.lock().unwrap();
    kept.answers
        .values_mut()
        .for_each(|answer| answer.at = answer.at.min(stale));
    kept.pulls
        .values_mut()
        .for_each(|pull| pull.at = pull.at.min(stale));
}

/// `forge::signed_in`, for the daemon's own reads: checked again only after a while or a failure,
/// each check being a request.
pub(crate) async fn signed_in() -> Result<(), String> {
    let turn = turn("auth");
    let _turn = turn.lock().await;
    let at = KEPT.lock().unwrap().signed_in_at;
    if at > 0 && now_ms().saturating_sub(at) < SIGNED_IN_MS {
        return Ok(());
    }
    super::signed_in().await?;
    KEPT.lock().unwrap().signed_in_at = now_ms();
    Ok(())
}

/// What `path` of GitHub's REST API answers, kept to what `jq` takes of it, with its `ETag`:
/// asked at most once in [`FRESH_MS`], and conditionally. None when it could not be read, which
/// the reader makes up for by the read it would have saved; the limit reached is an error.
async fn conditional(path: &str, jq: &str) -> Result<Option<Answer>, String> {
    let turn = turn(path);
    let _turn = turn.lock().await;
    let now = now_ms();
    let before = {
        let mut kept = KEPT.lock().unwrap();
        kept.refused.retain(|_, until| *until > now);
        kept.answers
            .retain(|_, answer| now.saturating_sub(answer.at) < FORGOTTEN_MS);
        if kept.refused.contains_key(path) {
            return Ok(None);
        }
        kept.answers.get(path).cloned()
    };
    if let Some(answer) = &before
        && now.saturating_sub(answer.at) < FRESH_MS
    {
        return Ok(before);
    }
    let condition = before
        .as_ref()
        .map(|answer| format!("If-None-Match: {}", answer.etag));
    let host = flottille_core::declared::GITHUB;
    let mut args = vec!["api", path, "-i", "--hostname", host, "--jq", jq];
    if let Some(condition) = &condition {
        args.extend(["-H", condition]);
    }
    let (worked, stdout, stderr) = match gh(&args).await {
        Ok(ran) => ran,
        Err(Gh::Failed(why)) if budget::is_reached(&why) => return Err(why),
        Err(_) => return Ok(None),
    };
    let (head, body) = parted(&stdout);
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or_default();
    let answer = match (status, before) {
        ("304", Some(before)) => {
            budget::unchanged();
            Answer { at: now, ..before }
        }
        _ if worked => {
            let etag = head.lines().find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("etag")
                    .then(|| value.trim().to_owned())
            });
            let (Some(etag), Ok(body)) = (etag, serde_json::from_str(body)) else {
                return Ok(None);
            };
            Answer {
                etag,
                body: Arc::new(body),
                at: now,
            }
        }
        _ => {
            if ["HTTP 403", "HTTP 404", "HTTP 422"]
                .iter()
                .any(|refusal| stderr.contains(refusal))
            {
                let mut kept = KEPT.lock().unwrap();
                kept.refused.insert(path.to_owned(), now + REFUSED_MS);
            }
            return Ok(None);
        }
    };
    let mut kept = KEPT.lock().unwrap();
    kept.answers.insert(path.to_owned(), answer.clone());
    Ok(Some(answer))
}

/// The head and the body of what `gh api -i` prints.
fn parted(printed: &str) -> (&str, &str) {
    ["\r\n\r\n", "\n\r\n", "\n\n"]
        .iter()
        .filter_map(|blank| Some((printed.find(blank)?, blank.len())))
        .min()
        .map_or((printed, ""), |(at, blank)| {
            (&printed[..at], &printed[at + blank..])
        })
}

/// The pull requests of the repository that changed last, the newest change first.
async fn newest_pulls(forge: &Forge) -> Result<Option<Answer>, String> {
    let path = format!(
        "repos/{}/pulls?state=all&sort=updated&direction=desc&per_page={PAGE}",
        forge.slug()
    );
    conditional(&path, "[.[] | {number, updated_at, head: .head.ref}]").await
}

/// What says whether anything of the repository's pull requests (`pull`) or issues (`ticket`)
/// changed: the same while nothing did.
pub(crate) async fn mark(forge: &Forge, kind: &str) -> Result<Option<String>, String> {
    let answer = match kind {
        "pull" => newest_pulls(forge).await?,
        _ => {
            let path = format!(
                "repos/{}/issues?state=all&sort=updated&direction=desc&per_page={PAGE}",
                forge.slug()
            );
            conditional(&path, "[.[] | {number, updated_at}]").await?
        }
    };
    Ok(answer.map(|answer| answer.etag))
}

/// What a reader knows of a pull request's last change.
pub(crate) enum Moved<'a> {
    /// It changed then, as GitHub says it.
    At(&'a str),
    /// Not since it was last read.
    No,
    Unknown,
}

impl Moved<'_> {
    pub(crate) fn at(updated_at: Option<&str>) -> Moved<'_> {
        updated_at.map_or(Moved::Unknown, Moved::At)
    }
}

/// What `gh pr view` says of the pull request `number`, for every reader: read again only when it
/// moved or its checks did.
pub(crate) async fn view(forge: &Forge, number: u64, moved: Moved<'_>) -> Result<Value, String> {
    let key = format!("{}#{number}", forge.slug());
    let turn = turn(&key);
    let _turn = turn.lock().await;
    let now = now_ms();
    // What is kept, when it did not move: with whether it is fresh, and its checks' last state.
    let known = {
        let mut kept = KEPT.lock().unwrap();
        kept.pulls
            .retain(|_, pull| now.saturating_sub(pull.at) < FORGOTTEN_MS);
        kept.pulls.get(&key).and_then(|pull| {
            let fresh = now.saturating_sub(pull.at) < FRESH_MS;
            let same = match moved {
                Moved::At(at) => pull.updated_at.as_deref().is_some_and(|known| at <= known),
                Moved::No => true,
                Moved::Unknown => fresh,
            };
            let whole = now.saturating_sub(pull.read_at) < WHOLE_MS;
            same.then(|| (pull.value.clone(), fresh, whole, pull.checks.clone()))
        })
    };
    let mut checks = None;
    if let Some((value, fresh, whole, before)) = known {
        if fresh {
            return Ok((*value).clone());
        }
        let pull = shown_as(number, &value)?;
        let open = matches!(pull.state, "open" | "draft");
        let running = pull.checks.iter().any(|(_, state)| *state == "pending");
        if open && let Some(commit) = &pull.head_commit {
            checks = checks_mark(forge, commit).await?;
        }
        // Checks start and end without the pull request moving. Where their state cannot be told
        // alone, it is read with the pull request while they run.
        let still = match &checks {
            Some(_) => checks == before,
            None => !running,
        };
        if still && (!open || (whole && pull.mergeable.is_some())) {
            if let Some(pull) = KEPT.lock().unwrap().pulls.get_mut(&key) {
                pull.at = now;
            }
            return Ok((*value).clone());
        }
    }
    let value = super::view(forge, number).await?;
    let asked = match moved {
        Moved::At(at) => Some(at),
        _ => None,
    };
    let pull = Viewed {
        updated_at: value["updatedAt"].as_str().or(asked).map(str::to_owned),
        value: Arc::new(value.clone()),
        read_at: now,
        at: now,
        checks,
    };
    KEPT.lock().unwrap().pulls.insert(key, pull);
    Ok(value)
}

/// What says whether the checks of `commit` moved: its check runs' and its statuses' answers.
/// None when they cannot tell: not read, or more check runs than one answer holds.
async fn checks_mark(forge: &Forge, commit: &str) -> Result<Option<String>, String> {
    const RUNS: u64 = 100;
    let of = format!("repos/{}/commits/{commit}", forge.slug());
    let runs = format!("{of}/check-runs?per_page={RUNS}");
    let statuses = format!("{of}/status?per_page={RUNS}");
    let (runs, statuses) = futures::join!(
        conditional(&runs, "{total: .total_count}"),
        conditional(&statuses, "{total: .total_count}")
    );
    Ok(match (runs?, statuses?) {
        (Some(runs), Some(statuses))
            if [&runs, &statuses].iter().all(|said| {
                said.body["total"]
                    .as_u64()
                    .is_some_and(|total| total <= RUNS)
            }) =>
        {
            Some(format!("{} {}", runs.etag, statuses.etag))
        }
        _ => None,
    })
}

/// The pull request of `branch`, the newest when there are several, as every reader shares it.
pub(super) async fn pull_of(forge: &Forge, branch: &str) -> Result<Option<Pull>, String> {
    let Some(page) = newest_pulls(forge).await? else {
        return super::pull_of(forge, branch).await;
    };
    let rows: Vec<&Value> = page.body.as_array().into_iter().flatten().collect();
    let updated = |row: &Value| row["updated_at"].as_str().unwrap_or_default().to_owned();
    let newest = rows.first().map(|row| updated(row)).unwrap_or_default();
    let key = format!("{} {branch}", forge.slug());
    // Whether the page says everything that changed since the branch was last looked at: else its
    // pull request may have been made or changed, and pushed off the page since.
    let known = {
        let mut kept = KEPT.lock().unwrap();
        kept.branches
            .retain(|_, branch| now_ms().saturating_sub(branch.at) < FORGOTTEN_MS);
        kept.branches
            .get(&key)
            .filter(|known| {
                rows.len() < PAGE || rows.last().is_some_and(|row| updated(row) < known.newest)
            })
            .map(|known| known.number)
    };
    let on_page = rows
        .iter()
        .filter(|row| row["head"] == branch)
        .filter_map(|row| row["number"].as_u64())
        .max();
    let number = match known {
        // One made since is on the page.
        Some(number) => number.max(on_page),
        None => number_of(forge, branch).await?,
    };
    let pull = match number {
        None => None,
        Some(number) => {
            let row = rows.iter().find(|row| row["number"] == number);
            let moved = match row {
                Some(row) => Moved::at(row["updated_at"].as_str()),
                None if known.is_some() => Moved::No,
                None => Moved::Unknown,
            };
            Some(shown_as(number, &view(forge, number, moved).await?)?)
        }
    };
    let looked = Branch {
        number,
        newest,
        at: now_ms(),
    };
    KEPT.lock().unwrap().branches.insert(key, looked);
    Ok(pull)
}

/// The run `run` of the repository as `gh run view --json` says it, its jobs left out while it
/// goes on. None when its state could not be read alone.
pub(super) async fn run_of(forge: &Forge, run: u64) -> Result<Option<Value>, String> {
    let path = format!("repos/{}/actions/runs/{run}", forge.slug());
    let said = conditional(&path, "{status, conclusion}").await?;
    Ok(said
        .map(|said| json!({"status": said.body["status"]}))
        .filter(|said| said["status"].as_str().is_some_and(|s| s != "completed")))
}

/// The newest `count` runs of the repository's workflows, on `branch` when one is named. The REST
/// answer says each run's head repository, which `gh run list` does not.
pub(crate) async fn runs_of(
    forge: &Forge,
    branch: Option<&str>,
    count: &str,
) -> Option<Arc<Value>> {
    let mut path = format!("repos/{}/actions/runs?per_page={count}", forge.slug());
    if let Some(branch) = branch {
        let branch: String = url::form_urlencoded::byte_serialize(branch.as_bytes()).collect();
        path.push_str(&format!("&branch={branch}"));
    }
    let jq = "{workflow_runs: [.workflow_runs[] | {id, name, path, status, conclusion, event, \
              head_branch, display_title, html_url, \
              head_repository: {full_name: .head_repository.full_name}}]}";
    conditional(&path, jq).await.ok()?.map(|said| said.body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_gh_prints_with_its_head_is_parted_whatever_ends_its_lines() {
        // As gh 2.106 prints them: the lines of the head end with `\n` or `\r\n`, the head with
        // `\r\n`.
        for (printed, body) in [
            ("HTTP/2.0 200 OK\r\nEtag: \"a\"\r\n\r\n[1]\n", "[1]\n"),
            ("HTTP/2.0 200 OK\nEtag: \"a\"\r\n\r\n[1]\n", "[1]\n"),
            ("HTTP/2.0 200 OK\nEtag: \"a\"\n\r\n[1]\n", "[1]\n"),
            ("HTTP/2.0 304 Not Modified\nEtag: \"a\"\n\r\n", ""),
        ] {
            let (head, rest) = parted(printed);
            assert!(head.ends_with("Etag: \"a\""), "{head:?}");
            assert_eq!(rest, body, "{printed:?}");
        }
    }
}
