//! Where a session an agent launches starts (`docs/tools.md`, "Where a session starts"): said by
//! the agent in `base`, each time, for each repository of the workspace made for it. One rule for
//! this machine and another: the same argument, the same words.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use flottille_core::project::{Project, Repository};
use flottille_core::workspace::{Action, Step, StepState, Worktree};
use flottille_link::LaunchStart;
use serde_json::Value;

use crate::daemon::Daemon;
use crate::git::bundle::{self, Snapshot};
use crate::git::{self, Class};
use crate::mcp::Outcome;
use crate::projects::Failure;
use crate::travel::Snapshots;
use crate::workspaces::{self, BaseChoice};

/// The two starts that are no branch's name: git takes no name with a space.
const BASE_BRANCH: &str = "base branch";
const AS_IT_IS: &str = "as it is";

/// How long what a checkout is on may take to be read for a refusal: past it, it is not said.
const STANDS: Duration = Duration::from_secs(2);

/// The checkouts a refusal says the state of, at most.
const MOST_SAID: usize = 5;

/// What a text that sends an agent to a launch says of where its session starts.
pub const SAY_IT: &str = "base says where a session starts: \"base branch\", \"as it is\" or a \
    branch's name";

/// Why a branch a session goes on from is not at its base.
const RESUMED: &str = "its branch was there already: it goes on from it";

#[derive(Clone, Debug, PartialEq, Eq)]
enum Start {
    /// The base rule of the repository, fetched.
    BaseBranch,
    /// The launcher's place, or the project's main checkout, with its uncommitted work.
    AsItIs,
    /// A branch, fetched.
    Branch(String),
}

impl Start {
    fn of(word: &str) -> Start {
        let word = word.trim();
        match word {
            _ if word.eq_ignore_ascii_case(BASE_BRANCH) => Start::BaseBranch,
            _ if word.eq_ignore_ascii_case(AS_IT_IS) => Start::AsItIs,
            branch => Start::Branch(branch.to_owned()),
        }
    }
}

/// A repository of the workspace made for a session, and where it starts.
struct One {
    repository: Repository,
    start: Start,
    /// The checkout it is taken from: the launcher's place, or the project's main checkout.
    folder: PathBuf,
    /// Where its branch is already, when the launch names one that is there: its commit, and whether
    /// it is only as last fetched.
    there: Option<(String, bool)>,
}

/// The branch a session works on.
struct Branch {
    name: String,
    /// By the launch, not made of a name of its: one named is gone on with when it is there.
    named: bool,
}

/// Where a session starts, as its launcher chose it.
pub struct Chosen {
    each: Vec<One>,
    /// What "as it is" is a copy of, in words.
    place: String,
    /// `None` when it keeps the place's own, on another machine, or when what checks the workspace's
    /// name refuses it.
    branch: Option<Branch>,
}

fn refused(text: impl Into<String>) -> Outcome {
    Outcome::Refused(text.into())
}

fn failed(failure: Failure) -> Outcome {
    refused(format!("refused: {}", failure.message))
}

/// What a launch that does not say where its session starts is refused with. `place` is what "as it
/// is" would take, `goes_on` the work it is for.
fn choices(place: &str, goes_on: &str) -> String {
    format!(
        "say in base where the session's new workspace starts: \"{BASE_BRANCH}\", the project's \
         base branch as its remote has it, fetched now, for work of its own; \"{AS_IT_IS}\", \
         {place}, its commit and its uncommitted changes, for work that goes on from {goes_on}; or \
         the name of a branch, as its remote has it, for work built on that branch"
    )
}

/// The choices of an agent whose place is the one copied.
fn own_choices() -> String {
    choices("your place as it is", "yours")
}

/// The choices of a bot, or of a session in another project: neither has a place there. `now` is
/// what that checkout is on, when it is known.
fn checkout_choices(project: &str, now: Option<&str>) -> String {
    let now = now.map(|now| format!(" (now {now})")).unwrap_or_default();
    choices(
        &format!("the main checkout of {project} as it is{now}"),
        "what is there",
    )
}

