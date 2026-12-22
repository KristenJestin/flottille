//! The base of a stacked workspace (#1323, #1245, #1545; `docs/forges.md`, "A workspace's
//! base"): a workspace started from another ticket's branch, once that branch is merged and deleted
//! on the forge, goes where it went, else into the project's base branch. Only what the forge says
//! counts: the branch is gone from it, a merged pull request of that branch names where it went,
//! and the branches it has and its default one say what the project's base is. A pull request
//! moved onto another base (#2221), by `forge edit` or by hand on the forge, takes the workspace's
//! base with it, through the gate: out of the repository's base rule the user is asked.

use std::sync::Arc;

use serde_json::Value;

use super::{
    Forge, ForgeCall, bitbucket, branch_name, declared, declared_forge, gh_json, gh_text, masked,
    repositories_of, repository_rule, seen_of,
};
use crate::daemon::Daemon;
use crate::gate;
use crate::mcp::workspace_named;
use crate::place::Place;
use crate::{projects, workspaces};

/// Whether the forge has the branch: the error it answered with when it could not say.
pub(super) async fn has_branch(forge: &Forge, branch: &str) -> Result<bool, String> {
    let found = match forge {
        Forge::GitHub { .. } => {
            let path = format!("repos/{}/branches/{}", forge.slug(), encoded(branch));
            gh_text(&[
                "api",
                &path,
                "--hostname",
                declared::GITHUB,
                "--jq",
                ".name",
            ])
            .await
            .map(|_| ())
        }
        // A listing, not a read of the branch: its 404 is the repository's, never the branch's.
        Forge::Bitbucket { .. } if !bitbucket::cloud(forge) => {
            return bitbucket::dc_has_branch(forge, branch).await;
        }
        Forge::Bitbucket { .. } => bitbucket::branch_exists(forge, &encoded(branch)).await,
    };
    match found {
        Ok(()) => Ok(true),
        Err(why) if not_found(&why) => Ok(false),
        Err(why) => Err(why),
    }
}

/// Whether an error is the forge's own "not found": `gh` prints `Not Found (HTTP 404)`, `bkt`
/// `404 Not Found`. A bare `404` is not one: a branch named `fix/1404-x` is in the URL a dropped
/// call prints, and a branch name holds no space.
fn not_found(why: &str) -> bool {
    why.contains("HTTP 404") || why.contains("Not Found")
}

/// The base of the merged pull request of `branch`, from the repository itself.
async fn merged_into(forge: &Forge, branch: &str) -> Result<Option<String>, String> {
    match forge {
        Forge::GitHub { .. } => {
            let repo = forge.gh_repository();
            let listed = gh_json(&[
                "pr",
                "list",
                "-R",
                &repo,
                "--head",
                branch,
                "--state",
                "merged",
                "--json",
                "number,baseRefName,isCrossRepository",
                "--limit",
                "5",
            ])
            .await?;
            Ok(listed
                .as_array()
                .into_iter()
                .flatten()
                .find(|pull| pull["isCrossRepository"] == false)
                .and_then(|pull| pull["baseRefName"].as_str())
                .map(str::to_owned))
        }
        Forge::Bitbucket { .. } => bitbucket::merged_into(forge, branch).await,
    }
}

/// A branch name as a piece of a path: `%` is the only character a branch may have that a path
/// reads as its own (`branch_name` refuses `?` and `#`).
fn encoded(branch: &str) -> String {
    branch.replace('%', "%25")
}

/// Where a stacked base that is gone from the forge went, by its merged pull request: the base
/// that pull request went into, once the forge confirms it has that branch (a branch name used
/// again can have an old pull request into a base that is gone too).
async fn successor(forge: &Forge, base: &str) -> Option<String> {
    let to = merged_into(forge, base)
        .await
        .ok()
        .flatten()
        .filter(|to| branch_name(to) && to != base)?;
    (has_branch(forge, &to).await == Ok(true)).then_some(to)
}

/// The branch the repository on the forge names as its default; none when it could not say.
async fn default_branch(forge: &Forge) -> Option<String> {
    match forge {
        Forge::GitHub { .. } => {
            let path = format!("repos/{}", forge.slug());
            gh_text(&[
                "api",
                &path,
                "--hostname",
                declared::GITHUB,
                "--jq",
                ".default_branch",
            ])
            .await
            .ok()
            .map(|said| said.trim().to_owned())
        }
        Forge::Bitbucket { .. } => bitbucket::default_branch(forge).await,
    }
}

/// Where a workspace's base went, and how it is known.
pub(super) struct Moved {
    pub to: String,
    pub by: By,
}

/// What says where a gone base's pull requests go.
pub(super) enum By {
    /// A merged pull request of the base went there.
    Merged,
    /// The repository's base rule names it, in the project's settings.
    Rule,
    /// It is the repository's default branch on the forge.
    Default,
}

/// Where the workspace's `base` went, when it is gone from the forge: the base of its merged pull
/// request, else the first branch of the repository's own base rule the forge confirms it has,
/// else the forge's default branch. None while the base is there, or when the forge could not say:
/// an answer that is not a clear "not found" for the base and a clear "found" for where it went
/// moves nothing.
pub(super) async fn moved(forge: &Forge, base: &str, rule: &[String]) -> Option<Moved> {
    if has_branch(forge, base).await != Ok(false) {
        return None;
    }
    if let Some(to) = successor(forge, base).await {
        return Some(Moved { to, by: By::Merged });
    }
    for branch in rule {
        if has_branch(forge, branch).await == Ok(true) {
            return Some(Moved {
                to: branch.clone(),
                by: By::Rule,
            });
        }
    }
    let to = default_branch(forge)
        .await
        .filter(|to| branch_name(to) && to != base)?;
    (has_branch(forge, &to).await == Ok(true)).then_some(Moved {
        to,
        by: By::Default,
    })
}

