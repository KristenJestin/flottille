//! What the daemon keeps of GitHub for every reader of its own (`docs/forges.md`, "One read for
//! every reader"): the items' rounds of every project, the watched workspaces, the followed runs
//! and the routines. A thing is read again only when it moved, which conditional requests say:
//! `gh api -i` with the `ETag` of the last answer is answered "304 Not Modified" while nothing
//! changed, and that does not count against GitHub's limit. GraphQL, which `gh pr` uses, has no
//! such request: it is asked once a REST answer changed.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use flottille_core::store::now_ms;
use serde_json::{Value, json};

use super::{Forge, Gh, Pull, ask, budget, number_of, shown_as};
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
    /// The change it was read for, and when it changed as the answer said it.
    asked: Option<String>,
    said: Option<String>,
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
    /// The login `gh` was last signed in with: what is kept is what it may read.
    account: Option<String>,
    /// One read of a thing at a time: those that come meanwhile are given what it read.
    turns: HashMap<String, Arc<tokio::sync::Mutex<()>>>,
    /// The last failure of each read, and when it ended.
    failures: HashMap<String, (Instant, String)>,
}

static KEPT: std::sync::LazyLock<Lock<Kept>> =
    std::sync::LazyLock::new(|| Lock::named("GITHUB_KEPT", Kept::default()));

fn turn(key: &str) -> Arc<tokio::sync::Mutex<()>> {
    let mut kept = KEPT.lock().unwrap();
    // One nobody holds is only its name.
    if kept.turns.len() > 1000 {
        kept.turns.retain(|_, turn| Arc::strong_count(turn) > 1);
        kept.failures.clear();
    }
    kept.turns.entry(key.to_owned()).or_default().clone()
}

/// `read` of `key`, one at a time: `read` looks first at what is kept, so that those that waited
/// are given what the one before them read. They are given its failure too, when it ended while
/// they waited: a thing that fails is asked once for them all.
async fn in_turn<T>(key: &str, read: impl Future<Output = Result<T, String>>) -> Result<T, String> {
    let came = Instant::now();
    let turn = turn(key);
    let _turn = turn.lock().await;
    let failed = KEPT.lock().unwrap().failures.get(key).cloned();
    if let Some((_, why)) = failed.filter(|(at, _)| *at >= came) {
        return Err(why);
    }
    let read = Box::pin(read).await;
    let mut kept = KEPT.lock().unwrap();
    match &read {
        Ok(_) => kept.failures.remove(key),
        Err(why) => kept
            .failures
            .insert(key.to_owned(), (Instant::now(), why.clone())),
    };
    read
}

/// A call of `gh` failed: the sign-in is checked again before the next one, unless what it named
/// is not there.
pub(super) fn failed(stderr: &str) {
    if !super::not_found(stderr) {
        KEPT.lock().unwrap().signed_in_at = 0;
    }
}

/// `gh auth status` said, signed in, `said`: of another account than the last, nothing kept
/// holds, neither what it may read nor its limit.
pub(super) fn signed_in_as(said: &str) {
    let login = said
        .split_once(" account ")
        .and_then(|(_, rest)| rest.split_whitespace().next());
    let Some(login) = login else {
        return;
    };
    let before = KEPT.lock().unwrap().account.replace(login.to_owned());
    if before.is_some_and(|before| before != login) {
        another_account();
    }
}

/// How many times the account changed: who holds something back until a limit's reset compares it.
static ACCOUNTS: AtomicU64 = AtomicU64::new(0);

pub(super) fn accounts() -> u64 {
    ACCOUNTS.load(Ordering::SeqCst)
}

/// The sign-in of `gh` changed: a new one starts clean.
pub(crate) fn another_account() {
    ACCOUNTS.fetch_add(1, Ordering::SeqCst);
    let mut kept = KEPT.lock().unwrap();
    *kept = Kept {
        account: kept.account.take(),
        turns: std::mem::take(&mut kept.turns),
        ..Kept::default()
    };
    drop(kept);
    budget::another_account();
}