/// Where the session the call `args` of `agent_launch` of `agent` starts, whose own place is
/// `own` (its project and its workspace): `None` when there is nothing to choose, as for a child
/// or in a place that exists; the refusal of one that does not say it. A project that cannot be
/// read is refused by what reads it next.
///
/// A launch another machine sent without its `chosen` is one of a released version, which knows no
/// choice: it starts from the base rule, as it does there.
pub async fn chosen(
    daemon: &Daemon,
    agent: &str,
    own: (&str, Option<&str>),
    args: &Value,
) -> Result<Option<Chosen>, Outcome> {
    let machine = !args["machine"].is_null();
    if !crate::tree::starts_session(args) || !(machine || args["new_workspace"].is_string()) {
        return Ok(None);
    }
    let named = args["project"]
        .as_str()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(own.0);
    let Ok(project) = crate::projects::load_project(daemon, named) else {
        return Ok(None);
    };
    let placed = project.name == own.0 && !crate::bots::acts_as_bot(daemon, agent);
    let workspace = own.1.filter(|_| placed);
    let place = crate::launches::place_of(daemon, workspace, &project)?;
    let taken: Vec<String> = match machine {
        true => place.iter().map(|(path, _)| path.clone()).collect(),
        false => {
            let asked: Option<Vec<String>> =
                serde_json::from_value(args["repositories"].clone()).unwrap_or_default();
            workspaces::taken_repositories(&project, asked.as_deref()).map_err(failed)?
        }
    };
    let base: Option<BaseChoice> = serde_json::from_value(args["base"].clone()).unwrap_or_default();
    let before = crate::across::is_stand_in(agent) && args["launch"]["chosen"] != true;
    let mut words: BTreeMap<String, String> = match base {
        Some(BaseChoice::Every(word)) => taken
            .iter()
            .map(|path| (path.clone(), word.clone()))
            .collect(),
        Some(BaseChoice::Each(each)) => each,
        None => BTreeMap::new(),
    };
    if let Some(unknown) = words
        .keys()
        .find(|path| !project.repositories.iter().any(|r| &r.path == *path))
    {
        let all: Vec<&str> = project
            .repositories
            .iter()
            .map(|r| r.path.as_str())
            .collect();
        return Err(refused(format!(
            "refused: {unknown} is not a repository of project {}: its repositories are {}",
            project.name,
            all.join(", ")
        )));
    }
    if let Some(other) = words.keys().find(|path| !taken.contains(path)) {
        return Err(refused(format!(
            "refused: a base is chosen for {other}, which the workspace does not take"
        )));
    }
    let unsaid: Vec<&str> = taken
        .iter()
        .filter(|path| !words.contains_key(*path))
        .map(String::as_str)
        .collect();
    if !unsaid.is_empty() && !before {
        let choices = match placed {
            true => own_choices(),
            false => checkout_choices(&project.name, stand(&project, &place).await.as_deref()),
        };
        return Err(refused(match words.is_empty() {
            true => format!("refused: {choices}"),
            false => format!(
                "refused: base says nothing of {}: for each repository the workspace takes, \
                 {choices}",
                unsaid.join(", ")
            ),
        }));
    }
    let starts: BTreeMap<String, Start> = taken
        .iter()
        .map(|path| {
            let word = words.remove(path);
            (
                path.clone(),
                word.map_or(Start::BaseBranch, |word| Start::of(&word)),
            )
        })
        .collect();
    let whole = starts.values().all(|start| *start == Start::AsItIs);
    let branch = branch_of(daemon, &project, args, whole);
    let mut each = Vec::new();
    for (path, start) in taken
        .into_iter()
        .map(|path| (path.clone(), starts[&path].clone()))
    {
        let main = workspaces::main_checkout(&project.folder, &path);
        let folder = place
            .iter()
            .find(|(at, _)| *at == path)
            .map(|(_, folder)| folder.clone());
        let folder = match (folder, &start) {
            (None, Start::AsItIs) => {
                return Err(refused(format!(
                    "refused: your place has no repository {path} to start from as it is: name in \
                     base \"{BASE_BRANCH}\" or a branch for it"
                )));
            }
            (folder, _) => folder.unwrap_or_else(|| main.clone()),
        };
        if let Start::Branch(branch) = &start {
            workspaces::check_branch(&main, branch)
                .await
                .map_err(failed)?;
        }
        if start == Start::AsItIs {
            bundle::standing(&folder)
                .await
                .map_err(|why| refused(format!("refused: {why}")))?;
        }
        let repository = project
            .repositories
            .iter()
            .find(|r| r.path == path)
            .expect("a repository taken is the project's")
            .clone();
        let there = match &branch {
            Some(branch) => known(&main, &repository, branch, &start, machine)
                .await
                .map_err(failed)?,
            None => None,
        };
        each.push(One {
            repository,
            start,
            folder,
            there,
        });
    }
    // Here, the card of the workspace says it.
    if machine
        && let Some(Branch { name, .. }) = &branch
        && let Some(why) = project.branch_refusal(name)
        && each.iter().all(|one| one.there.is_none())
    {
        return Err(refused(format!("refused: {why}: give a branch that does")));
    }
    Ok(Some(Chosen {
        each,
        place: match placed {
            true => "this agent's place".to_owned(),
            false => format!("the main checkout of {}", project.name),
        },
        branch,
    }))
}

