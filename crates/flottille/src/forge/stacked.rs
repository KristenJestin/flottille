//! The base of a stacked workspace (#1323, #1245, #1545; `docs/forges.md`, "A workspace's
//! base"): a workspace started from another ticket's branch, once that branch is merged and deleted
//! on the forge, goes where it went, else into the project's base branch. Only what the forge says
//! counts: the branch is gone from it, a merged pull request of that branch names where it went,
//! and the branches it has and its default one say what the project's base is. A pull request
//! moved onto another base (#2221), by `forge edit` or by hand on the forge, takes the workspace's
//! base with it, through the gate: out of the repository's base rule the user is asked.

use std::sync::Arc;

use flottille_core::workspace::Workspace;
use serde_json::Value;

use super::{
    Checkout, Forge, ForgeCall, NO_FORGE, bitbucket, branch_name, chosen, declared, declared_forge,
    edit_checked, gh_json, gh_text, masked, not_open, place_checkouts, repositories_of,
    repository_rule, seen_of, signed_in_to_write,
};
use crate::daemon::Daemon;
use crate::gate;
use crate::mcp::{Outcome, workspace_named};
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

/// An open pull request of a branch, as a merge picks it.
pub(super) struct OpenPull {
    pub number: u64,
    /// The branch it goes into.
    pub base: String,
    /// From the repository itself, not from a fork of it.
    pub own: bool,
}

/// The open pull requests of a branch.
pub(super) struct OpenPulls {
    /// Those a merge may take: the one the call names, when it names one.
    pulls: Vec<OpenPull>,
    /// The forge may hold older ones that were not read (Bitbucket's list).
    cut: bool,
    /// The one the call names, and the others of the branch.
    number: Option<u64>,
    others: Vec<u64>,
}