/// Something was written on the forge, or the user wants it read now: what is kept is no longer
/// fresh, and is asked again, conditionally, by the next reader.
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
/// each check being a request. Near the limit it is taken as it was.
pub(crate) async fn signed_in() -> Result<(), String> {
    in_turn("auth", async {
        let at = KEPT.lock().unwrap().signed_in_at;
        if at > 0 && (now_ms().saturating_sub(at) < SIGNED_IN_MS || budget::low()) {
            return Ok(());
        }
        super::signed_in().await?;
        KEPT.lock().unwrap().signed_in_at = now_ms();
        Ok(())
    })
    .await
}

/// What `path` of GitHub's REST API answers, kept to what `jq` takes of it, with its `ETag`:
/// asked at most once in [`FRESH_MS`], and conditionally. None when it could not be read, which
/// the reader makes up for by the read it would have saved; what waits for the limit is an error.
async fn conditional(path: &str, jq: &str) -> Result<Option<Answer>, String> {
    let read = in_turn(path, async {
        let now = now_ms();
        let before = {
            let mut kept = KEPT.lock().unwrap();
            kept.refused.retain(|_, until| *until > now);
            kept.answers
                .retain(|_, answer| now.saturating_sub(answer.at) < FORGOTTEN_MS);
            if kept.refused.contains_key(path) {
                return Err(UNREAD.to_owned());
            }
            kept.answers.get(path).cloned()
        };
        if let Some(answer) = &before
            && now.saturating_sub(answer.at) < FRESH_MS
        {
            return Ok(answer.clone());
        }
        let answer = asked(path, jq, before, now).await?;
        let mut kept = KEPT.lock().unwrap();
        kept.answers.insert(path.to_owned(), answer.clone());
        Ok(answer)
    })
    .await;
    match read {
        Ok(answer) => Ok(Some(answer)),
        Err(why) if budget::waits(&why) => Err(why),
        Err(_) => Ok(None),
    }
}

/// Why a conditional request gave nothing: its reader never says it.
const UNREAD: &str = "not read";

/// The conditional request itself. GitHub's answer is told by its status line, never by what `gh`
/// says of it: given a `--jq`, `gh` runs it on the empty body of a `304` and fails with
/// `unexpected end of JSON input`.
async fn asked(path: &str, jq: &str, before: Option<Answer>, now: u64) -> Result<Answer, String> {
    let condition = before
        .as_ref()
        .map(|answer| format!("If-None-Match: {}", answer.etag));
    let host = flottille_core::declared::GITHUB;
    let mut args = vec!["api", path, "-i", "--hostname", host, "--jq", jq];
    if let Some(condition) = &condition {
        args.extend(["-H", condition]);
    }
    // Free while nothing changed, one asked again never waits near the limit.
    let (_, stdout, stderr) = match Box::pin(ask(&args, before.is_some())).await {
        Ok(ran) => ran,
        Err(Gh::Failed(why)) if budget::waits(&why) => return Err(why),
        Err(_) => return Err(UNREAD.into()),
    };
    let (head, body) = parted(&stdout);
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or_default();
    budget::heard(head);
    match (status, before) {
        ("304", Some(before)) => {
            budget::unchanged();
            budget::answered();
            Ok(Answer { at: now, ..before })
        }
        ("200", _) => {
            budget::answered();
            match (budget::header(head, "etag"), serde_json::from_str(body)) {
                (Some(etag), Ok(body)) => Ok(Answer {
                    etag: etag.to_owned(),
                    body: Arc::new(body),
                    at: now,
                }),
                _ => Err(UNREAD.into()),
            }
        }
        ("403" | "429", _) if status == "429" || limits(head, &stderr) => {
            Err(budget::refused(ends(head, now), &stderr).await)
        }
        ("403" | "404" | "422", _) => {
            let mut kept = KEPT.lock().unwrap();
            kept.refused.insert(path.to_owned(), now + REFUSED_MS);
            Err(UNREAD.into())
        }
        _ => {
            failed(&stderr);
            Err(UNREAD.into())
        }
    }
}