/// The branch the session of the call `args` works on: the one it names, or the project's own for
/// the workspace's name, for its title on another machine. `None` for a place taken whole to another
/// machine, which keeps its own, and for a workspace whose name is refused by what checks it.
fn branch_of(daemon: &Daemon, project: &Project, args: &Value, whole: bool) -> Option<Branch> {
    let made = match args["new_workspace"].as_str() {
        Some(name) => {
            let taken = || daemon.read(|store| store.workspace(&project.name, name));
            let fits = flottille_core::project::valid_name(name)
                && flottille_core::workspace::reserved(name).is_none()
                && matches!(taken(), Ok(None));
            if !fits {
                return None;
            }
            name.to_owned()
        }
        None => {
            let title = args["title"].as_str().unwrap_or_default();
            let mut name = flottille_core::project::slug(title);
            name.truncate(48);
            match name.trim_end_matches('-') {
                "" => "session".to_owned(),
                name => name.to_owned(),
            }
        }
    };
    match args["branch"].as_str() {
        Some(name) => Some(Branch {
            name: name.to_owned(),
            named: true,
        }),
        None if whole && args["new_workspace"].is_null() => None,
        None => Some(Branch {
            name: project.default_branch(&made),
            named: false,
        }),
    }
}

/// Where `branch` is in the repository at `main`, as is known without its remote, when the launch
/// goes on with it; what is already known to be refused of it is refused.
async fn known(
    main: &Path,
    repository: &Repository,
    branch: &Branch,
    start: &Start,
    machine: bool,
) -> Result<Option<(String, bool)>, Failure> {
    let (path, name) = (&repository.path, &branch.name);
    workspaces::check_branch(main, name).await?;
    workspaces::refuse_taken(main, path, name, branch.named).await?;
    if !branch.named {
        return Ok(None);
    }
    let local = workspaces::commit_of(main, &format!("refs/heads/{name}")).await?;
    let there = match local {
        Some(commit) => Some((commit, false)),
        None => {
            let tracked = format!("refs/remotes/{}/{name}", repository.remote);
            let commit = workspaces::commit_of(main, &tracked).await?;
            commit.map(|commit| (commit, true))
        }
    };
    if there.is_some() && *start == Start::AsItIs {
        return Err(Failure::refused(workspaces::there_already(name, path)));
    }
    // A copy on another machine takes it from no checkout.
    if !machine {
        workspaces::refuse_checked_out(main, path, name).await?;
    }
    Ok(there)
}