/// The open pull requests of `branch` in the repository or in any fork of it. `number` names the
/// one a merge takes, which may be too old for what Bitbucket lists.
pub(super) async fn open_pulls(
    forge: &Forge,
    branch: &str,
    number: Option<u64>,
) -> Result<OpenPulls, String> {
    if matches!(forge, Forge::Bitbucket { .. }) {
        return bitbucket::open_pulls(forge, branch, number).await;
    }
    let repo = forge.gh_repository();
    let listed = gh_json(&[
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
    .await?;
    let pulls = listed.as_array().into_iter().flatten().filter_map(|pull| {
        Some(OpenPull {
            number: pull["number"].as_u64()?,
            base: pull["baseRefName"].as_str().unwrap_or_default().to_owned(),
            own: pull["isCrossRepository"] == false,
        })
    });
    Ok(OpenPulls::of(pulls, false, number))
}

impl OpenPulls {
    pub(super) fn of(
        pulls: impl Iterator<Item = OpenPull>,
        cut: bool,
        number: Option<u64>,
    ) -> OpenPulls {
        let (pulls, others): (Vec<_>, Vec<_>) =
            pulls.partition(|pull| number.is_none_or(|number| pull.number == number));
        OpenPulls {
            pulls,
            cut,
            number,
            others: others.iter().map(|pull| pull.number).collect(),
        }
    }

    /// The repository's own pull request that goes into `base`.
    pub(super) fn going_into(&self, base: &str) -> Option<&OpenPull> {
        self.pulls.iter().find(|pull| pull.own && pull.base == base)
    }

    /// The repository's own pull request, when it is the only one.
    fn only(&self) -> Option<&OpenPull> {
        let mut own = self.pulls.iter().filter(|pull| pull.own);
        own.next().filter(|_| own.next().is_none())
    }

    /// Why none of them is merged into `base`, the workspace's, and how the base follows the pull
    /// request: onto the branch it goes into, or, when that one is the stacked base gone from the
    /// forge, where it went (`gone`: the base, and where).
    pub(super) fn refusal(
        &self,
        slug: &str,
        branch: &str,
        base: &str,
        gone: Option<(&str, &str)>,
    ) -> Outcome {
        let mut way = String::new();
        let first = self.pulls.iter().find(|pull| pull.own);
        let why = match first.or(self.pulls.first()) {
            None if !self.others.is_empty() => {
                let others: Vec<String> = self.others.iter().map(|n| format!("#{n}")).collect();
                format!(
                    "#{} is not an open pull request of {branch} in {slug}, which has {}",
                    self.number.unwrap_or_default(),
                    others.join(", ")
                )
            }
            None => {
                if self.cut && self.number.is_none() {
                    way = "; only the newest 50 open ones are read: name number for an older one"
                        .to_owned();
                }
                format!("{branch} has no open pull request in {slug}: open it first")
            }
            Some(pull) if !pull.own => format!(
                "the open pull request #{} of a branch {branch} in {slug} comes from a fork, not \
                 from the workspace's repository",
                pull.number
            ),
            Some(pull) => {
                let into = masked(&pull.base);
                let onto = match gone {
                    Some((base, went)) if pull.base == base => masked(went),
                    _ => into.clone(),
                };
                way = format!(
                    "; to have the workspace's base follow it, call forge edit with number {} and \
                     base {onto} from the workspace, then merge: the user is asked once when \
                     {onto} is not in the repository's base rule",
                    pull.number
                );
                format!(
                    "the open pull request #{} of {branch} in {slug} goes into {into}, not \
                     {base}, the workspace's base",
                    pull.number
                )
            }
        };
        Outcome::Refused(format!(
            "refused: {why}: only the pull request of the workspace's own branch into its base is \
             merged{way}"
        ))
    }
}

/// The repository of a workspace a call of `forge` writes to, and what it is there.
struct Target {
    workspace: Workspace,
    checkout: Checkout,
    branch: String,
    /// The workspace's base there.
    base: String,
    rule: Vec<String>,
}

/// The repository `path` of the workspace `name`, its only one when `path` is none.
async fn target(
    daemon: &Arc<Daemon>,
    place: &Place,
    name: &str,
    (action, path): (&str, Option<&str>),
) -> Result<Target, Outcome> {
    let workspace = match daemon.read(|store| store.workspace(&place.project, name)) {
        Ok(Some(workspace)) => workspace,
        Ok(None) => return Err(Outcome::Failed(format!("the workspace {name} is gone"))),
        Err(error) => return Err(Outcome::Failed(error.to_string())),
    };
    let project = projects::load_project(daemon, &place.project)
        .map_err(|failure| Outcome::Failed(failure.message))?;
    let (workspace, heads) = workspaces::follow(daemon, workspace).await;
    let checkouts = repositories_of(&workspace, Some(&project)).await;
    let checkout = chosen(checkouts, path, action, true)?.remove(0);
    let (base, branch) = workspace
        .repositories
        .iter()
        .zip(workspaces::branches(&workspace, &heads))
        .find(|(worktree, _)| worktree.path == checkout.path)
        .map(|(worktree, branch)| (worktree.base.branch.clone(), branch))
        .ok_or_else(|| Outcome::Failed(format!("{} is gone from {name}", checkout.path)))?;
    Ok(Target {
        branch,
        base,
        rule: repository_rule(&project, &checkout.path),
        checkout,
        workspace,
    })
}

/// The forge a write goes to, or its refusal.
async fn written_to(checkout: &Checkout) -> Result<Forge, Outcome> {
    let forge = declared_forge(checkout).await.map_err(|why| {
        Outcome::Refused(why.unwrap_or_else(|| {
            format!(
                "refused: {}: {NO_FORGE}; nothing was written: ask the user to set it",
                checkout.path
            )
        }))
    })?;
    if matches!(forge, Forge::GitHub { .. }) {
        signed_in_to_write().await.map_err(Outcome::Failed)?;
    }
    Ok(forge)
}

/// Reads on the forge, before the gate's `ask` reaches anyone, what a `merge` or an `edit` of a
/// base acts on. What cannot be done is refused there. A merge says the pull request and the
/// branch it goes into (`says`: the card and the judge). The workspace's base a pull request takes
/// with it is the user's to decide when the repository's base rule does not name it, the card
/// saying both. What was read is pinned, so that what is done is what was said.
pub(crate) async fn read_before(
    daemon: &Arc<Daemon>,
    place: &Place,
    args: &Value,
    ask: &mut gate::Ask,
    says: &mut Vec<String>,
) -> Result<(), Outcome> {
    // Arguments that cannot be read are the write's to refuse.
    let Ok(asked) = serde_json::from_value::<ForgeCall>(args.clone()) else {
        return Ok(());
    };
    match (asked.action.as_str(), asked.base.as_deref()) {
        ("merge", _) => before_merge(daemon, place, &asked, ask, says).await,
        ("edit", Some(base)) => before_edit(daemon, place, &asked, base, ask).await,
        _ => Ok(()),
    }
}

async fn before_merge(
    daemon: &Arc<Daemon>,
    place: &Place,
    asked: &ForgeCall,
    ask: &mut gate::Ask,
    says: &mut Vec<String>,
) -> Result<(), Outcome> {
    let name = workspace_named(daemon, place, asked.workspace.as_deref(), "forge")?;
    let on = target(daemon, place, &name, ("merge", asked.repository.as_deref())).await?;
    let forge = written_to(&on.checkout).await?;
    let open = open_pulls(&forge, &on.branch, asked.number)
        .await
        .map_err(Outcome::Failed)?;
    // Where the write would merge by itself: the workspace's base, or where a stacked one went.
    let went = match on.rule.contains(&on.base) {
        true => None,
        false => moved(&forge, &on.base, &on.rule).await,
    };
    let own = went.map_or(on.base.clone(), |moved| moved.to);
    let moved_by_hand = || open.only().filter(|pull| pull.base != on.base);
    let Some(pull) = open.going_into(&own).or_else(moved_by_hand) else {
        let gone = (own != on.base).then_some((on.base.as_str(), own.as_str()));
        return Err(open.refusal(&forge.slug(), &on.branch, &own, gone));
    };
    let mut said = format!("It merges #{} into {}", pull.number, masked(&pull.base));
    if pull.base != on.base {
        said.push_str(&format!(
            ", which the base of the workspace {} moves to, from {}",
            on.workspace.name,
            masked(&on.base)
        ));
    }
    says.insert(0, said);
    if pull.base != own {
        out_of_the_rule(&on, &pull.base, ask);
    }
    pin(&on, &pull.base, ask);
    Ok(())
}

async fn before_edit(
    daemon: &Arc<Daemon>,
    place: &Place,
    asked: &ForgeCall,
    to: &str,
    ask: &mut gate::Ask,
) -> Result<(), Outcome> {
    let Some(number) = asked.number else {
        return Err(Outcome::Refused(
            "refused: forge edit needs number, the pull request's: forge list lists them".into(),
        ));
    };
    let checkouts = place_checkouts(daemon, place).await?;
    let checkout = chosen(checkouts, asked.repository.as_deref(), "edit", true)?.remove(0);
    let forge = written_to(&checkout).await?;
    let seen = seen_of(&forge, number).await?;
    if seen.state != "open" {
        // Bitbucket's own word: declined, superseded.
        let state = match &forge {
            Forge::Bitbucket { .. } => bitbucket::state_now(&forge, number)
                .await
                .map(|(state, _)| state),
            Forge::GitHub { .. } => None,
        };
        return Err(not_open(number, &forge.slug(), state.unwrap_or(seen.state)));
    }
    if seen.base != to {
        edit_checked(&forge, asked).await?;
    }
    let Some(name) = place.workspace.as_deref().filter(|_| seen.own) else {
        return Ok(());
    };
    let on = target(daemon, place, name, ("edit", Some(&checkout.path))).await?;
    if seen.branch == on.branch
        && on.base != to
        && !on.rule.iter().any(|branch| branch == to)
        && !went_to(&forge, &on.base, to, &on.rule).await
    {
        out_of_the_rule(&on, to, ask);
        pin(&on, to, ask);
    }
    Ok(())
}

/// Makes the call the user's to decide when `to`, the base the workspace takes, is not in the
/// repository's base rule.
fn out_of_the_rule(on: &Target, to: &str, ask: &mut gate::Ask) {
    if on.rule.iter().any(|branch| branch == to) {
        return;
    }
    let why = format!(
        "it moves the base of {} in the workspace {} from {} to {}, which is not in the \
         repository's base rule ({})",
        on.checkout.path,
        on.workspace.name,
        masked(&on.base),
        masked(to),
        on.rule.join(", ")
    );
    ask.reasons.insert(0, why);
    ask.base += 1;
    ask.class = gate::Class::Base;
}

fn pin(on: &Target, to: &str, ask: &mut gate::Ask) {
    ask.pin = serde_json::to_string(&[on.checkout.path.as_str(), &on.base, to]).ok();
}