/// Whether a refusal is GitHub's limit's: it says when to come back, that nothing is left, or so
/// in words.
fn limits(head: &str, stderr: &str) -> bool {
    budget::header(head, "retry-after").is_some()
        || budget::header(head, "x-ratelimit-remaining") == Some("0")
        || budget::says_limit(stderr)
}

/// When the limit a refusal is for ends, as its head says it: `Retry-After` first, as GitHub asks.
fn ends(head: &str, now: u64) -> Option<u64> {
    let number = |name: &str| budget::header(head, name)?.parse::<u64>().ok();
    if let Some(seconds) = number("retry-after") {
        return Some(now + seconds.max(1) * 1000);
    }
    let out = budget::header(head, "x-ratelimit-remaining") == Some("0");
    number("x-ratelimit-reset")
        .filter(|_| out)
        .map(|at| at * 1000)
        .filter(|at| *at > now)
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

/// What changed last in a repository's pull requests or issues, the newest change first.
pub(crate) struct Page {
    /// The same while nothing changed.
    pub etag: String,
    /// Each one's number and when it changed.
    pub rows: Vec<(u64, Option<String>)>,
    pub newest: String,
    /// When the oldest one said changed; none when every one is said.
    oldest: Option<String>,
}

impl Page {
    /// Whether it says everything that changed after `newest`, the newest change known.
    pub fn covers(&self, newest: &str) -> bool {
        self.oldest.as_deref().is_none_or(|oldest| oldest < newest)
    }
}

/// The repository's pull requests (`pull`) or issues (`ticket`) that changed last.
pub(crate) async fn page(forge: &Forge, kind: &str) -> Result<Option<Page>, String> {
    let answer = match kind {
        "pull" => newest_pulls(forge).await?,
        _ => {
            // GitHub lists the pull requests among the issues.
            let path = format!(
                "repos/{}/issues?state=all&sort=updated&direction=desc&per_page={PAGE}",
                forge.slug()
            );
            let jq = "[.[] | {number, updated_at, pull: (.pull_request != null)}]";
            conditional(&path, jq).await?
        }
    };
    Ok(answer.map(|answer| {
        let all: Vec<&Value> = answer.body.as_array().into_iter().flatten().collect();
        let at = |row: &&Value| row["updated_at"].as_str().map(str::to_owned);
        Page {
            newest: all.first().and_then(at).unwrap_or_default(),
            oldest: all
                .last()
                .filter(|_| all.len() >= PAGE)
                .map(|row| at(row).unwrap_or_default()),
            rows: all
                .iter()
                .filter(|row| row["pull"] != true)
                .filter_map(|row| Some((row["number"].as_u64()?, at(row))))
                .collect(),
            etag: answer.etag,
        }
    }))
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
    in_turn(&key, viewed(forge, number, moved, &key)).await
}

async fn viewed(forge: &Forge, number: u64, moved: Moved<'_>, key: &str) -> Result<Value, String> {
    let now = now_ms();
    // What is kept, when it did not move: with whether it is fresh, and its checks' last state.
    let known = {
        let mut kept = KEPT.lock().unwrap();
        kept.pulls
            .retain(|_, pull| now.saturating_sub(pull.at) < FORGOTTEN_MS);
        kept.pulls.get(key).and_then(|pull| {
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
    let asked = match moved {
        Moved::At(at) => Some(at.to_owned()),
        _ => None,
    };
    // Just read for this very change, by another reader: said as before or not, it is asked again
    // later, never twice at once.
    if let (None, Some(_)) = (&known, &asked)
        && let Some(pull) = KEPT.lock().unwrap().pulls.get(key)
        && pull.asked == asked
        && now.saturating_sub(pull.at) < FRESH_MS
    {
        return Ok((*pull.value).clone());
    }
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
        // Near the limit, what did not move is not read again.
        if still && (!open || budget::low() || (whole && pull.mergeable.is_some())) {
            if let Some(pull) = KEPT.lock().unwrap().pulls.get_mut(key) {
                pull.at = now;
            }
            return Ok((*value).clone());
        }
    }
    let before = KEPT
        .lock()
        .unwrap()
        .pulls
        .get(key)
        .map(|pull| (pull.read_at, pull.asked.clone(), pull.said.clone()));
    if let Some(why) = before.as_ref().and_then(|(at, ..)| budget::slows(*at)) {
        return Err(why);
    }
    let mut value = super::view(forge, number).await?;
    let said = value["updatedAt"].as_str().map(str::to_owned);
    // Read just after it moved, it may be said as it was before: it is read once more, and what is
    // said twice of the same change, some time apart, is what it is.
    let twice = before.is_some_and(|(at, before, was)| {
        before == asked && was == said && now.saturating_sub(at) >= FRESH_MS
    });
    if asked > said && (said.is_none() || twice) {
        value["updatedAt"] = json!(asked);
    }
    let pull = Viewed {
        updated_at: value["updatedAt"].as_str().map(str::to_owned),
        asked,
        said,
        value: Arc::new(value.clone()),
        read_at: now,
        at: now,
        checks,
    };
    KEPT.lock().unwrap().pulls.insert(key.to_owned(), pull);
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
    let key = format!("{} {branch}", forge.slug());
    in_turn(&key, branch_pull(forge, branch, &key)).await
}

async fn branch_pull(forge: &Forge, branch: &str, key: &str) -> Result<Option<Pull>, String> {
    let Some(page) = newest_pulls(forge).await? else {
        return super::pull_of(forge, branch).await;
    };
    let rows: Vec<&Value> = page.body.as_array().into_iter().flatten().collect();
    let updated = |row: &Value| row["updated_at"].as_str().unwrap_or_default().to_owned();
    let newest = rows.first().map(|row| updated(row)).unwrap_or_default();
    // Whether the page says everything that changed since the branch was last looked at: else its
    // pull request may have been made or changed, and pushed off the page since.
    let known = {
        let mut kept = KEPT.lock().unwrap();
        kept.branches
            .retain(|_, branch| now_ms().saturating_sub(branch.at) < FORGOTTEN_MS);
        kept.branches
            .get(key)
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
    KEPT.lock().unwrap().branches.insert(key.to_owned(), looked);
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

    #[tokio::test]
    async fn those_that_wait_on_a_read_that_fails_are_given_its_failure() {
        let first = in_turn("acme/api#12", async {
            tokio::task::yield_now().await;
            Err::<u8, _>("timed out".to_owned())
        });
        let second = in_turn("acme/api#12", async { panic!("asked a second time") });

        let (first, second): (_, Result<u8, String>) = futures::join!(first, second);

        assert_eq!(first, Err("timed out".to_owned()));
        assert_eq!(second, first);
        // One that comes after it asks again.
        assert_eq!(in_turn("acme/api#12", async { Ok(3) }).await, Ok(3));
    }

    #[test]
    fn a_refusal_ends_when_retry_after_says_it_does_else_at_the_reset() {
        let now = 1_000_000;
        let out = "HTTP/2.0 403 Forbidden\nX-Ratelimit-Remaining: 0\nX-Ratelimit-Reset: 5000";
        assert_eq!(ends(out, now), Some(5_000_000));
        assert_eq!(
            ends(&format!("{out}\nRetry-After: 90"), now),
            Some(now + 90_000)
        );
        // A refusal of one thing is not the limit's.
        let other = "HTTP/2.0 403 Forbidden\nX-Ratelimit-Remaining: 12\nX-Ratelimit-Reset: 5000";
        assert_eq!(ends(other, now), None);
        assert!(!limits(other, "gh: Resource not accessible (HTTP 403)"));
    }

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