/// The arguments `args` of a launch in the project `project` of the machine `machine`, of a
/// released version that knows no choice, as it takes them: what it does unsaid is left out, and
/// what it cannot do refused here. `remotes` are those it lists of that project, none when it says
/// none. What is to be added to its answer: that it starts by itself what `base` may leave out.
pub fn before(
    args: &mut Value,
    project: &str,
    machine: &str,
    remotes: &[String],
) -> Result<Option<String>, Outcome> {
    if !crate::tree::starts_session(args) || !args["new_workspace"].is_string() {
        return Ok(None);
    }
    let unsaid = || refused(format!("refused: {}", checkout_choices(project, None)));
    let named: Option<Vec<String>> =
        serde_json::from_value(args["repositories"].clone()).unwrap_or_default();
    let mut note = None;
    let word = |word: &str| match Start::of(word) {
        Start::BaseBranch => Ok(None),
        Start::Branch(branch) => Ok(Some(branch)),
        Start::AsItIs => Err(refused(format!(
            "refused: {machine} runs an older Flottille, which makes a workspace of a branch \
             alone: give in base \"{BASE_BRANCH}\" or a branch's name, or update {machine}"
        ))),
    };
    let base = match serde_json::from_value(args["base"].clone()).unwrap_or_default() {
        None => return Err(unsaid()),
        Some(BaseChoice::Each(each)) if each.is_empty() => return Err(unsaid()),
        Some(BaseChoice::Every(all)) => word(&all)?.map(Value::from),
        Some(BaseChoice::Each(each)) => {
            // Each remote is a repository at least. Which has which is not said.
            let left_out = match &named {
                Some(named) => named.iter().any(|path| !each.contains_key(path)),
                None => remotes.len() > each.len(),
            };
            if left_out {
                return Err(refused(format!(
                    "refused: base leaves out a repository of {project} on {machine}: for each \
                     repository the workspace takes, {}",
                    checkout_choices(project, None)
                )));
            }
            if named.is_none() && remotes.is_empty() {
                note = Some(format!(
                    " {machine} runs an older Flottille and does not say the repositories of \
                     {project}: one that base leaves out starts from that machine's own base \
                     branch."
                ));
            }
            let mut left = serde_json::Map::new();
            for (path, said) in each {
                if let Some(branch) = word(&said)? {
                    left.insert(path, branch.into());
                }
            }
            (!left.is_empty()).then_some(Value::Object(left))
        }
    };
    if let Some(args) = args.as_object_mut() {
        match base {
            Some(base) => args.insert("base".to_owned(), base),
            None => args.remove("base"),
        };
    }
    Ok(note)
}

/// What the checkouts `place` of `project` are on, in words: `None` when it takes too long to say.
async fn stand(project: &Project, place: &[(String, PathBuf)]) -> Option<String> {
    let read = async {
        let mut all = Vec::new();
        for (path, folder) in place.iter().take(MOST_SAID) {
            let repository = project.repositories.iter().find(|r| &r.path == path)?;
            let on = stands(folder, repository).await?;
            all.push(match place.len() {
                1 => on,
                _ => format!("{path} {on}"),
            });
        }
        Some(all.join("; "))
    };
    tokio::time::timeout(STANDS, read).await.ok().flatten()
}

/// The branch the checkout `folder` of `repository` is on, and how far behind its base that is, as
/// last fetched: nothing is fetched.
async fn stands(folder: &Path, repository: &Repository) -> Option<String> {
    let on = read(folder, &["symbolic-ref", "--quiet", "--short", "HEAD"]).await?;
    for base in &repository.base {
        let tracked = format!("{}/{base}", repository.remote);
        let range = format!("HEAD..refs/remotes/{tracked}");
        if let Some(behind) = read(folder, &["rev-list", "--count", &range]).await {
            return Some(match behind.as_str() {
                "0" => format!("on {on}, up to date with {tracked} as last fetched"),
                "1" => format!("on {on}, 1 commit behind {tracked} as last fetched"),
                n => format!("on {on}, {n} commits behind {tracked} as last fetched"),
            });
        }
    }
    Some(format!("on {on}"))
}

/// What git says in `folder`, one line; `None` when it refuses.
async fn read(folder: &Path, args: &[&str]) -> Option<String> {
    let said = git::output(folder, args, Class::Read).await.ok()?;
    Some(said.trim().to_owned())
}

/// A commit as it is said.
fn short(commit: &str) -> &str {
    commit.get(..9).unwrap_or(commit)
}

/// `count` uncommitted files, or that git could not say it.
fn files(count: Option<u64>) -> String {
    match count {
        None => "uncommitted changes git could not list".to_owned(),
        Some(0) => "no uncommitted change".to_owned(),
        Some(1) => "1 uncommitted file".to_owned(),
        Some(n) => format!("{n} uncommitted files"),
    }
}

impl Chosen {
    /// The branches chosen by name, as `workspace.create` takes them.
    pub fn bases(&self) -> BTreeMap<String, String> {
        let named = self.each.iter().filter_map(|one| match &one.start {
            Start::Branch(branch) => Some((one.repository.path.clone(), branch.clone())),
            _ => None,
        });
        named.collect()
    }