/// Whether the workspace's stacked base `base` is gone from the forge and went to `to` (`moved`).
pub(super) async fn went_to(forge: &Forge, base: &str, to: &str, rule: &[String]) -> bool {
    !rule.iter().any(|branch| branch == base)
        && moved(forge, base, rule)
            .await
            .is_some_and(|moved| moved.to == to)
}

/// The base the open pull request of `branch`, from the repository itself, goes into when it is
/// not `base`. None when there is none, when there are several, or when the forge could not say.
pub(super) async fn elsewhere(forge: &Forge, branch: &str, base: &str) -> Option<String> {
    let bases: Vec<String> = match forge {
        Forge::GitHub { .. } => {
            let repo = forge.gh_repository();
            gh_json(&[
                "pr",
                "list",
                "-R",
                &repo,
                "--head",
                branch,
                "--state",
                "open",
                "--json",
                "number,isCrossRepository,baseRefName",
            ])
            .await
            .ok()?
            .as_array()?
            .iter()
            .filter(|pull| pull["isCrossRepository"] == false)
            .filter_map(|pull| pull["baseRefName"].as_str())
            .map(str::to_owned)
            .collect()
        }
        Forge::Bitbucket { .. } => bitbucket::open_into(forge, branch).await.ok()?,
    };
    match bases.as_slice() {
        [into] if into != base && branch_name(into) => Some(into.clone()),
        _ => None,
    }
}

/// How the workspace's base follows a pull request that goes into another, for the refusal of its
/// merge.
pub(super) fn way(number: u64, into: &str) -> String {
    format!(
        "; to have the workspace's base follow it, call forge edit with number {number} and base \
         {into} from the workspace, then merge: the user is asked once when {into} is not in the \
         repository's base rule"
    )
}

/// The move of a workspace's base a call of `forge` makes: an `edit` of the base of the
/// workspace's own pull request, or a `merge` of one moved on the forge.
struct Rebase {
    workspace: String,
    repository: String,
    from: String,
    to: String,
    rule: Vec<String>,
}

/// What `args` moves, read before the gate; none when it moves no base, when the write finds by
/// itself that it may (an `edit` onto a branch of the rule, a stacked base that is gone), or when
/// the forge could not say, which the write then answers.
async fn rebase(daemon: &Arc<Daemon>, place: &Place, args: &Value) -> Option<Rebase> {
    let asked: ForgeCall = serde_json::from_value(args.clone()).ok()?;
    let merges = match asked.action.as_str() {
        "merge" => true,
        "edit" if asked.base.is_some() && place.workspace.is_some() => false,
        _ => return None,
    };
    let name = workspace_named(daemon, place, asked.workspace.as_deref(), "forge").ok()?;
    let workspace = daemon
        .read(|store| store.workspace(&place.project, &name))
        .ok()??;
    let project = projects::load_project(daemon, &place.project).ok()?;
    let (workspace, heads) = workspaces::follow(daemon, workspace).await;
    let checkouts = repositories_of(&workspace, Some(&project));
    let at = match &asked.repository {
        Some(path) => checkouts.iter().position(|c| c.path == *path)?,
        None if checkouts.len() == 1 => 0,
        None => return None,
    };
    let path = &checkouts[at].path;
    let branch = workspaces::branches(&workspace, &heads).swap_remove(at);
    let from = workspace.repositories[at].base.branch.clone();
    let rule = repository_rule(&project, path);
    if let Some(to) = &asked.base
        && !merges
        && (*to == from || rule.contains(to))
    {
        return None;
    }
    let forge = declared_forge(&checkouts[at]).await.ok()?;
    let to = match asked.base {
        Some(to) if !merges => {
            let seen = seen_of(&forge, asked.number?).await.ok()?;
            (seen.own && seen.branch == branch).then_some(to)?
        }
        _ => elsewhere(&forge, &branch, &from).await?,
    };
    if went_to(&forge, &from, &to, &rule).await {
        return None;
    }
    Some(Rebase {
        workspace: workspace.name.clone(),
        repository: path.clone(),
        from,
        to,
        rule,
    })
}

/// Completes `ask`, the gate's of a call of `forge`, with the move of the workspace's base the
/// call makes: pinned, so that what is done is what was read, and the user's to decide when the
/// new base is not in the repository's base rule, the card saying both.
pub(crate) async fn rebased(
    daemon: &Arc<Daemon>,
    place: &Place,
    args: &Value,
    ask: &mut gate::Ask,
) {
    let Some(Rebase {
        workspace,
        repository,
        from,
        to,
        rule,
    }) = rebase(daemon, place, args).await
    else {
        return;
    };
    if !rule.contains(&to) {
        let why = format!(
            "it moves the base of {repository} in the workspace {workspace} from {} to {}, which \
             is not in the repository's base rule ({})",
            masked(&from),
            masked(&to),
            rule.join(", ")
        );
        ask.reasons.insert(0, why);
        ask.base += 1;
        ask.class = gate::Class::Base;
    }
    ask.pin = serde_json::to_string(&[repository, from, to]).ok();
}