    /// Where it starts, a sentence for each repository, for the card: as it is known before
    /// anything is fetched or taken.
    pub async fn says(&self) -> Vec<String> {
        let mut says = Vec::new();
        for one in &self.each {
            let path = &one.repository.path;
            let who = match self.each.len() {
                1 => "It".to_owned(),
                _ => format!("The repository {path}"),
            };
            let named = self.branch.as_ref().filter(|branch| branch.named);
            if let (Some(branch), Some((at, tracked))) = (named, &one.there) {
                let last = if *tracked { " as last fetched" } else { "" };
                says.push(format!(
                    "{who} goes on from the branch {}, which is there already, at {}{last}",
                    branch.name,
                    short(at)
                ));
                continue;
            }
            let from = match &one.start {
                Start::AsItIs => {
                    let on = stands(&one.folder, &one.repository).await;
                    let at = read(&one.folder, &["rev-parse", "--verify", "HEAD"]).await;
                    let status = [
                        "status",
                        "--porcelain",
                        "--no-renames",
                        "--untracked-files=all",
                    ];
                    let changed = read(&one.folder, &status).await;
                    format!(
                        "{} as it is once allowed: now {}, at {}, with {}",
                        self.place,
                        on.unwrap_or_else(|| "on no branch".to_owned()),
                        at.as_deref().map_or("no commit", short),
                        files(changed.map(|changed| changed.lines().count() as u64)),
                    )
                }
                Start::Branch(branch) => self::fetched(one, std::slice::from_ref(branch)).await,
                Start::BaseBranch => self::fetched(one, &one.repository.base).await,
            };
            // Whether the remote has a branch nobody here has is read when the workspace is made.
            let or = match (named, &one.start) {
                (Some(branch), Start::BaseBranch | Start::Branch(_)) => format!(
                    "; if {} has {} already, it goes on from it instead",
                    one.repository.remote, branch.name
                ),
                _ => String::new(),
            };
            says.push(format!("{who} starts from {from}{or}"));
        }
        says
    }

    /// The snapshots of the repositories that start as they are, by their paths, each with the
    /// uncommitted files it brings; those taken are let go when one cannot be.
    pub async fn taken(&self) -> Result<BTreeMap<String, (Snapshot, u64)>, String> {
        let mut taken = BTreeMap::new();
        if self.each.iter().all(|one| one.start != Start::AsItIs) {
            return Ok(taken);
        }
        let id = flottille_core::agent::new_id().map_err(|error| error.to_string())?;
        let mut snapshots = Snapshots::of(&id);
        for one in self.each.iter().filter(|one| one.start == Start::AsItIs) {
            let brought = async {
                let snapshot = snapshots.take(&one.folder).await?;
                let files = bundle::changed(&one.folder, &snapshot).await?;
                Ok::<_, String>((snapshot, files))
            };
            let brought = brought.await;
            match brought {
                Ok(brought) => taken.insert(one.repository.path.clone(), brought),
                Err(why) => {
                    snapshots.remove().await;
                    return Err(why);
                }
            };
        }
        // Each is let go by the worktree it is laid on, or by `let_go`.
        Ok(taken)
    }

    /// Lets go of the snapshots `taken`, whose workspace was not made.
    pub async fn let_go(&self, taken: &BTreeMap<String, (Snapshot, u64)>) {
        for one in &self.each {
            if let Some((snapshot, _)) = taken.get(&one.repository.path) {
                let _ = bundle::let_go(&one.folder, &snapshot.commit).await;
            }
        }
    }

    /// Where the workspace `made` started, `taken` brought into it.
    pub async fn began(
        &self,
        made: &Value,
        taken: &BTreeMap<String, (Snapshot, u64)>,
    ) -> Vec<LaunchStart> {
        let worktrees: Vec<Worktree> =
            serde_json::from_value(made["repositories"].clone()).unwrap_or_default();
        let steps: Vec<Step> = serde_json::from_value(made["steps"].clone()).unwrap_or_default();
        let mut began = Vec::new();
        for worktree in worktrees {
            let one = self
                .each
                .iter()
                .find(|one| one.repository.path == worktree.path);
            let resumed = worktree.resumed_branch.as_deref();
            let tip = match (one, resumed) {
                (Some(one), Some(branch)) => {
                    let of = format!("refs/heads/{branch}");
                    read(&one.folder, &["rev-parse", "--verify", &of]).await
                }
                _ => None,
            };
            // What was not laid did not come.
            let failed = steps.iter().find(|step| {
                step.action == Action::Worktree
                    && step.repository.as_ref() == Some(&worktree.path)
                    && step.state == StepState::Failed
            });
            let failed = failed.map(|step| {
                let why = step.failure.as_ref().map(|failure| failure.output.trim());
                let why = why.unwrap_or("no reason given");
                match worktree.brought {
                    Some(_) => format!("its uncommitted changes were not brought: {why}"),
                    None => format!("it could not be made: {why}"),
                }
            });
            began.push(LaunchStart {
                changes: match failed {
                    Some(_) => None,
                    None => taken.get(&worktree.path).map(|(_, files)| *files),
                },
                branch: resumed.unwrap_or(&worktree.base.branch).to_owned(),
                commit: tip.unwrap_or(worktree.base.commit),
                note: match (failed, resumed) {
                    (Some(failed), _) => Some(failed),
                    (None, Some(_)) => Some(RESUMED.to_owned()),
                    (None, None) => worktree.base.note,
                },
                path: worktree.path,
            });
        }
        began
    }

    /// The branch it works on; none when it keeps that of the place.
    pub fn branch(&self) -> Option<&str> {
        self.branch.as_ref().map(|branch| branch.name.as_str())
    }

    /// What of it goes to another machine, into `snapshots`, on its branch: what is fetched is fetched here, so that a machine that never
    /// saw the forge starts at its commit.
    pub async fn sent(
        &self,
        snapshots: &mut Snapshots,
        machine: &str,
    ) -> Result<Vec<LaunchStart>, String> {
        let unsent = |why: String| unsent(machine, &why);
        let mut starts = Vec::new();
        for one in &self.each {
            let (path, remote) = (&one.repository.path, &one.repository.remote);
            let there = match &self.branch {
                Some(Branch { name, named: true }) => workspaces::tip_of(&one.folder, remote, name)
                    .await
                    .map_err(|failure| failure.message)?
                    .map(|tip| (name.as_str(), tip)),
                _ => None,
            };
            let start = match (&one.start, there) {
                (Start::AsItIs, Some((branch, _))) => {
                    return Err(workspaces::there_already(branch, path));
                }
                (Start::AsItIs, None) => {
                    let snapshot = snapshots.take(&one.folder).await.map_err(unsent)?;
                    let files = bundle::changed(&one.folder, &snapshot).await?;
                    LaunchStart {
                        path: path.clone(),
                        branch: snapshot.branch,
                        commit: snapshot.head,
                        changes: Some(files),
                        note: None,
                    }
                }
                (_, Some((branch, tip))) => {
                    snapshots
                        .start(&one.folder, branch, &tip)
                        .await
                        .map_err(unsent)?;
                    LaunchStart {
                        path: path.clone(),
                        branch: branch.to_owned(),
                        commit: tip,
                        changes: None,
                        note: Some(RESUMED.to_owned()),
                    }
                }
                (start, None) => {
                    let chosen = match start {
                        Start::Branch(branch) => Some(branch.as_str()),
                        _ => None,
                    };
                    let base = workspaces::base_of(&one.folder, &one.repository, chosen, false)
                        .await
                        .map_err(|failure| failure.message)?;
                    let on = self.branch().unwrap_or(&base.branch);
                    snapshots
                        .start(&one.folder, on, &base.commit)
                        .await
                        .map_err(unsent)?;
                    LaunchStart {
                        path: path.clone(),
                        branch: base.branch,
                        commit: base.commit,
                        changes: None,
                        note: base.note,
                    }
                }
            };
            starts.push(start);
        }
        if let Some(branch) = self.branch() {
            snapshots.named(branch);
        }
        Ok(starts)
    }
}

/// What a launch on `machine` is told when its code cannot go there.
pub fn unsent(machine: &str, why: &str) -> String {
    format!("the code of your place could not be sent to {machine}: {why}")
}

/// The first branch of `rule` that `one` has, as its card says a start that will be fetched.
async fn fetched(one: &One, rule: &[String]) -> String {
    let remote = &one.repository.remote;
    for branch in rule {
        let of = format!("refs/remotes/{remote}/{branch}");
        if let Some(at) = read(&one.folder, &["rev-parse", "--verify", "--quiet", &of]).await {
            return format!(
                "{branch} as {remote} has it, fetched once allowed ({} as last fetched)",
                short(&at)
            );
        }
    }
    format!(
        "{} as {remote} has it, fetched once allowed",
        rule.join(" or ")
    )
}

/// Where a session started, in words that follow `from`: `dev at 1a2b3c4d5, fetched now`.
pub fn said(starts: &[LaunchStart]) -> String {
    let one = |start: &LaunchStart| {
        let at = format!("{} at {}", start.branch, short(&start.commit));
        match (start.changes, &start.note) {
            (Some(count), _) => format!("{at} as it was, with {}", files(Some(count))),
            (None, None) => format!("{at}, fetched now"),
            (None, Some(note)) => format!("{at} ({note})"),
        }
    };
    match starts {
        [start] => one(start),
        starts => {
            let each = starts.iter().map(|start| match start.path.as_str() {
                "." => format!("in the project folder, {}", one(start)),
                path => format!("in {path}, {}", one(start)),
            });
            each.collect::<Vec<_>>().join("; ")
        }
    }
}

/// Whether `starts` is a place as it was with uncommitted work, as a launch that says nothing of it
/// (a child's, or one of a released version) is.
pub fn copies(starts: &[LaunchStart]) -> bool {
    starts.iter().all(|start| start.changes.is_some())
        && (starts.is_empty() || starts.iter().any(|start| start.changes > Some(0)))
}

/// Why what another machine says of where its launch starts cannot be shown: it goes on a card.
pub fn unfit(starts: &[LaunchStart], repositories: &[String]) -> Option<String> {
    let fits = |start: &LaunchStart| {
        repositories.contains(&start.path)
            && start.branch.len() <= 255
            && crate::forge::branch_name(&start.branch)
            && (7..=64).contains(&start.commit.len())
            && start.commit.bytes().all(|b| b.is_ascii_hexdigit())
            && start.note.as_ref().is_none_or(|note| {
                note.chars().count() <= NOTE_CHARS && !note.contains(|c: char| c.is_control())
            })
    };
    let whole = starts.is_empty() || starts.len() == repositories.len();
    (!whole || !starts.iter().all(fits))
        .then(|| "what it says of where the session starts does not fit the launch".to_owned())
}

/// The longest note sent with a start, in characters.
const NOTE_CHARS: usize = 500;

/// `starts` as another machine takes them ([`unfit`]).
pub fn bounded(starts: &[LaunchStart]) -> Vec<LaunchStart> {
    let mut starts = starts.to_vec();
    for note in starts.iter_mut().filter_map(|start| start.note.as_mut()) {
        *note = note
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(NOTE_CHARS)
            .collect();
    }
    starts
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn launch(base: Value) -> Value {
        json!({"kind": "led", "title": "t", "brief": "b", "project": "site",
            "new_workspace": "w", "base": base})
    }

    #[test]
    fn a_machine_of_a_version_before_is_sent_a_start_it_knows() {
        // Its own rule is the project's base branch, fetched: left out.
        let mut args = launch(json!("base branch"));
        assert!(before(&mut args, "site", "server", &[]).is_ok());
        assert!(args.get("base").is_none(), "{args}");

        let mut args = launch(json!({"api": "base branch", "web": "develop"}));
        assert!(before(&mut args, "site", "server", &[]).is_ok());
        assert_eq!(args["base"], json!({"web": "develop"}));

        let mut args = launch(json!("as it is"));
        let Err(Outcome::Refused(why)) = before(&mut args, "site", "server", &[]) else {
            panic!("it cannot start as it is");
        };
        assert!(why.contains("server runs an older Flottille"), "{why}");

        let mut args = launch(Value::Null);
        let Err(Outcome::Refused(why)) = before(&mut args, "site", "server", &[]) else {
            panic!("it does not say where it starts");
        };
        assert_eq!(why, format!("refused: {}", checkout_choices("site", None)));
    }

    #[test]
    fn a_start_another_machine_says_is_shown_only_when_it_fits() {
        let start = |path: &str, commit: &str| LaunchStart {
            path: path.into(),
            branch: "dev".into(),
            commit: commit.into(),
            changes: None,
            note: None,
        };
        let repositories = [".".to_owned()];
        assert_eq!(unfit(&[], &repositories), None);
        assert_eq!(unfit(&[start(".", &"a".repeat(40))], &repositories), None);
        assert!(unfit(&[start("api", &"a".repeat(40))], &repositories).is_some());
        assert!(unfit(&[start(".", "not one")], &repositories).is_some());
    }

    #[test]
    fn a_base_that_leaves_a_repository_out_is_no_silent_start_on_a_version_before() {
        let sent = |base: Value, more: Value, remotes: &[&str]| {
            let mut args = launch(base);
            for (key, value) in more.as_object().unwrap() {
                args[key] = value.clone();
            }
            let remotes: Vec<String> = remotes.iter().map(|r| (*r).to_owned()).collect();
            match before(&mut args, "site", "server", &remotes) {
                Ok(note) => note.unwrap_or_default(),
                Err(Outcome::Refused(why)) => why,
                Err(_) => panic!("neither sent nor refused"),
            }
        };
        let choices = checkout_choices("site", None);
        assert_eq!(
            sent(json!({}), json!({}), &[]),
            format!("refused: {choices}")
        );
        // It lists two remotes, or the launch names two repositories: one is left out.
        let one = json!({"api": "develop"});
        for (more, remotes) in [
            (json!({}), &["h/api", "h/web"][..]),
            (json!({"repositories": ["api", "web"]}), &[]),
        ] {
            let why = sent(one.clone(), more, remotes);
            assert!(
                why.starts_with("refused: base leaves out a repository"),
                "{why}"
            );
            assert!(why.ends_with(&choices), "{why}");
        }
        // It says nothing of them: the answer says whose start the others take.
        let note = sent(one.clone(), json!({}), &[]);
        assert!(
            note.contains("starts from that machine's own base branch"),
            "{note}"
        );
        assert_eq!(sent(one, json!({}), &["h/api"]), "");
    }

    // Of the tests Linux alone has.
    #[cfg(target_os = "linux")]
    fn git(dir: &Path, args: &[&str]) -> String {
        let mut command = std::process::Command::new("git");
        command.arg("-C").arg(dir).args(args);
        for (name, value) in [
            ("GIT_CONFIG_GLOBAL", "/dev/null"),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_AUTHOR_NAME", "Ada"),
            ("GIT_AUTHOR_EMAIL", "ada@example.invalid"),
            ("GIT_COMMITTER_NAME", "Ada"),
            ("GIT_COMMITTER_EMAIL", "ada@example.invalid"),
        ] {
            command.env(name, value);
        }
        let output = command
            .env("HOME", crate::git::tests::home())
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    /// The place of a launch that starts as it is: a repository on `main` with one new file.
    // Of the tests Linux alone has.
    #[cfg(target_os = "linux")]
    fn as_it_is(dir: &Path) -> Chosen {
        git(dir, &["init", "--quiet", "--initial-branch=main"]);
        git(dir, &["commit", "--quiet", "--allow-empty", "-m", "first"]);
        std::fs::write(dir.join("new.txt"), "new\n").unwrap();
        let repository = json!({"path": ".", "base": ["main"]});
        Chosen {
            each: vec![One {
                repository: serde_json::from_value(repository).unwrap(),
                start: Start::AsItIs,
                folder: dir.to_owned(),
                there: None,
            }],
            place: "this agent's place".to_owned(),
            branch: None,
        }
    }

    // The daemon's own git is confined, and so refused elsewhere (`confine.rs`).
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_card_never_says_no_change_of_a_place_git_could_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let chosen = as_it_is(dir.path());
        let said = chosen.says().await.join(" ");
        assert!(said.ends_with("with 1 uncommitted file"), "{said}");

        std::fs::write(dir.path().join(".git/index"), "not an index").unwrap();

        let said = chosen.says().await.join(" ");
        assert!(
            said.ends_with("with uncommitted changes git could not list"),
            "{said}"
        );
    }

    // The daemon's own git is confined, and so refused elsewhere (`confine.rs`).
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn an_answer_says_brought_only_what_was_laid() {
        let dir = tempfile::tempdir().unwrap();
        let chosen = as_it_is(dir.path());
        let taken = chosen.taken().await.unwrap();
        let (snapshot, _) = &taken["."];
        let made = |state: &str, failure: Value| {
            json!({
                "repositories": [{"path": ".", "brought": snapshot.commit, "base": {
                    "branch": "main", "remote": "origin", "ref": "refs/heads/main",
                    "commit": snapshot.head, "fetched_now": false, "fetched_at": null}}],
                "steps": [{"position": 0, "repository": ".", "kind": "worktree",
                    "state": state, "failure": failure}]})
        };

        let laid = said(&chosen.began(&made("done", Value::Null), &taken).await);
        assert!(
            laid.ends_with("as it was, with 1 uncommitted file"),
            "{laid}"
        );

        let failure = json!({"doing": "git worktree add .", "output": "it has changes of its own"});
        let not = said(&chosen.began(&made("failed", failure), &taken).await);
        assert!(
            not.ends_with("(its uncommitted changes were not brought: it has changes of its own)"),
            "{not}"
        );
    }
}
