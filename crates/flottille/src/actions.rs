//! What an agent does of what the window does (`docs/tools.md`, "The project"): the project's
//! tasks (`tasks`), skills (`skills`), commands (`commands`), setup (`setup`), settings
//! (`project`) and workspaces (`workspace`), always its own project. Reads run at once; every
//! write is a call to judge (a tracker's change is base, a line a task or a step sets is judged as
//! its run, `gate.rs`, and making a workspace ready as each setup step it plays, `mcp.rs`), and
//! its request says what it changes in words. No argument names another project: only the user
//! does that.

use std::collections::BTreeMap;
use std::sync::Arc;

use flottille_core::commands::{self, Command};
use flottille_core::declared::{ProjectTracker, RepositoryForge};
use flottille_core::params::TaskParam;
use flottille_core::project::{
    Down, OnFailure, Project, Ready, SetupStep, Skill, StepKind, Task, TaskUrl, TeardownStep, Then,
    check_restarts, check_skill, check_task,
};
use flottille_core::protocol;
use flottille_core::workspace::{Action, State, Step, StepState, Workspace};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

use crate::daemon::Daemon;
use crate::forge::write_target;
use crate::mcp::{Grant, Outcome, arguments, workspace_named};
use crate::place::{Place, Resolved};
use crate::projects::{self, Failure};
use crate::tree::Relation;
use crate::workspaces::{Checkouts, took_said};

/// The tools of this module.
pub const TOOLS: [&str; 6] = [
    "tasks",
    "skills",
    "commands",
    "setup",
    "project",
    "workspace",
];

/// The actions of a family of the project's entries, `skills` and `commands`.
const ACTIONS: &str = "list, show, add, edit and remove";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SkillsCall {
    action: String,
    name: Option<String>,
    description: Option<String>,
    path: Option<String>,
    text: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TasksCall {
    action: String,
    name: Option<String>,
    line: Option<String>,
    /// Left out: unchanged; `null`: at the top of the place.
    #[serde(default, deserialize_with = "present")]
    repository: Option<Option<String>>,
    serve: Option<bool>,
    check: Option<bool>,
    read_only: Option<bool>,
    ask_before_running: Option<bool>,
    restart_after_stop: Option<bool>,
    /// Left out: unchanged; `null`: removed.
    #[serde(default, deserialize_with = "present")]
    ready: Option<Option<Box<Ready>>>,
    /// Left out: unchanged; `null`: removed.
    #[serde(default, deserialize_with = "present")]
    down: Option<Option<Box<Down>>>,
    #[serde(default, deserialize_with = "present")]
    url: Option<Option<Box<TaskUrl>>>,
    /// The services it needs, all of them; left out: unchanged.
    needs: Option<Vec<String>>,
    /// Its parameters, all of them; left out: unchanged.
    params: Option<Vec<TaskParam>>,
    /// Left out: unchanged; `null`: removed.
    #[serde(default, deserialize_with = "present")]
    then: Option<Option<Box<Then>>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetupCall {
    action: String,
    number: Option<usize>,
    to: Option<usize>,
    /// A setup step, or a teardown step with `teardown`.
    step: Option<Value>,
    /// The call is about the teardown, the steps run when a workspace is removed.
    #[serde(default)]
    teardown: bool,
}

const TO_IS_MOVE_S: &str = "refused: setup edit takes no to: to is for move";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommandsCall {
    action: String,
    name: Option<String>,
    description: Option<String>,
    instructions: Option<String>,
    template: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectCall {
    action: String,
    repositories: Option<Vec<RepositorySetting>>,
    /// Left out: unchanged; `null`: removed.
    #[serde(default, deserialize_with = "present")]
    tracker: Option<Option<ProjectTracker>>,
    /// set_rules: the rules.
    text: Option<String>,
    /// set_rules: whether the project's agents get its rules alone.
    rules_alone: Option<bool>,
    /// set_about: About you's fields, as `about.set` takes them.
    name: Option<String>,
    pronouns: Option<String>,
    notes: Option<String>,
    /// set_about: the values of all machines (`about.share`), which the user's device signs on
    /// Allow, rather than this machine's own.
    all: Option<bool>,
    /// done: its days, whose, and whether the lines of a ticket come together.
    from: Option<String>,
    to: Option<String>,
    by: Option<String>,
    by_ticket: Option<bool>,
    /// done: read again what is kept of the period.
    fresh: Option<bool>,
    /// done, a bot's: one project of its scope. That of `rules` is taken off before
    /// (`bots::placed`).
    project: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkspaceCall {
    action: String,
    /// The workspace; for all but create, the agent's own when left out.
    name: Option<String>,
    repositories: Option<Vec<String>>,
    /// create: the branch, `<branch prefix>/<name>` when left out; an existing one is resumed.
    /// rename_branch: its new name.
    branch: Option<String>,
    /// link_ticket: `null` unlinks.
    #[serde(default, deserialize_with = "present")]
    ticket: Option<Option<String>>,
    /// rename_branch: only this repository's branch; every one of the workspace's when left out.
    repository: Option<String>,
    /// create: the branch the repositories start from in place of their base rule, one for every
    /// repository taken or one by path.
    base: Option<crate::workspaces::BaseChoice>,
    /// create: the labels of the setup steps to run; remove: of the teardown steps. Those checked
    /// by default when left out.
    steps: Option<Vec<String>>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RepositorySetting {
    path: String,
    /// Left out: kept; `null`: removed.
    #[serde(default, deserialize_with = "present")]
    forge: Option<Option<RepositoryForge>>,
    /// The base branches in order of preference; left out: unchanged.
    base: Option<Vec<String>>,
    /// The paths of the repositories it depends on, none for none; left out: unchanged.
    depends_on: Option<Vec<String>>,
}

impl RepositorySetting {
    /// What `project.set_settings` is given for it, where a forge left out is the one the project
    /// declares (the daemon removes the forge of a repository it is given none for), and the
    /// base branches and dependencies are checked by the daemon alone.
    fn declared(&self, project: &Project) -> protocol::RepositorySetting {
        let forge = match &self.forge {
            Some(forge) => forge.clone(),
            None => project
                .repositories
                .iter()
                .find(|r| r.path == self.path)
                .and_then(|r| r.forge.clone()),
        };
        protocol::RepositorySetting {
            path: self.path.clone(),
            forge,
            base: self.base.clone(),
            depends_on: self.depends_on.clone(),
            // An agent sets neither: the project's own settings, for the user (docs/projects.md).
            delete_branch_on_merge: None,
            remote: None,
        }
    }
}

/// A field given, `null` included.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(deserializer).map(Some)
}

/// The family of writes a call is, `None` for a read or a call that does not fit (the tool
/// refuses it). For the gate, which judges every write.
pub fn family(tool: &str, args: &Value) -> Option<&'static str> {
    match (tool, args["action"].as_str()?) {
        ("tasks", "add" | "edit" | "remove") => Some("tasks"),
        ("setup", "add" | "edit" | "remove" | "move") => Some("setup"),
        ("skills", "add" | "edit" | "remove") => Some("skills"),
        ("commands", "add" | "edit" | "remove") => Some("commands"),
        ("project", "set_settings") => Some("settings"),
        ("project", "set_rules") => Some("rules"),
        ("project", "set_about") => Some("about"),
        ("workspace", "create" | "prepare") => Some("workspace"),
        ("workspace", "link_ticket") => Some("ticket"),
        ("services", "add" | "edit" | "remove") => Some("services"),
        ("workspace", "rename_branch") => Some("branch"),
        ("routine", _) if crate::routine_tool::writes(args) => Some("routines"),
        _ => None,
    }
}

/// Why the gate holds a write of a family: what it does, as the window would.
pub fn asked(family: &str) -> String {
    match family {
        "tasks" => "it adds, changes or removes a task of the project",
        "setup" => "it changes the setup that prepares the project's new workspaces",
        "skills" => "it adds, changes or removes a skill of the project",
        "commands" => "it adds, changes or removes a command of the project",
        "rules" => "it changes how the project's agents are told to work",
        "about" => "it changes About you, which every agent started after it reads",
        "workspace" => {
            "it makes a workspace ready, playing setup steps that run without the gate, each \
             judged as its run"
        }
        "ticket" => "it links a workspace to a ticket, which its agents then read",
        "services" => {
            "it adds, changes or removes a service of the machine, which every project shares"
        }
        "branch" => "it renames the branch of a workspace, which its pull requests then follow",
        "routines" => {
            "it creates, changes, pauses, runs or removes a routine of the project, which starts \
             sessions by itself"
        }
        _ => "it changes the project's settings",
    }
    .into()
}

/// The command line a write sets, which runs later without the gate: a task's, or a setup step's
/// `run`. For the gate, which judges setting it as running it.
pub fn line_of<'a>(tool: &str, args: &'a Value) -> Option<&'a str> {
    match (tool, args["action"].as_str()?) {
        ("tasks", "add" | "edit") => args["line"].as_str(),
        ("setup", "add" | "edit") => args["step"]["run"].as_str(),
        ("services", "add" | "edit") => args["line"].as_str(),
        _ => None,
    }
}

/// What a write of a task or a setup step leaves to run later without the gate, as the run of
/// it will be: the task it runs (its name for a task or a task step, none for a `run` step),
/// with the line and the repository the run takes, and whether it runs in each repository.
pub struct Sets {
    pub name: Option<String>,
    pub task: Task,
    pub each: bool,
}

/// What a write sets to run, `None` for a call that sets nothing or does not fit (the tool
/// refuses it). For the gate, which judges setting it as running it.
pub fn sets(tasks: &BTreeMap<String, Task>, tool: &str, args: &Value) -> Option<Sets> {
    let action = args["action"].as_str()?;
    match (tool, action) {
        ("tasks", "add" | "edit") => {
            let call: TasksCall = serde_json::from_value(args.clone()).ok()?;
            let name = call.name.clone()?;
            let was = match action {
                "add" => Task {
                    line: call.line.clone()?,
                    repository: None,
                    serve: false,
                    check: false,
                    read_only: false,
                    ask_before_running: false,
                    restart_after_stop: false,
                    added_by: None,
                    then: None,
                    params: Box::default(),
                    down: None,
                    needs: Box::default(),
                    ready: None,
                    url: None,
                },
                _ => tasks.get(&name)?.clone(),
            };
            Some(Sets {
                name: Some(name),
                task: edited(&was, &call),
                each: false,
            })
        }
        ("setup", "add" | "edit") => {
            let step: SetupStep = match args["teardown"].as_bool().unwrap_or(false) {
                true => serde_json::from_value::<TeardownStep>(args["step"].clone())
                    .ok()?
                    .as_setup(),
                false => serde_json::from_value(args["step"].clone()).ok()?,
            };
            let (name, mut task) = match (&step.run, &step.task) {
                (Some(line), _) => (
                    None,
                    Task {
                        line: line.trim().to_owned(),
                        repository: None,
                        serve: false,
                        check: false,
                        read_only: false,
                        ask_before_running: false,
                        restart_after_stop: false,
                        added_by: None,
                        then: None,
                        params: Box::default(),
                        down: None,
                        needs: Box::default(),
                        ready: None,
                        url: None,
                    },
                ),
                (None, Some(name)) => (Some(name.clone()), tasks.get(name)?.clone()),
                (None, None) => return None,
            };
            // Where the setup plays it (`workspaces.rs`): the step's repository, else the
            // task's.
            if step.repository.is_some() {
                task.repository = step.repository.clone();
            }
            Some(Sets {
                name,
                task,
                each: step.for_each_repository,
            })
        }
        _ => None,
    }
}

/// The folders a run of what a write sets would start in, resolved in this place: a workspace
/// created later is laid out as the agent's own, or the project folder in `main`. None when it
/// names no repository of the project (the tool refuses it).
pub fn folders(place: &Place, sets: &Sets) -> Vec<Resolved> {
    if sets.each {
        return place
            .repositories
            .iter()
            .map(|(_, folder)| place.resolve(folder, "."))
            .collect();
    }
    place
        .base(sets.task.repository.as_deref())
        .map(|(_, base)| vec![place.resolve(base, ".")])
        .unwrap_or_default()
}

/// What a call does, as its card says it and as it is compared once the user allowed it.
#[derive(Debug)]
pub struct Card {
    /// The words the user reads, one sentence each.
    pub says: Vec<String>,
    /// What the user's answer holds to: what is done only while it still is so. The arguments of
    /// the call are frozen with its request, so what only says them again is not in it, nor a
    /// name (a session's title), nor how two sessions stand to each other, which the gate judges.
    pub does: Vec<String>,
    /// The digests of what the call runs that it names rather than writes (a task, a service, the
    /// tasks of a setup, with the services they need: `services::pin`), taken with its words and
    /// kept as its request's `digest` (a list, as `gate::Ask::pin`): the user's answer, or the
    /// judge's, holds to it.
    pub pin: Option<String>,
}

impl Card {
    /// Words that say the call's arguments, with the names of what they give by its id: nothing
    /// of them can change what the call does.
    pub fn of_arguments(says: Vec<String>) -> Card {
        Card {
            says,
            does: Vec::new(),
            pin: None,
        }
    }

    pub fn masked_with(self, masks: &crate::mcp::Masks) -> Card {
        let masked = |said: Vec<String>| -> Vec<String> {
            said.iter().map(|said| masks.text(said)).collect()
        };
        Card {
            says: masked(self.says),
            does: masked(self.does),
            pin: self.pin,
        }
    }
}

/// Words read from what the call acts on: each is held to (`compared`).
impl From<Vec<String>> for Card {
    fn from(says: Vec<String>) -> Card {
        Card {
            does: compared(&says)
                .into_iter()
                .map(std::borrow::Cow::into_owned)
                .collect(),
            says,
            pin: None,
        }
    }
}

/// A call checked before the gate is asked: what a write changes, in words (nothing for a read),
/// or the tool's refusal. A request shows these words, and is done only while what they say it
/// does still holds.
pub async fn prepared(
    daemon: &Arc<Daemon>,
    grant: &Grant,
    tool: &str,
    args: &Value,
) -> Result<Card, Outcome> {
    let mut card = match crate::mcp::launches_there(daemon, grant, tool, args) {
        // Said by the machine it is judged on.
        Some(_) => Card::of_arguments(Vec::new()),
        None => prepared_here(daemon, grant, tool, args).await?,
    };
    crate::bot_models::card(daemon, grant, tool, args, &mut card);
    Ok(card)
}

async fn prepared_here(
    daemon: &Arc<Daemon>,
    grant: &Grant,
    tool: &str,
    args: &Value,
) -> Result<Card, Outcome> {
    if let Some(says) = crate::across::says(daemon, grant, tool, args) {
        return Ok(Card::of_arguments(says));
    }
    match tool {
        "agent_launch" => launch_says(daemon, grant, args).await,
        "session_send" => session_says(daemon, grant, args).map(Card::of_arguments),
        "agent_stop" => crate::tree::stop_says(daemon, grant, args).await,
        "session_read" => crate::session_read::says(daemon, grant, args).map(Card::of_arguments),
        "workspace" => workspace_card(daemon, grant, args).await,
        _ => {
            // Taken before the words: one changed in between is asked again, never run.
            let named = crate::services::named(daemon, &grant.place, tool, args)
                .await
                .map_err(Outcome::Failed)?;
            let says = written_says(daemon, grant, tool, args).await?;
            Ok(match named {
                Some((said, pin)) => Card {
                    says: std::iter::once(said).chain(says).collect(),
                    does: Vec::new(),
                    pin: Some(json!(pin).to_string()),
                },
                None => Card::from(says),
            })
        }
    }
}

/// Whether a call names what it runs (`Card::pin`), `now` as it is now, and that is no longer what
/// was `read`.
pub fn renamed(read: Option<&str>, now: Option<&str>) -> bool {
    now.is_some() && !crate::services::same(&crate::gate::pinned(read), &crate::gate::pinned(now))
}

/// What a call whose card has a `pin` names, in words, for who is told that it changed.
pub fn names(tool: &str, args: &Value) -> String {
    let name = |key: &str| args[key].as_str();
    let what = match tool {
        "run" => format!(
            "the task {}",
            name("task").or(name("command")).unwrap_or_default()
        ),
        "services" => format!("the service {}", name("name").unwrap_or_default()),
        _ => "a task of its setup".to_owned(),
    };
    format!("what {what} runs (its line, its folder, its variables or what it needs)")
}

/// Adds to the `card` of a `forge` call, and to the gate's `ask`, what is read on the forge before
/// anyone is asked (`forge::read_before`), or its refusal.
pub async fn read_before(
    daemon: &Arc<Daemon>,
    grant: &Grant,
    args: &Value,
    ask: &mut crate::gate::Ask,
    card: &mut Card,
) -> Result<(), Outcome> {
    let read = crate::forge::read_before(daemon, &grant.place, args, ask, &mut card.says);
    Box::pin(read).await?;
    *card = std::mem::take(&mut card.says).into();
    Ok(())
}

/// [`prepared`], of a tool that acts on no session.
async fn written_says(
    daemon: &Arc<Daemon>,
    grant: &Grant,
    tool: &str,
    args: &Value,
) -> Result<Vec<String>, Outcome> {
    if tool == "tickets" {
        let project = own(daemon, grant)?;
        if let Some(why) =
            crate::tickets::unwritable(&project, crate::tickets::keyed(daemon, &project), args)
        {
            return Err(Outcome::Refused(why));
        }
        // A link kind the site does not have, or a comment no agent posted, is refused before
        // the user is asked about it.
        if let Some(why) = crate::tickets::checked_links(daemon, &project, args).await {
            return Err(Outcome::Refused(why));
        }
        let mut says = posted_says(args);
        // A reply is shown as it goes out, its quote too, instead of its body alone; a comment
        // that cannot be answered is refused here. (`forge reply` keeps its body.)
        if args["action"] == "reply" {
            says.retain(|said| !said.starts_with("Its body: "));
        }
        // A part of a description is shown alone, as it is and as it becomes: a section's body is
        // its "after".
        let part = crate::tickets::description_says(daemon, &grant.place, &project, args)
            .await
            .map_err(Outcome::Refused)?;
        if !part.is_empty() {
            says.retain(|said| !said.starts_with("Its body: "));
            says.extend(part);
        }
        says.extend(
            crate::tickets::reply_says(daemon, &project, args)
                .await
                .map_err(Outcome::Refused)?,
        );
        // The time a worklog logs, and on which ticket; a vault entry that is not there is
        // refused here, before the user is asked.
        says.extend(
            crate::tickets::worklog_says(daemon, &grant.place, &project, args)
                .map_err(Outcome::Refused)?,
        );
        // The worklog an edit or a delete is about, as it is and what it becomes; one that is not
        // the account's own is refused here, before the user is asked.
        says.extend(
            crate::tickets::worklog_change_says(daemon, &project, args)
                .await
                .map_err(Outcome::Refused)?,
        );
        // The labels, which the user reads whole; the sprint as the site names it.
        for (key, said) in [
            ("labels", "It adds the labels"),
            ("remove_labels", "It removes the labels"),
        ] {
            let names: Vec<&str> = args[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .collect();
            if !names.is_empty() {
                says.push(format!("{said} {}", names.join(", ")));
            }
        }
        says.extend(
            crate::tickets::sprint_says(&project, args)
                .await
                .map_err(Outcome::Refused)?,
        );
        // The milestone as the tracker names it; one that does not exist, or a title it has, is
        // refused here.
        says.extend(
            crate::tickets::milestone_says(&project, args)
                .await
                .map_err(Outcome::Refused)?,
        );
        return Ok(says);
    }
    if tool == "forge" {
        // What no forge could do is refused at once: the user is not asked for it.
        if let Ok(call) = serde_json::from_value::<crate::forge::ForgeCall>(args.clone())
            && let Some(why) = call
                .malformed()
                .or_else(|| crate::given::empty("forge", args))
        {
            return Err(Outcome::Refused(why));
        }
        // A Bitbucket variable's name is refused as it is, before the user is asked.
        if args["action"] == "run"
            && let Some((_, path)) = write_target(
                daemon,
                &grant.place,
                args["workspace"].as_str(),
                args["repository"].as_str(),
            )
            && let Ok(project) = projects::load_project(daemon, &grant.place.project)
            && let Some(repository) = project.repositories.iter().find(|r| r.path == path)
            && matches!(
                repository.forge,
                Some(
                    RepositoryForge::BitbucketCloud { .. }
                        | RepositoryForge::BitbucketDataCenter { .. }
                )
            )
            && let Some(why) = args["variables"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|variable| variable["key"].as_str())
                .find_map(crate::forge::bitbucket_key)
        {
            return Err(Outcome::Refused(why));
        }
        // A Bitbucket thread is the number of its first comment: another id is refused as it is,
        // before the user is asked.
        if matches!(args["action"].as_str(), Some("reply" | "resolve"))
            && let Some((_, path)) = write_target(
                daemon,
                &grant.place,
                args["workspace"].as_str(),
                args["repository"].as_str(),
            )
            && let Ok(project) = projects::load_project(daemon, &grant.place.project)
            && let Some(repository) = project.repositories.iter().find(|r| r.path == path)
            && matches!(
                repository.forge,
                Some(
                    RepositoryForge::BitbucketCloud { .. }
                        | RepositoryForge::BitbucketDataCenter { .. }
                )
            )
            && let Some(why) = crate::forge::bitbucket_thread(&args["thread"])
        {
            return Err(Outcome::Refused(why));
        }
        let mut says = posted_says(args);
        // Without a body, the forge shows the project's template: the card says it whole.
        if args["action"] == "create"
            && args["body"].is_null()
            && let Ok(project) = own(daemon, grant)
            && let Some(template) = &project.pull_requests.template
        {
            says.push(format!("Its body, the project's template: {template}"));
        }
        says.extend(forge_says(daemon, grant, args));
        // What an approval or a change request is given on: the commit the user reads it for.
        if crate::gate::decides_a_review(tool, args)
            && let Ok(call) = serde_json::from_value::<crate::forge::ForgeCall>(args.clone())
        {
            let head = crate::forge::review_head(daemon, &grant.place, &call).await;
            says.push(format!("Its head: {}", head.map_err(Outcome::Refused)?));
        }
        return Ok(says);
    }
    // A finding is filed by any agent and changes nothing of the project or the machine.
    if tool == "services" && crate::findings::is(args) {
        return Ok(Vec::new());
    }
    if tool == "services" {
        return crate::services::says(daemon, &grant.place, is_root(daemon, grant), args);
    }
    if tool == "connections" {
        return crate::extensions::family_says(
            daemon,
            is_root(daemon, grant),
            &grant.place.project,
            args,
        );
    }
    if tool == crate::routine_tool::TOOL {
        return crate::routine_tool::says(daemon, grant, args);
    }
    if tool == "run" {
        return Ok(crate::services::starts_said(
            daemon,
            &grant.place,
            tool,
            args,
        ));
    }
    if !TOOLS.contains(&tool) {
        return Ok(Vec::new());
    }
    only_done_takes(tool, args)?;
    if lists_machines(tool, args) || says_done(tool, args) {
        return Ok(Vec::new());
    }
    let project = own(daemon, grant)?;
    match tool {
        "tasks" => {
            let call: TasksCall = arguments(tool, args.clone())?;
            if family(tool, args).is_some() && !is_root(daemon, grant) {
                return Err(Outcome::Refused(
                    "refused: a helper reads the project's tasks and runs them; the agent the \
                     user talks to changes them: ask your parent (ask)"
                        .into(),
                ));
            }
            tasks_says(&project, &call)
        }
        "setup" => setup_says(&project, &arguments(tool, args.clone())?),
        "skills" => {
            let call: SkillsCall = arguments(tool, args.clone())?;
            if call.path.is_none() {
                return skills_says(daemon, &project, &call);
            }
            // Its path is looked at in the project's folder.
            let (of, folder) = (daemon.clone(), project.folder.clone());
            let says = move || skills_says(&of, &project, &call);
            crate::git::held::read_in(&folder, crate::git::Class::Read, says)
                .await
                .map_err(Outcome::Failed)?
        }
        "commands" => commands_says(&project, &arguments(tool, args.clone())?),
        _ => {
            let call: ProjectCall = arguments(tool, args.clone())?;
            match call.action.as_str() {
                "settings" => Ok(Vec::new()),
                "set_settings" => {
                    settings_says(&project, crate::tickets::keyed(daemon, &project), &call)
                }
                "rules" | "about" => Ok(Vec::new()),
                "set_rules" => rules_say(&project, &call),
                "set_about" => {
                    about_shown_whole(&call, &grant.place)?;
                    about_says(daemon, &call)
                }
                other => Err(unknown("project", other, PROJECT_ACTIONS)),
            }
        }
    }
}

/// What renaming a workspace's branch does, in words, or why it cannot be done: checked as the
/// daemon will check it, so that a refusal never waits for an answer.
async fn rename_says(
    daemon: &Daemon,
    grant: &Grant,
    call: &WorkspaceCall,
) -> Result<Vec<String>, Outcome> {
    let workspace = named_workspace(daemon, grant, call.name.as_deref())?;
    let Some(branch) = &call.branch else {
        return Err(Outcome::Refused(
            "refused: rename_branch needs branch: {\"action\": \"rename_branch\", \"name\": \
             \"login\", \"branch\": \"fix/ABC-12-login\"}"
                .into(),
        ));
    };
    let asked = protocol::WorkspaceRenameBranch {
        project: workspace.project,
        name: workspace.name,
        branch: branch.clone(),
        repository: call.repository.clone(),
    };
    let renaming = crate::workspaces::renaming(daemon, &asked)
        .await
        .map_err(refusal)?;
    Ok(vec![renaming.says()])
}

/// What a removal names and does: the workspace, what removing it would lose and, when it is the
/// agent's own, the lines of its tree's commands running in it, which are stopped first.
struct Removal {
    name: String,
    /// Where its files stay, when it is forgotten without its disk.
    left: Option<std::path::PathBuf>,
    losses: Vec<String>,
    own: Option<Vec<String>>,
    /// Its teardown steps, each with its line and the values it runs with, and whether it runs
    /// (`TEARDOWN_STEP`).
    teardown: Vec<(String, String, bool)>,
}

async fn removal_losses(
    daemon: &Daemon,
    grant: &Grant,
    call: &WorkspaceCall,
) -> Result<Removal, Outcome> {
    let place = &grant.place;
    let name = workspace_named(daemon, place, call.name.as_deref(), "workspace remove")?;
    let losses = crate::workspaces::losses(daemon, &place.project, &name)
        .await
        .map_err(refusal)?;
    let workspace = daemon
        .read(|store| store.workspace(&place.project, &name))
        .map_err(|error| Outcome::Failed(error.to_string()))?
        .ok_or_else(|| Outcome::Failed(format!("no workspace {name}")))?;
    let chosen =
        crate::workspaces::chosen_teardown(&workspace, call.steps.as_deref()).map_err(refusal)?;
    let waits = crate::workspaces::waits(daemon, workspace.id);
    let teardown = workspace
        .teardown
        .iter()
        // They ran before it waited.
        .filter(|_| !waits)
        .map(|step| {
            let runs = chosen.iter().any(|chosen| chosen.label == step.label);
            let line = flottille_core::params::shown(&step.line, &step.args);
            (step.label.clone(), line, runs)
        })
        .collect();
    let own = match place.workspace.as_deref() == Some(name.as_str()) {
        true => {
            let ours = crate::tree::root_of(daemon, &grant.agent);
            let runs =
                crate::workspaces::runs_of_tree(daemon, &workspace, &ours).map_err(refusal)?;
            Some(runs.into_iter().map(|run| run.line).collect())
        }
        false => None,
    };
    Ok(Removal {
        name,
        left: waits.then_some(workspace.folder),
        losses,
        own,
        teardown,
    })
}

/// What removing a workspace does, in words: what would be lost, which the user's answer says to
/// discard or not, or that nothing would be.
async fn removal_says(
    daemon: &Daemon,
    grant: &Grant,
    call: &WorkspaceCall,
) -> Result<Vec<String>, Outcome> {
    Ok(removal_words(removal_losses(daemon, grant, call).await?))
}

/// The line of a removal's card naming the session's commands it stops.
const STOPPED: &str = "Stop the commands of this session running in it: ";

/// The lines of a removal's card naming its teardown steps, one each, with whether it runs:
/// `Teardown step, checked: “<label>”: <line>`. The user's answer chooses them again.
pub const TEARDOWN_CHECKED: &str = "Teardown step, checked: ";
pub const TEARDOWN_UNCHECKED: &str = "Teardown step, unchecked: ";

/// The lines of a creation's card naming its setup steps, one each, with whether it runs:
/// `Setup step, checked: “<name>”: <what it does>`. The user's answer chooses them again.
pub const SETUP_CHECKED: &str = "Setup step, checked: ";
pub const SETUP_UNCHECKED: &str = "Setup step, unchecked: ";

/// The words after a setup step's number in the reasons the gate gives for it: `step 2 of the
/// setup, run …`.
pub const SETUP_REASON: &str = "of the setup";

/// The number of the setup step a reason of the gate is about (`step 2 of the setup, …`), if
/// it is about one.
pub fn setup_reason_of(reason: &str) -> Option<usize> {
    let rest = reason.strip_prefix("step ")?;
    let (number, rest) = rest.split_once(' ')?;
    rest.starts_with(&format!("{SETUP_REASON}, "))
        .then(|| number.parse().ok())
        .flatten()
}

/// What of a card the user's answer holds to: all of it but the commands a removal of the
/// agent's own workspace stops, which may end or start between the card and the answer, and
/// lose nothing either way, the services a call starts first, which any session starts or stops
/// meanwhile and the gate judges, and the teardown steps it runs, which the answer chooses. The setup
/// steps of a creation are held to, but for whether each runs, which the answer chooses too.
pub fn compared(says: &[String]) -> Vec<std::borrow::Cow<'_, str>> {
    says.iter()
        .filter(|said| {
            !said.starts_with(STOPPED)
                && !said.starts_with(crate::services::STARTS_FIRST)
                && !said.starts_with(TEARDOWN_CHECKED)
                && !said.starts_with(TEARDOWN_UNCHECKED)
        })
        .map(|said| {
            match said
                .strip_prefix(SETUP_CHECKED)
                .or_else(|| said.strip_prefix(SETUP_UNCHECKED))
            {
                Some(step) => format!("Setup step: {step}").into(),
                None => said.as_str().into(),
            }
        })
        .collect()
}

/// What a removal's card says when it would lose nothing.
const NOTHING_LOST: &str = "Nothing would be lost";

/// Whether the removal a card `says` would lose anything.
pub fn removal_loses(says: &[String]) -> bool {
    !says.iter().any(|said| said == NOTHING_LOST)
}

fn removal_words(removal: Removal) -> Vec<String> {
    let Removal {
        name,
        left,
        losses,
        own,
        teardown,
    } = removal;
    let mut says = vec![match left {
        Some(left) => format!(
            "Remove the workspace {name}: its removal waits for its disk, which is not mounted. It is \
             forgotten without it: its files stay in {} if the disk comes back, and its branch is kept",
            left.display()
        ),
        None => format!(
            "Remove the workspace {name}: its copies of the repositories and its folder, and its branch in each \
             repository where it holds no commit of its own"
        ),
    }];
    if let Some(lines) = &own
        && !lines.is_empty()
    {
        says.push(format!("{STOPPED}{}", lines.join(", ")));
    }
    for (label, line, runs) in teardown {
        let checked = match runs {
            true => TEARDOWN_CHECKED,
            false => TEARDOWN_UNCHECKED,
        };
        says.push(format!("{checked}“{label}”: {line}"));
    }
    if losses.is_empty() {
        says.push(NOTHING_LOST.into());
    } else {
        says.push(flottille_protocol::words::LOSES.into());
        says.extend(losses);
    }
    if own.is_some() {
        says.push(flottille_protocol::words::THEN_IN_MAIN.into());
    }
    says
}

/// The state of the workspace a removal names, read now (`workspaces::digest`): read before its
/// card, it is what the user's answer to discard covers, a file written in since included.
/// `None` when it cannot be read: nothing is then discarded.
pub async fn removal_digest(daemon: &Daemon, grant: &Grant, args: &Value) -> Option<String> {
    Some(removal_states(daemon, grant, args).await?.digest)
}

/// [`removal_digest`], with what a Flottille of before said of that state.
pub async fn removal_states(
    daemon: &Daemon,
    grant: &Grant,
    args: &Value,
) -> Option<crate::workspaces::States> {
    let call: WorkspaceCall = arguments("workspace", args.clone()).ok()?;
    let place = &grant.place;
    let name = workspace_named(daemon, place, call.name.as_deref(), "workspace remove").ok()?;
    let workspace = daemon
        .read(|store| store.workspace(&place.project, &name))
        .ok()??;
    crate::workspaces::states(daemon, &workspace).await.ok()
}

/// The losses the user's answer to discard covers: what removing the workspace loses now, once
/// that is what the `card` the user read said. The removal is done only while it still finds
/// these.
pub async fn approved_losses(
    daemon: &Daemon,
    grant: &Grant,
    args: &Value,
    card: &[String],
    masks: &crate::mcp::Masks,
) -> Result<Vec<String>, Outcome> {
    let call: WorkspaceCall = arguments("workspace", args.clone())?;
    let removal = removal_losses(daemon, grant, &call).await?;
    let losses = removal.losses.clone();
    let says: Vec<String> = removal_words(removal)
        .iter()
        .map(|said| masks.text(said))
        .collect();
    match compared(&says) == compared(card) {
        true => Ok(losses),
        false => Err(Outcome::Refused(format!(
            "what it does changed since the user allowed it; it would now: {}",
            says.join("; ")
        ))),
    }
}

/// What a write of `forge` or `tickets` posts, whole: the user reads on the card what the forge
/// or the tracker will show (the arguments recorded are cut). Nothing for a read.
fn posted_says(args: &Value) -> Vec<String> {
    if matches!(
        args["action"].as_str(),
        Some(
            "list"
                | "search"
                | "show"
                | "me"
                | "types"
                | "fields"
                | "link_types"
                | "sprints"
                | "milestones"
                | "progress"
                | "time_spent"
                | "worklogs"
        ) | None
    ) {
        return Vec::new();
    }
    // An edit's empty text is what it does, not a text to read.
    let edits = matches!(args["action"].as_str(), Some("edit" | "milestone_edit"));
    let emptied = |key: &str, text: &str| {
        edits
            && ["body", "description"].contains(&key)
            && args["section"].is_null()
            && text.trim().is_empty()
    };
    let mut says: Vec<String> = [
        ("title", "Its title"),
        ("body", "Its body"),
        ("description", "Its description"),
        ("message", "Its message"),
    ]
    .into_iter()
    .filter_map(|(key, said)| {
        let text = args[key].as_str()?;
        Some(match emptied(key, text) {
            true => "It empties its description".to_owned(),
            false => format!("{said}: {text}"),
        })
    })
    .collect();
    // Whom a ticket goes to, where it goes, in words: `me` is the user reading the card.
    if let Some(who) = args["assignee"].as_str() {
        says.push(match who.trim() {
            "me" | "@me" => "It assigns it to you".into(),
            who => format!("It assigns it to {who}"),
        });
    }
    if let Some(parent) = args["parent"].as_str() {
        says.push(format!("It puts it under {}", parent.trim().to_uppercase()));
    }
    // Each field a Jira work item is given, with its value as it is sent.
    for (field, value) in args["fields"].as_object().into_iter().flatten() {
        says.push(format!("It sets the field {field}: {value}"));
    }
    // A `null` assignee is how an edit takes the assignee away.
    if args["action"] == "edit" && args["assignee"].is_null() && args.get("assignee").is_some() {
        says.push("It removes the assignee".into());
    }
    says
}

/// What a write of `forge` asks besides its title and body, in words: the reviewers, the labels,
/// the draft, the base, and what becomes of the source branch.
fn forge_says(daemon: &Daemon, grant: &Grant, args: &Value) -> Vec<String> {
    let names = |key: &str| -> Option<String> {
        let list: Vec<&str> = args[key]
            .as_array()?
            .iter()
            .filter_map(Value::as_str)
            .collect();
        (!list.is_empty()).then(|| list.join(", "))
    };
    let target = || {
        let (_, path) = write_target(
            daemon,
            &grant.place,
            args["workspace"].as_str(),
            args["repository"].as_str(),
        )?;
        let project = projects::load_project(daemon, &grant.place.project).ok()?;
        project.repositories.into_iter().find(|r| r.path == path)
    };
    let mut says = Vec::new();
    let mut say = |text: Option<String>| says.extend(text);
    match args["action"].as_str() {
        Some("create") => {
            say(names("reviewers").map(|n| format!("Its reviewers, besides the project's: {n}")));
            say(names("labels").map(|n| format!("Its labels: {n}")));
            say(args["base"]
                .as_str()
                .map(|base| format!("It goes into the base {base}")));
            if args["delete_branch_on_merge"] == true {
                // GitHub has no such flag per pull request: only a merge by Flottille deletes.
                let github = matches!(
                    target().and_then(|repository| repository.forge),
                    Some(RepositoryForge::Github { .. })
                );
                say(Some(match github {
                    true => "Flottille deletes the branch when it merges the pull request \
                             (GitHub has no such flag: a merge by anyone else leaves it)"
                        .to_owned(),
                    false => "It deletes the branch when the pull request is merged".to_owned(),
                }));
            }
        }
        Some("edit") => {
            say(match args["draft"].as_bool() {
                Some(false) => Some("It marks it ready for review".to_owned()),
                Some(true) => Some("It makes it a draft".to_owned()),
                None => None,
            });
            say(names("reviewers_add").map(|n| format!("It adds the reviewers: {n}")));
            say(names("reviewers_remove").map(|n| format!("It removes the reviewers: {n}")));
            say(names("labels_add").map(|n| format!("It adds the labels: {n}")));
            say(names("labels_remove").map(|n| format!("It removes the labels: {n}")));
            say(args["base"]
                .as_str()
                .map(|base| format!("It moves it onto the base {base}")));
        }
        Some("merge") => say(merge_says(daemon, grant, args)),
        Some(action @ ("reply" | "resolve")) => {
            let thread = match &args["thread"] {
                Value::String(id) => id.trim().to_owned(),
                other => other.to_string(),
            };
            let number = &args["number"];
            say(Some(match (action, args["resolved"].as_bool()) {
                ("reply", _) => {
                    format!("It replies in the review thread {thread} of pull request #{number}")
                }
                (_, Some(false)) => format!(
                    "It marks the review thread {thread} of pull request #{number} unresolved"
                ),
                _ => format!(
                    "It marks the review thread {thread} of pull request #{number} resolved"
                ),
            }));
        }
        Some("review") => {
            say(args["verdict"]
                .as_str()
                .map(|verdict| format!("Its verdict: {verdict}")));
            for inline in args["comments"].as_array().into_iter().flatten() {
                say(Some(format!(
                    "Its inline comment on {} line {}: {}",
                    inline["path"].as_str().unwrap_or("?"),
                    inline["line"],
                    inline["body"].as_str().unwrap_or_default()
                )));
            }
        }
        _ => {}
    }
    says
}

/// What a `merge` does with the source branch, in words, for the repository `forge` takes: the
/// one named, else the workspace's only one. The branch kept whatever is said is said as kept.
fn merge_says(daemon: &Daemon, grant: &Grant, args: &Value) -> Option<String> {
    let (workspace, path) = write_target(
        daemon,
        &grant.place,
        args["workspace"].as_str(),
        args["repository"].as_str(),
    )?;
    let project = projects::load_project(daemon, &grant.place.project).ok()?;
    let repository = project.repositories.iter().find(|r| r.path == path)?;
    let source = match repository.forge {
        Some(RepositoryForge::Github { .. }) => "github",
        _ => "bitbucket",
    };
    let asked_at_create = || {
        let on = (grant.place.project.as_str(), source, path.as_str());
        crate::posts::delete_branch_asked(daemon, on, &workspace.branch)
    };
    let (deleted, explicit) = match args["delete_branch"].as_bool() {
        Some(true) => (
            "It deletes the source branch on the forge after the merge",
            true,
        ),
        Some(false) => return None,
        None if repository.delete_branch_on_merge => (
            "It deletes the source branch on the forge after the merge (the project's setting \
             Delete the branch after merging)",
            false,
        ),
        None if asked_at_create() => (
            "It deletes the source branch on the forge after the merge if the pull request \
             asked for it when it was opened",
            false,
        ),
        None => return None,
    };
    let left = crate::forge::keep_because(
        daemon,
        &grant.place.project,
        &workspace,
        &path,
        &workspace.branch,
    );
    Some(match (left, explicit) {
        (None, _) => deleted.to_owned(),
        (Some(why), true) => {
            format!("It asks to delete the source branch, but the merge leaves it: {why}")
        }
        (Some(why), false) => format!(
            "The merge leaves the source branch, although the project or the pull request would \
             have it deleted: {why}"
        ),
    })
}

/// Whether the agent is a root, the agent the user talks to. A child an agent of another machine
/// launched has no parent here: its depth says it is a child.
fn is_root(daemon: &Daemon, grant: &Grant) -> bool {
    is_root_agent(daemon, &grant.agent)
}

/// Whether the agent `agent` is a root.
pub(crate) fn is_root_agent(daemon: &Daemon, agent: &str) -> bool {
    daemon
        .read(|store| store.agent(agent))
        .ok()
        .flatten()
        .is_some_and(|agent| agent.parent_here().is_none() && agent.depth == 0)
}

/// A task in words: its line, where it runs and what it is.
fn task_said(task: &Task) -> String {
    let mut notes = Vec::new();
    if let Some(repository) = &task.repository {
        notes.push(format!("in {repository}"));
    }
    for (set, note) in [
        (task.serve, "keeps running"),
        (task.check, "a check"),
        (task.read_only, "changes nothing"),
        (task.ask_before_running, "judged each time it runs"),
        (
            task.restart_after_stop,
            "started again after Flottille restarts",
        ),
    ] {
        if set {
            notes.push(note.to_owned());
        }
    }
    if let Some(ready) = &task.ready {
        notes.push(ready.said());
    }
    if let Some(down) = &task.down {
        notes.push(format!("down once a line says “{}”", down.line));
    }
    if let Some(url) = &task.url {
        notes.push(url.said());
    }
    if !task.needs.is_empty() {
        notes.push(format!("needs the services {}", task.needs.join(", ")));
    }
    if !task.restarts().is_empty() {
        notes.push(format!(
            "once it exits with 0, restarts {} where it ran",
            task.restarts().join(", ")
        ));
    }
    let said = match notes.is_empty() {
        true => format!("`{}`", task.line),
        false => format!("`{}` ({})", task.line, notes.join(", ")),
    };
    match task.params.is_empty() {
        true => said,
        false => {
            let params: Vec<String> = task.params.iter().map(TaskParam::said).collect();
            format!("{said}; its parameters: {}", params.join("; "))
        }
    }
}

/// What a call of `tasks` changes, in words, once it can be done.
fn tasks_says(project: &Project, call: &TasksCall) -> Result<Vec<String>, Outcome> {
    let action = call.action.as_str();
    if !["list", "show", "add", "edit", "remove"].contains(&action) {
        return Err(unknown("tasks", action, ACTIONS));
    }
    if action == "list" {
        return Ok(Vec::new());
    }
    let name = named(&call.name, "tasks", action, "test")?;
    let known = |path: &str| project.repositories.iter().any(|r| r.path == path);
    let check = |task: &Task| {
        check_task(name, task, &known)
            .map_err(|error| Outcome::Refused(format!("refused: tasks.{name}{error}")))?;
        for line in std::iter::once(task.line.as_str()).chain(task.other_lines()) {
            flottille_core::command::split_line(line).map_err(Outcome::Refused)?;
        }
        // What it restarts, and what restarts it, as the file will hold them.
        let mut tasks = project.tasks.clone();
        tasks.insert(name.to_owned(), task.clone());
        for (other, entry) in &tasks {
            check_restarts(entry, &tasks)
                .map_err(|error| Outcome::Refused(format!("refused: tasks.{other}{error}")))?;
        }
        Ok::<(), Outcome>(())
    };
    if action == "add" {
        if project.tasks.contains_key(name) {
            return Err(Outcome::Refused(format!(
                "refused: project {} already has a task named {name}: edit it",
                project.name
            )));
        }
        let Some(line) = &call.line else {
            return Err(Outcome::Refused(
                "refused: add needs name and line: {\"action\": \"add\", \"name\": \"test\", \
                 \"line\": \"cargo test\"}"
                    .into(),
            ));
        };
        let task = edited(
            &Task {
                line: line.trim().to_owned(),
                repository: None,
                serve: false,
                check: false,
                read_only: false,
                ask_before_running: false,
                restart_after_stop: false,
                added_by: None,
                then: None,
                params: Box::default(),
                down: None,
                needs: Box::default(),
                ready: None,
                url: None,
            },
            call,
        );
        check(&task)?;
        return Ok(vec![format!("Add the task {name}: {}", task_said(&task))]);
    }
    let task = project.tasks.get(name).ok_or_else(|| {
        Outcome::Refused(format!(
            "refused: project {} has no task named {name}: its tasks are {}",
            project.name,
            listed(project.tasks.keys())
        ))
    })?;
    match action {
        "show" => Ok(Vec::new()),
        "remove" => {
            if let Some(at) = project
                .setup
                .iter()
                .position(|step| step.task.as_deref() == Some(name))
            {
                return Err(Outcome::Refused(format!(
                    "refused: step {} of the setup runs the task {name}: change or remove that \
                     step first (setup)",
                    at + 1
                )));
            }
            if let Some((other, _)) = crate::tasks::restarting(project, name) {
                return Err(Outcome::Refused(format!(
                    "refused: the task {other} restarts {name}: change it first"
                )));
            }
            Ok(vec![format!("Remove the task {name}: {}", task_said(task))])
        }
        _ => {
            let changed = edited(task, call);
            check(&changed)?;
            if changed == *task {
                return Err(Outcome::Refused(format!(
                    "refused: this edit changes nothing of the task {name}: give line, \
                     repository, a flag, ready, url or then"
                )));
            }
            // What it was is part of what the user allows: edited meanwhile, nothing is done.
            Ok(vec![
                format!("Change the task {name} to: {}", task_said(&changed)),
                format!("It was: {}", task_said(task)),
            ])
        }
    }
}

/// The task as a call of `tasks` leaves it.
fn edited(task: &Task, call: &TasksCall) -> Task {
    let mut task = task.clone();
    if let Some(line) = &call.line {
        task.line = line.trim().to_owned();
    }
    if let Some(repository) = &call.repository {
        task.repository = repository.clone().filter(|r| !r.is_empty());
    }
    for (field, value) in [
        (&mut task.serve, call.serve),
        (&mut task.check, call.check),
        (&mut task.read_only, call.read_only),
        (&mut task.ask_before_running, call.ask_before_running),
        (&mut task.restart_after_stop, call.restart_after_stop),
    ] {
        if let Some(value) = value {
            *field = value;
        }
    }
    if let Some(ready) = &call.ready {
        task.ready = ready.clone();
    }
    if let Some(down) = &call.down {
        task.down = down.clone();
    }
    // A task that no longer says when it is ready cannot say when it is down.
    if task.ready.is_none() {
        task.down = None;
    }
    if let Some(url) = &call.url {
        task.url = url.clone();
    }
    if let Some(needs) = &call.needs {
        task.needs = needs.clone().into();
    }
    if let Some(params) = &call.params {
        task.params = params.clone().into();
    }
    if let Some(then) = &call.then {
        task.then = then.clone().filter(|then| !then.restart.is_empty());
    }
    task
}

const SETUP_ACTIONS: &str = "list, add, edit, remove and move";

/// A setup step in words: what it does and where.
pub fn step_said(step: &SetupStep) -> String {
    let what = match step.kind() {
        StepKind::Copy(globs) => format!("copy {}", globs.join(", ")),
        StepKind::Link(path) => format!("link {path}"),
        StepKind::RootEntries => "link the project folder's other entries".to_owned(),
        StepKind::Run(line) => format!("run `{line}`"),
        StepKind::Task(name) if !step.params.is_empty() => format!(
            "run the task {name} with {}",
            Value::Object(step.params.clone())
        ),
        StepKind::Task(name) => format!("run the task {name}"),
    };
    let place = match (&step.repository, step.for_each_repository, step.kind()) {
        (_, _, StepKind::RootEntries) => String::new(),
        (Some(repository), _, _) => format!(" in {repository}"),
        (None, true, _) => " in each repository, leaves first".to_owned(),
        (None, false, StepKind::Task(_)) => " where the task says".to_owned(),
        (None, false, _) => " in the workspace folder".to_owned(),
    };
    let limit = step
        .time_limit
        .map_or_else(String::new, |limit| format!(", stopped after {limit} s"));
    format!("{what}{place}{limit}")
}

/// What a call of `setup` changes, in words, once it can be done.
fn setup_says(project: &Project, call: &SetupCall) -> Result<Vec<String>, Outcome> {
    let action = call.action.as_str();
    if !["list", "add", "edit", "remove", "move"].contains(&action) {
        return Err(unknown("setup", action, SETUP_ACTIONS));
    }
    if action == "list" {
        return Ok(Vec::new());
    }
    if call.teardown {
        return teardown_says(project, call);
    }
    let len = project.setup.len();
    let step_at = |number: Option<usize>| -> Result<(usize, &SetupStep), Outcome> {
        let number = number.ok_or_else(|| {
            Outcome::Refused(format!(
                "refused: setup {action} needs number, the step's: {{\"action\": \"{action}\", \
                 \"number\": 1}}; list numbers them"
            ))
        })?;
        crate::setup::numbered(project, number)
            .map(|step| (number, step))
            .map_err(|failure| Outcome::Refused(format!("refused: {}", failure.message)))
    };
    let checked = |number: usize| -> Result<SetupStep, Outcome> {
        let step = call.step.as_ref().ok_or_else(|| {
            Outcome::Refused(
                "refused: give step, the step whole: {\"copy\": [\".env\"], \
                 \"for_each_repository\": true}, {\"run\": \"npm install\", \"repository\": \
                 \"web\"} or {\"root_entries\": true}"
                    .into(),
            )
        })?;
        let step: SetupStep = serde_json::from_value(step.clone()).map_err(|error| {
            Outcome::Refused(format!("refused: setup[{}]: {error}", number - 1))
        })?;
        let known = |path: &str| project.repositories.iter().any(|r| r.path == path);
        flottille_core::project::check_step(
            &format!("setup[{}]", number - 1),
            &step,
            &known,
            &project.tasks,
        )
        .map_err(|error| Outcome::Refused(format!("refused: {error}")))?;
        Ok(step)
    };
    match action {
        "add" => {
            let number = call.number.unwrap_or(len + 1);
            if !(1..=len + 1).contains(&number) {
                return Err(Outcome::Refused(format!(
                    "refused: number must be 1 to {}: the setup has {len} steps",
                    len + 1
                )));
            }
            let step = checked(number)?;
            Ok(vec![format!(
                "Add setup step {number}: {}",
                setup_step_said(&step)
            )])
        }
        "edit" => {
            if call.to.is_some() {
                return Err(Outcome::Refused(TO_IS_MOVE_S.into()));
            }
            let (number, was) = step_at(call.number)?;
            let step = checked(number)?;
            if &step == was {
                return Err(Outcome::Refused(format!(
                    "refused: this edit changes nothing of setup step {number}"
                )));
            }
            Ok(vec![
                format!("Change setup step {number} to: {}", setup_step_said(&step)),
                format!("It was: {}", setup_step_said(was)),
            ])
        }
        "remove" => {
            let (number, was) = step_at(call.number)?;
            Ok(vec![format!(
                "Remove setup step {number}: {}",
                setup_step_said(was)
            )])
        }
        _ => {
            let (number, was) = step_at(call.number)?;
            let to = call.to.ok_or_else(|| {
                Outcome::Refused(
                    "refused: move needs to, the step's new number: {\"action\": \"move\", \
                     \"number\": 3, \"to\": 1}"
                        .into(),
                )
            })?;
            step_at(Some(to))?;
            if to == number {
                return Err(Outcome::Refused(format!(
                    "refused: setup step {number} is already there"
                )));
            }
            Ok(vec![format!(
                "Move setup step {number} ({}) to {to}",
                setup_step_said(was)
            )])
        }
    }
}

/// A setup step in words, as `setup` says it: its label first when it has one, and its default
/// when it is unchecked.
pub fn setup_step_said(step: &SetupStep) -> String {
    let mut said = step_said(step);
    if let Some(label) = &step.label {
        said = format!("“{label}”: {said}");
    }
    if !step.checked {
        said.push_str(", unchecked by default");
    }
    said
}

/// A teardown step in words: its label, what it runs and where, whether it runs by default and
/// what its failure does.
pub fn teardown_step_said(step: &TeardownStep) -> String {
    let mut said = format!("“{}”: {}", step.label, step_said(&step.as_setup()));
    if !step.checked {
        said.push_str(", unchecked by default");
    }
    if step.on_failure == OnFailure::Block {
        said.push_str(", blocking the removal when it fails");
    }
    said
}

/// What a call of `setup` with `teardown` changes, in words, once it can be done.
fn teardown_says(project: &Project, call: &SetupCall) -> Result<Vec<String>, Outcome> {
    let action = call.action.as_str();
    let len = project.teardown.len();
    let refused = |why: String| Outcome::Refused(format!("refused: {why}"));
    let step_at = |number: Option<usize>| -> Result<(usize, &TeardownStep), Outcome> {
        let number = number.ok_or_else(|| {
            refused(format!(
                "setup {action} needs number, the step's: {{\"action\": \"{action}\", \
                 \"teardown\": true, \"number\": 1}}; list numbers them"
            ))
        })?;
        number
            .checked_sub(1)
            .and_then(|index| project.teardown.get(index))
            .map(|step| (number, step))
            .ok_or_else(|| {
                refused(match len {
                    0 => format!("project {} has no teardown step", project.name),
                    len => format!(
                        "project {} has no teardown step {number}: its steps are 1 to {len}",
                        project.name
                    ),
                })
            })
    };
    let checked = |number: usize, replacing: Option<usize>| -> Result<TeardownStep, Outcome> {
        let step = call.step.as_ref().ok_or_else(|| {
            refused(
                "give step, the step whole: {\"label\": \"Drop the database\", \"run\": \
                 \"tools/db own --drop\"}"
                    .into(),
            )
        })?;
        let key = format!("teardown[{}]", number - 1);
        let step: TeardownStep = serde_json::from_value(step.clone())
            .map_err(|error| refused(format!("{key}: {error}")))?;
        let known = |path: &str| project.repositories.iter().any(|r| r.path == path);
        flottille_core::project::check_teardown_step(&key, &step, &known, &project.tasks)
            .map_err(refused)?;
        let twice = project
            .teardown
            .iter()
            .enumerate()
            .any(|(index, other)| Some(index + 1) != replacing && other.label == step.label);
        if twice {
            return Err(refused(format!(
                "{key}.label: another step is labelled \"{}\": a removal names a step by its \
                 label",
                step.label
            )));
        }
        Ok(step)
    };
    match action {
        "add" => {
            let number = call.number.unwrap_or(len + 1);
            if !(1..=len + 1).contains(&number) {
                return Err(refused(format!(
                    "number must be 1 to {}: the teardown has {len} steps",
                    len + 1
                )));
            }
            let step = checked(number, None)?;
            Ok(vec![format!(
                "Add teardown step {number}: {}",
                teardown_step_said(&step)
            )])
        }
        "edit" => {
            if call.to.is_some() {
                return Err(Outcome::Refused(TO_IS_MOVE_S.into()));
            }
            let (number, was) = step_at(call.number)?;
            let step = checked(number, Some(number))?;
            if &step == was {
                return Err(refused(format!(
                    "this edit changes nothing of teardown step {number}"
                )));
            }
            Ok(vec![
                format!(
                    "Change teardown step {number} to: {}",
                    teardown_step_said(&step)
                ),
                format!("It was: {}", teardown_step_said(was)),
            ])
        }
        "remove" => {
            let (number, was) = step_at(call.number)?;
            Ok(vec![format!(
                "Remove teardown step {number}: {}",
                teardown_step_said(was)
            )])
        }
        _ => {
            let (number, was) = step_at(call.number)?;
            let to = call.to.ok_or_else(|| {
                refused(
                    "move needs to, the step's new number: {\"action\": \"move\", \
                     \"teardown\": true, \"number\": 3, \"to\": 1}"
                        .into(),
                )
            })?;
            step_at(Some(to))?;
            if to == number {
                return Err(refused(format!("teardown step {number} is already there")));
            }
            Ok(vec![format!(
                "Move teardown step {number} ({}) to {to}",
                teardown_step_said(was)
            )])
        }
    }
}

/// What a call of `skills` changes, in words, once it can be done.
fn skills_says(
    daemon: &Daemon,
    project: &Project,
    call: &SkillsCall,
) -> Result<Vec<String>, Outcome> {
    let action = call.action.as_str();
    if !["list", "show", "add", "edit", "remove"].contains(&action) {
        return Err(unknown("skills", action, ACTIONS));
    }
    if action == "list" {
        return Ok(Vec::new());
    }
    let name = named(&call.name, "skills", action, "style")?;
    if action != "add" {
        let skill = project.skills.get(name).ok_or_else(|| {
            Outcome::Refused(format!(
                "refused: project {} has no skill named {name}: its skills are {}",
                project.name,
                listed(project.skills.keys())
            ))
        })?;
        return Ok(match action {
            "show" => Vec::new(),
            "remove" => vec![format!("Remove the skill {name} ({})", where_is(skill))],
            _ => {
                let known = text_of(daemon, project, name, skill);
                edit_says(project, name, call, skill, known)?
            }
        });
    }
    if project.skills.contains_key(name) {
        return Err(Outcome::Refused(format!(
            "refused: project {} already has a skill named {name}: edit it",
            project.name
        )));
    }
    let skill = skill_of(
        project,
        name,
        call,
        call.description.as_deref().unwrap_or(""),
    )?
    .ok_or_else(|| {
        Outcome::Refused(
            "refused: add needs name, description and path or text: {\"action\": \"add\", \
                 \"name\": \"style\", \"description\": \"The code style\", \"text\": \"...\"}"
                .into(),
        )
    })?;
    let mut says = vec![format!(
        "Add the skill {name} ({}): {}",
        where_is(&skill),
        skill.description
    )];
    if let Some(text) = &call.text {
        says.push(format!("Its text: {}", text.trim()));
    }
    Ok(says)
}

/// The words of an edit of a skill: each thing it changes.
fn edit_says(
    project: &Project,
    name: &str,
    call: &SkillsCall,
    skill: &Skill,
    known: Option<String>,
) -> Result<Vec<String>, Outcome> {
    let description = call.description.as_deref().unwrap_or(&skill.description);
    let edited = skill_of(project, name, call, description)?.unwrap_or(Skill {
        description: description.trim().to_owned(),
        path: skill.path.clone(),
    });
    check_skill(name, &edited)
        .map_err(|error| Outcome::Refused(format!("refused: skills.{name}{error}")))?;
    let mut says = Vec::new();
    if edited.description != skill.description {
        says.push(format!(
            "Change the description of the skill {name} to: {}",
            edited.description
        ));
    }
    if edited.path != skill.path {
        says.push(format!("Make the skill {name} {}", where_is(&edited)));
    }
    if let Some(text) = &call.text
        && known.as_deref() != Some(text.as_str())
    {
        says.push(format!(
            "Write the text of the skill {name}: {}",
            text.trim()
        ));
    }
    if says.is_empty() {
        return Err(Outcome::Refused(format!(
            "refused: this edit changes nothing of the skill {name}: give description, path or \
             text"
        )));
    }
    // What the text is now is part of what the user allows: written meanwhile, nothing is done.
    if let Some(known) = known
        && call.text.is_some()
    {
        says.push(format!("Its text was: {}", known.trim()));
    }
    Ok(says)
}

/// The skill a call makes of its path or text, checked as the window checks it; `None` when it
/// gives neither.
fn skill_of(
    project: &Project,
    name: &str,
    call: &SkillsCall,
    description: &str,
) -> Result<Option<Skill>, Outcome> {
    let path = match (&call.path, &call.text) {
        (Some(_), Some(_)) => {
            return Err(Outcome::Refused(
                "refused: a skill is a path of the project or a text, not both: give path or text"
                    .into(),
            ));
        }
        (None, None) => return Ok(None),
        (Some(path), None) => Some(path.trim_end_matches('/').to_owned()),
        (None, Some(text)) if text.trim().is_empty() => {
            return Err(Outcome::Refused(format!(
                "refused: skills.{name}.text: must not be empty"
            )));
        }
        (None, Some(_)) => None,
    };
    let skill = Skill {
        description: description.trim().to_owned(),
        path,
    };
    check_skill(name, &skill)
        .map_err(|error| Outcome::Refused(format!("refused: skills.{name}{error}")))?;
    if let Some(path) = &skill.path
        && whole_checkout(project, path)
    {
        return Err(Outcome::Refused(format!(
            "refused: {path} is the project folder or one of its repositories, which an agent \
             never makes a skill: name the folder or file inside it that is worth reading, like \
             docs/STYLE.md, or give its text"
        )));
    }
    Ok(Some(skill))
}

/// What a call of `commands` changes, in words, once it can be done.
fn commands_says(project: &Project, call: &CommandsCall) -> Result<Vec<String>, Outcome> {
    let action = call.action.as_str();
    if !["list", "show", "add", "edit", "remove"].contains(&action) {
        return Err(unknown("commands", action, ACTIONS));
    }
    if action == "list" {
        return Ok(Vec::new());
    }
    if action == "add" {
        let (name, command) = command_of(call)?;
        if project.commands.contains_key(&name) {
            return Err(Outcome::Refused(format!(
                "refused: project {} already has a command named {name}: edit it",
                project.name
            )));
        }
        return Ok(vec![
            format!("Add the command /{name}: {}", command.description),
            format!("Its instructions: {}", command.instructions.trim()),
        ]);
    }
    let name = named(&call.name, "commands", action, "open-prs")?;
    let command = project.commands.get(name).ok_or_else(|| {
        Outcome::Refused(format!(
            "refused: project {} has no command named {name}: its commands are {}",
            project.name,
            listed(project.commands.keys())
        ))
    })?;
    match action {
        "show" => Ok(Vec::new()),
        "remove" => Ok(vec![format!(
            "Remove the command /{name}: {}",
            command.description
        )]),
        _ => {
            if call.template.is_some() {
                return Err(Outcome::Refused(
                    "refused: commands edit takes no template: template is for add".into(),
                ));
            }
            let mut edited = command.clone();
            if let Some(description) = &call.description {
                edited.description = description.trim().to_owned();
            }
            if let Some(instructions) = &call.instructions {
                edited.instructions = instructions.clone();
            }
            edited
                .check(name)
                .map_err(|error| Outcome::Refused(format!("refused: {error}")))?;
            let mut says = Vec::new();
            if edited.description != command.description {
                says.push(format!(
                    "Change the description of the command /{name} to: {}",
                    edited.description
                ));
            }
            if edited.instructions != command.instructions {
                says.push(format!(
                    "Change the instructions of the command /{name} to: {}",
                    edited.instructions.trim()
                ));
                // What they were is part of what the user allows: edited meanwhile, nothing is done.
                says.push(format!("They were: {}", command.instructions.trim()));
            }
            if says.is_empty() {
                return Err(Outcome::Refused(format!(
                    "refused: this edit changes nothing of the command {name}: give description \
                     or instructions"
                )));
            }
            Ok(says)
        }
    }
}

/// The command an `add` makes, with its name: its own words, or one of Flottille's templates.
fn command_of(call: &CommandsCall) -> Result<(String, Command), Outcome> {
    let command = match &call.template {
        Some(template) => {
            if call.description.is_some() || call.instructions.is_some() {
                return Err(Outcome::Refused(
                    "refused: a template is added as it is: edit the command afterwards".into(),
                ));
            }
            commands::template(template).ok_or_else(|| {
                Outcome::Refused(format!(
                    "refused: there is no template {template}: the templates are {}",
                    commands::TEMPLATES.join(", ")
                ))
            })?
        }
        None => {
            let (Some(description), Some(instructions)) = (&call.description, &call.instructions)
            else {
                return Err(Outcome::Refused(
                    "refused: add needs name, description and instructions, or a template: \
                     {\"action\": \"add\", \"name\": \"release\", \"description\": \"Cut a \
                     release\", \"instructions\": \"...\"}; {\"action\": \"add\", \"template\": \
                     \"open-prs\"}"
                        .into(),
                ));
            };
            Command::new(description.trim(), instructions.clone())
        }
    };
    let name = match (&call.name, &call.template) {
        (Some(name), _) => name.clone(),
        (None, Some(template)) => template.clone(),
        (None, None) => named(&None, "commands", "add", "release")?.to_owned(),
    };
    command
        .check(&name)
        .map_err(|error| Outcome::Refused(format!("refused: {error}")))?;
    Ok((name, command))
}

/// `workspace` `remove` allowed by the user with the answer to discard what would be lost, which
/// is `approved`, in the state `digest` read when it was asked: the removal is refused if it finds
/// anything else.
pub async fn remove_discarding(
    daemon: &Arc<Daemon>,
    grant: &Grant,
    args: Value,
    approved: &[String],
    digest: &str,
) -> Outcome {
    let call: WorkspaceCall = match arguments("workspace", args) {
        Ok(call) => call,
        Err(refused) => return refused,
    };
    crate::workspaces::workspace_remove(
        daemon,
        &grant.agent,
        &grant.place,
        call.name.as_deref(),
        Some(approved),
        Some(digest),
        call.steps.as_deref(),
    )
    .await
}

/// Performs a call the gate let through: on the agent's own project, always. `pinned`, what its card
/// held it to (`Card::pin`).
pub async fn perform(
    daemon: &Arc<Daemon>,
    grant: &Grant,
    tool: &str,
    args: Value,
    pinned: &[String],
) -> Outcome {
    match performed(daemon, grant, tool, args, pinned).await {
        Ok(text) => Outcome::Done(text),
        Err(outcome) => outcome,
    }
}

async fn performed(
    daemon: &Arc<Daemon>,
    grant: &Grant,
    tool: &str,
    args: Value,
    pinned: &[String],
) -> Result<String, Outcome> {
    if lists_machines(tool, &args) {
        return machines_text(daemon, grant).await;
    }
    if says_done(tool, &args) {
        let call: ProjectCall = arguments(tool, args)?;
        let told = crate::done::Told {
            project: call.project,
            from: call.from,
            to: call.to,
            by: call.by,
            by_ticket: call.by_ticket == Some(true),
            fresh: call.fresh == Some(true),
        };
        return crate::done::tool(daemon, grant, told).await;
    }
    let project = own(daemon, grant)?;
    let name = project.name.clone();
    match tool {
        "skills" => {
            let call: SkillsCall = arguments(tool, args)?;
            let mut params = json!({"project": name, "name": call.name});
            for (key, value) in [
                ("description", &call.description),
                ("path", &call.path),
                ("text", &call.text),
            ] {
                if let Some(value) = value {
                    params[key] = value.clone().into();
                }
            }
            let answer = |method: &'static str, params: Value| async move {
                let call = move |daemon: &Arc<Daemon>| crate::skills::call(daemon, method, params);
                let answer = crate::daemon::aside_as(daemon, method, call);
                answer.await.map_err(refusal)
            };
            match call.action.as_str() {
                "list" => Ok(skills_text(&project)),
                "show" => {
                    let shown = answer("skill.show", params).await?;
                    Ok(skill_text(&shown))
                }
                "add" => {
                    answer("skill.add", params).await?;
                    Ok(format!(
                        "Skill {} added: skill_read reads it now, and the agents started from now \
                         on see it in their instructions.",
                        call.name.unwrap_or_default()
                    ))
                }
                "edit" => {
                    answer("skill.edit", params).await?;
                    Ok(format!(
                        "Skill {} changed: skill_read reads it as it is now.",
                        call.name.unwrap_or_default()
                    ))
                }
                "remove" => {
                    answer("skill.remove", params).await?;
                    Ok(format!("Skill {} removed.", call.name.unwrap_or_default()))
                }
                other => Err(unknown("skills", other, ACTIONS)),
            }
        }
        "tasks" => {
            let call: TasksCall = arguments(tool, args)?;
            let answer = |method: &str, params: Value| {
                crate::tasks::call(daemon, method, params).map_err(refusal)
            };
            let task = call.name.clone().unwrap_or_default();
            let unread = |error: flottille_core::Error| Outcome::Failed(error.to_string());
            match call.action.as_str() {
                "list" => {
                    let running =
                        crate::runs::running_elsewhere(daemon, &grant.agent, &grant.place)
                            .map_err(unread)?;
                    Ok(tasks_text(&project, &running))
                }
                "show" => {
                    let shown = project.tasks.get(&task).ok_or_else(|| {
                        Outcome::Refused(format!(
                            "refused: project {name} has no task named {task}: its tasks are {}",
                            listed(project.tasks.keys())
                        ))
                    })?;
                    let history =
                        crate::runs::history_said(daemon, &grant.agent, &grant.place, &task)
                            .map_err(unread)?;
                    let example = match shown.params.is_empty() {
                        true => format!("{{\"task\": \"{task}\"}}"),
                        false => format!(
                            "{{\"task\": \"{task}\", \"params\": {}}}",
                            Value::Object(flottille_core::params::example(&shown.params))
                        ),
                    };
                    Ok(format!(
                        "Task {task}: {}\nRun it with run {example}.{history}",
                        task_said(shown)
                    ))
                }
                action @ ("add" | "edit") => {
                    let mut params = json!({"project": name, "name": task});
                    if let Some(line) = &call.line {
                        params["line"] = line.clone().into();
                    }
                    if let Some(repository) = &call.repository {
                        params["repository"] = repository.clone().into();
                    }
                    for (key, value) in [
                        ("serve", call.serve),
                        ("check", call.check),
                        ("read_only", call.read_only),
                        ("ask_before_running", call.ask_before_running),
                        ("restart_after_stop", call.restart_after_stop),
                    ] {
                        if let Some(value) = value {
                            params[key] = value.into();
                        }
                    }
                    if let Some(ready) = &call.ready {
                        params["ready"] = json!(ready);
                    }
                    if let Some(down) = &call.down {
                        params["down"] = json!(down);
                    }
                    if let Some(url) = &call.url {
                        params["url"] = json!(url);
                    }
                    if let Some(needs) = &call.needs {
                        params["needs"] = json!(needs);
                    }
                    if let Some(given) = &call.params {
                        params["params"] = json!(given);
                    }
                    if let Some(then) = &call.then {
                        params["then"] = json!(then);
                    }
                    answer(&format!("task.{action}"), params)?;
                    let written = projects::load_project(daemon, &name)
                        .ok()
                        .and_then(|project| project.tasks.get(&task).map(task_said))
                        .unwrap_or_default();
                    Ok(match action {
                        "add" => format!(
                            "Task {task} added: {written}. run {{\"task\": \"{task}\"}} runs \
                             it, and the user's window has its Run button."
                        ),
                        _ => format!("Task {task} changed: {written}."),
                    })
                }
                "remove" => {
                    answer("task.remove", json!({"project": name, "name": task}))?;
                    Ok(format!("Task {task} removed."))
                }
                other => Err(unknown("tasks", other, ACTIONS)),
            }
        }
        "setup" => {
            let call: SetupCall = arguments(tool, args)?;
            let answer = |method: &str, params: Value| {
                crate::setup::call(daemon, method, params).map_err(refusal)
            };
            let number = call.number;
            match call.action.as_str() {
                "list" => return Ok(setup_text(&project)),
                "add" => answer(
                    "setup.add",
                    json!({"project": name, "step": call.step, "at": number,
                        "teardown": call.teardown}),
                )?,
                "edit" => answer(
                    "setup.edit",
                    json!({"project": name, "number": number, "step": call.step,
                        "teardown": call.teardown}),
                )?,
                "remove" => answer(
                    "setup.remove",
                    json!({"project": name, "number": number, "teardown": call.teardown}),
                )?,
                "move" => answer(
                    "setup.move",
                    json!({"project": name, "number": number, "to": call.to,
                        "teardown": call.teardown}),
                )?,
                other => return Err(unknown("setup", other, SETUP_ACTIONS)),
            };
            let saved = projects::load_project(daemon, &name).map_err(refusal)?;
            let by = match call.teardown {
                true => "torn down by it when removed",
                false => "prepared by it",
            };
            Ok(format!(
                "Saved: the workspaces created from now on are {by}; those that exist keep \
                 theirs.\n{}",
                setup_text(&saved)
            ))
        }
        "commands" => {
            let call: CommandsCall = arguments(tool, args)?;
            let answer = |method: &'static str, params: Value| async move {
                let call =
                    move |daemon: &Arc<Daemon>| crate::commands::call(daemon, method, params);
                let answer = crate::daemon::aside_as(daemon, method, call);
                answer.await.map_err(refusal)
            };
            match call.action.as_str() {
                "list" => Ok(commands_text(&project)),
                "show" => {
                    let shown =
                        answer("command.show", json!({"project": name, "name": call.name})).await?;
                    Ok(command_text(&shown))
                }
                "add" => {
                    let (command, _) = command_of(&call)?;
                    let mut params = json!({"project": name, "name": command});
                    match &call.template {
                        Some(template) => params["template"] = template.clone().into(),
                        None => {
                            params["description"] = call.description.clone().into();
                            params["instructions"] = call.instructions.clone().into();
                        }
                    }
                    answer("command.add", params).await?;
                    Ok(format!(
                        "Command {command} added: /{command} at the start of a message sends it."
                    ))
                }
                "edit" => {
                    let mut params = json!({"project": name, "name": call.name});
                    if let Some(description) = &call.description {
                        params["description"] = description.clone().into();
                    }
                    if let Some(instructions) = &call.instructions {
                        params["instructions"] = instructions.clone().into();
                    }
                    answer("command.edit", params).await?;
                    Ok(format!(
                        "Command {} changed.",
                        call.name.unwrap_or_default()
                    ))
                }
                "remove" => {
                    answer(
                        "command.remove",
                        json!({"project": name, "name": call.name}),
                    )
                    .await?;
                    Ok(format!(
                        "Command {} removed.",
                        call.name.unwrap_or_default()
                    ))
                }
                other => Err(unknown("commands", other, ACTIONS)),
            }
        }
        "workspace" => {
            let call: WorkspaceCall = arguments(tool, args)?;
            let answer = |method: &'static str, params: Value| async move {
                crate::workspaces::call(daemon.clone(), method, params)
                    .await
                    .map_err(refusal)
            };
            match call.action.as_str() {
                "list" => workspaces_text(daemon, &project),
                "show" => {
                    let workspace = named_workspace(daemon, grant, call.name.as_deref())?;
                    let ready_at = daemon
                        .read(|store| store.workspace_ready_at(workspace.id))
                        .map_err(|error| Outcome::Failed(error.to_string()))?
                        .filter(|_| workspace.state() == State::Ready);
                    Ok(workspace_text(&workspace, ready_at))
                }
                "create" => {
                    let bases = match call.base.clone() {
                        Some(base) => base
                            .by_path(&project, call.repositories.as_deref())
                            .map_err(refusal)?,
                        None => BTreeMap::new(),
                    };
                    let created = crate::workspaces::create_as_read(
                        daemon.clone(),
                        json!({"project": name, "name": call.name, "branch": call.branch,
                            "repositories": call.repositories, "bases": bases,
                            "ticket": call.ticket.flatten(), "steps": call.steps}),
                        pinned,
                    )
                    .await
                    .map_err(refusal)?;
                    let made = created["name"].as_str().unwrap_or_default();
                    Ok(format!(
                        "Workspace {made} created in {}: its worktrees are made, and its setup \
                         goes on without you; workspace {{\"action\": \"show\", \"name\": \
                         \"{made}\"}} follows it, agent_launch {{\"kind\": \"session\", \
                         \"workspace\": \"{made}\"}} starts a session there.{}",
                        created["folder"].as_str().unwrap_or_default(),
                        crate::workspaces::notes(&created)
                    ))
                }
                "prepare" => {
                    let workspace = named_workspace(daemon, grant, call.name.as_deref())?;
                    crate::workspaces::prepare_as_read(
                        daemon.clone(),
                        json!({"project": name, "name": workspace.name}),
                        pinned,
                    )
                    .await
                    .map_err(refusal)?;
                    Ok(format!(
                        "The preparation of workspace {} goes on: workspace {{\"action\": \
                         \"show\", \"name\": \"{}\"}} follows it.",
                        workspace.name, workspace.name
                    ))
                }
                "link_ticket" => {
                    let workspace = named_workspace(daemon, grant, call.name.as_deref())?;
                    answer(
                        "workspace.link_ticket",
                        json!({"project": name, "name": workspace.name, "ticket": call.ticket}),
                    )
                    .await?;
                    Ok(match call.ticket.flatten() {
                        Some(ticket) => format!(
                            "Workspace {} is linked to the ticket {ticket}: tickets {{\"action\": \
                             \"show\"}} reads it.",
                            workspace.name
                        ),
                        None => format!("Workspace {} is linked to no ticket.", workspace.name),
                    })
                }
                "rename_branch" => {
                    let workspace = named_workspace(daemon, grant, call.name.as_deref())?;
                    let renamed = answer(
                        "workspace.rename_branch",
                        json!({"project": name, "name": workspace.name, "branch": call.branch,
                            "repository": call.repository}),
                    )
                    .await?;
                    let repositories: Vec<&str> = renamed["renamed"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .collect();
                    Ok(format!(
                        "The branch of workspace {} is now {} in {}.",
                        workspace.name,
                        call.branch.unwrap_or_default(),
                        repositories.join(", ")
                    ))
                }
                "remove" => {
                    let removed = crate::workspaces::workspace_remove(
                        daemon,
                        &grant.agent,
                        &grant.place,
                        call.name.as_deref(),
                        None,
                        None,
                        call.steps.as_deref(),
                    )
                    .await;
                    match removed {
                        Outcome::Done(text) => Ok(text),
                        other => Err(other),
                    }
                }
                other => Err(unknown("workspace", other, WORKSPACE_ACTIONS)),
            }
        }
        _ => {
            let call: ProjectCall = arguments(tool, args)?;
            match call.action.as_str() {
                "settings" => {
                    let settings = projects::settings(daemon.clone(), json!({"name": name}))
                        .await
                        .map_err(refusal)?;
                    Ok(settings_text(&project, &settings))
                }
                "set_settings" => {
                    settings_says(&project, false, &call)?;
                    let tracker = match call.tracker {
                        Some(tracker) => tracker,
                        None => project.tracker.clone(),
                    };
                    let repositories: Vec<_> = (call.repositories.iter().flatten())
                        .map(|setting| setting.declared(&project))
                        .collect();
                    // Never `windows`: whether the project's runs may open windows is the user's.
                    let settings = projects::set_settings(
                        daemon.clone(),
                        json!({"name": name, "repositories": repositories, "tracker": tracker}),
                    )
                    .await
                    .map_err(refusal)?;
                    let saved = projects::load_project(daemon, &name).map_err(refusal)?;
                    Ok(format!("Saved.\n{}", settings_text(&saved, &settings)))
                }
                "rules" if crate::project_rules::of_another(daemon, grant) => {
                    Ok(crate::project_rules::said(daemon, grant, &project).text)
                }
                "rules" => Ok(rules_text(&project, &daemon.paths)),
                "about" => {
                    let shown = crate::about::show(daemon).map_err(refusal)?;
                    Ok(format!("{ABOUT_READ}\n{shown}"))
                }
                // The values were shared by the user's device on Allow, and the approval checked
                // that all machines carry them (`about_carried`): nothing is left to write.
                "set_about" if call.all == Some(true) => {
                    about_says(daemon, &call)?;
                    Ok(
                        "Saved for all machines. About you reaches the agents started from now \
                         on, on every project and every machine that does not hold its own; you, \
                         and the agents already started, keep what you were started with."
                            .to_owned(),
                    )
                }
                "set_about" => {
                    about_says(daemon, &call)?;
                    crate::about::call(daemon, "about.set", about_given(&call)).map_err(refusal)?;
                    Ok(
                        "Saved. About you reaches the agents started from now on, on every \
                         project; you, and the agents already started, keep what you were \
                         started with."
                            .to_owned(),
                    )
                }
                "set_rules" => {
                    rules_say(&project, &call)?;
                    crate::rules::set_project(
                        daemon,
                        &name,
                        call.text.as_deref(),
                        call.rules_alone,
                    )
                    .map_err(refusal)?;
                    Ok(
                        "Saved. The new rules reach the agents created from now on; you, and the \
                         agents already created, keep the rules you were created with."
                            .to_owned(),
                    )
                }
                other => Err(unknown("project", other, PROJECT_ACTIONS)),
            }
        }
    }
}

// The workspaces.

const WORKSPACE_ACTIONS: &str =
    "list, show, create, prepare, link_ticket, rename_branch and remove";

/// What a child is told of the writes of the `workspace` family but `remove`, which are not its
/// own.
pub const CHILD_WORKSPACES: &str = "refused: the agent the user talks to manages the project's \
    workspaces; you work in the place you were given: ask your parent (ask)";

/// The setup steps a call plays without the gate, as the gate judges them: creating a workspace
/// (`workspace create`, `agent_launch` with `new_workspace`) plays the project's setup, resuming
/// one (`workspace prepare`) the steps it does again. `None` for any other call, and for one that
/// does not fit (the tool refuses it).
///
/// Each with its number, its place in the project's setup for a creation (the steps left out
/// keep theirs, so that a step's number names it whatever is chosen), its place among those it
/// does again for a resumption; and with the arguments its task's values froze when the
/// workspace was made (`prepare`), which the step's line runs with: the gate judges it with them.
/// A step of the project's setup (a new workspace) gives its values in its `params`.
pub fn plays(daemon: &Daemon, grant: &Grant, tool: &str, args: &Value) -> Option<Vec<Played>> {
    let creates = match tool {
        "workspace" => match args["action"].as_str()? {
            "create" => true,
            "prepare" => false,
            _ => return None,
        },
        // A launch that also names an existing workspace makes none: the tool refuses it.
        "agent_launch" if args["new_workspace"].is_string() && args["workspace"].is_null() => true,
        _ => return None,
    };
    let project = own(daemon, grant).ok()?;
    if creates {
        // Only the steps the creation chooses run: those left out are not played.
        let steps: Option<Vec<String>> = serde_json::from_value(args["steps"].clone()).ok()?;
        return plays_new(&project, steps.as_deref());
    }
    let workspace = named_workspace(daemon, grant, args["name"].as_str()).ok()?;
    // Judged where the project is now, nothing read of where it was: the card reads that.
    let project = projects::load_project(daemon, &workspace.project).ok();
    let checkouts = Checkouts::now(&workspace, project.as_ref());
    let redone = crate::workspaces::done_but_missing(&workspace, &checkouts);
    Some(numbered_again(&workspace, &redone))
}

/// The steps of the setup of `project` a new workspace plays: those `steps` names, or those checked
/// by default when it names none.
pub fn plays_new(project: &Project, steps: Option<&[String]>) -> Option<Vec<Played>> {
    let chosen = crate::workspaces::chosen_setup(project, steps).ok()?;
    let steps = project.setup.iter().zip(chosen).enumerate();
    Some(
        steps
            .filter(|(_, (_, chosen))| *chosen)
            .map(|(at, (step, _))| Played {
                number: at + 1,
                task: match step.kind() {
                    StepKind::Task(task) => Some(task.to_owned()),
                    _ => None,
                },
                step: step.clone(),
                args: Vec::new(),
            })
            .collect(),
    )
}

/// A setup step a call plays.
pub struct Played {
    pub number: usize,
    /// The step: a task's as the line it froze when it is played again.
    pub step: SetupStep,
    /// The arguments its task's values froze after its line.
    pub args: Vec<String>,
    /// The task it runs, whose services start first.
    pub task: Option<String>,
}

/// The steps resuming a workspace does again, numbered from 1.
fn numbered_again(workspace: &Workspace, redone: &[u32]) -> Vec<Played> {
    again(workspace, redone)
        .into_iter()
        .filter_map(|step| {
            Some(Played {
                number: 0,
                step: step_of(step)?,
                args: frozen_args(step),
                task: crate::workspaces::task_of(step).map(str::to_owned),
            })
        })
        .enumerate()
        .map(|(at, played)| Played {
            number: at + 1,
            ..played
        })
        .collect()
}

/// The arguments a step's task's values froze after its line.
fn frozen_args(step: &Step) -> Vec<String> {
    match &step.action {
        Action::Run { args, .. } => args.clone(),
        _ => Vec::new(),
    }
}

/// A step of a workspace in words, its line with the arguments it runs with.
pub fn played_said(step: &SetupStep, args: &[String]) -> String {
    match (&step.run, args.is_empty()) {
        (Some(line), false) => {
            let mut shown = step.clone();
            shown.run = Some(flottille_core::params::shown(line, args));
            step_said(&shown)
        }
        _ => step_said(step),
    }
}

/// The steps a call plays, in words, numbered: what the judge reads of them.
pub fn plays_said(daemon: &Daemon, grant: &Grant, tool: &str, args: &Value) -> Vec<String> {
    plays(daemon, grant, tool, args)
        .map(|steps| numbered(&steps))
        .unwrap_or_default()
}

fn numbered(steps: &[Played]) -> Vec<String> {
    steps
        .iter()
        .map(|played| {
            let said = played_said(&played.step, &played.args);
            format!("{}. {said}", played.number)
        })
        .collect()
}

/// The steps of a workspace that resuming it does again: those not done, and the `redone` ones, whose
/// result is gone. Its worktrees are left out: they are no step of the setup.
fn again<'a>(workspace: &'a Workspace, redone: &[u32]) -> Vec<&'a Step> {
    workspace
        .steps
        .iter()
        .filter(|step| step.action != Action::Worktree)
        .filter(|step| {
            matches!(
                step.state,
                StepState::Failed | StepState::Running | StepState::Pending
            ) || redone.contains(&step.position)
        })
        .collect()
}

/// A step of a workspace as the setup step it plays: a task's step as the line it froze.
fn step_of(step: &Step) -> Option<SetupStep> {
    let mut set = SetupStep {
        repository: step.repository.clone(),
        ..SetupStep::default()
    };
    match &step.action {
        Action::Worktree => return None,
        Action::Copy { globs } => set.copy = Some(globs.clone()),
        Action::Link { path } => set.link = Some(path.clone()),
        Action::RootEntries { .. } => {
            set.root_entries = Some(true);
            set.repository = None;
        }
        Action::Run { line, .. } => set.run = Some(line.clone()),
    }
    Some(set)
}

/// The workspace a call names, or the agent's own when it names none.
fn named_workspace(
    daemon: &Daemon,
    grant: &Grant,
    name: Option<&str>,
) -> Result<Workspace, Outcome> {
    let project = &grant.place.project;
    let Some(name) = name.or(grant.place.workspace.as_deref()) else {
        return Err(Outcome::Refused(format!(
            "refused: you work in main, which is no workspace: name one, {{\"name\": \"login\"}}; \
             {}",
            names_of(daemon, project)
        )));
    };
    match daemon.read(|store| store.workspace(project, name)) {
        Ok(Some(workspace)) => Ok(workspace),
        Ok(None) => Err(Outcome::Refused(format!(
            "refused: project {project} has no workspace named {name}: {}",
            names_of(daemon, project)
        ))),
        Err(error) => Err(Outcome::Failed(error.to_string())),
    }
}

fn names_of(daemon: &Daemon, project: &str) -> String {
    let names: Vec<String> = daemon
        .read(|store| store.workspaces(Some(project)))
        .map(|all| all.into_iter().map(|w| w.name).collect())
        .unwrap_or_default();
    match names.is_empty() {
        true => "it has none".into(),
        false => format!("its workspaces are {}", names.join(", ")),
    }
}

/// The card of a call of `workspace`.
async fn workspace_card(daemon: &Daemon, grant: &Grant, args: &Value) -> Result<Card, Outcome> {
    let project = own(daemon, grant)?;
    let mine = matches!(args["action"].as_str(), Some("list" | "show"));
    if !mine && !is_root(daemon, grant) {
        return Err(Outcome::Refused(CHILD_WORKSPACES.into()));
    }
    let call: WorkspaceCall = arguments("workspace", args.clone())?;
    match call.action.as_str() {
        "remove" => removal_says(daemon, grant, &call).await.map(Card::from),
        "rename_branch" => rename_says(daemon, grant, &call).await.map(Card::from),
        "create" => creation_card(daemon, &project, &call).await,
        "prepare" => prepare_card(daemon, grant, &call).await,
        _ => workspace_says(daemon, grant, &project, &call).map(Card::from),
    }
}

/// The card of `workspace` `create`: the workspace, with the ticket it is linked to.
async fn creation_card(
    daemon: &Daemon,
    project: &Project,
    call: &WorkspaceCall,
) -> Result<Card, Outcome> {
    let name = named(&call.name, "workspace", "create", "login")?;
    let mut card = create_says(
        daemon,
        project,
        &Creation {
            name,
            repositories: &call.repositories,
            branch: call.branch.as_deref(),
            bases: &bases_of(project, call.base.clone(), call.repositories.as_deref())?,
            steps: call.steps.as_deref(),
        },
    )
    .await?;
    if let Some(Some(ticket)) = &call.ticket {
        let key = crate::tickets::accepted(project, ticket)
            .map_err(|why| Outcome::Refused(format!("refused: {why}")))?;
        card.says[0].push_str(&format!(", linked to the ticket {}", key.text()));
    }
    Ok(card)
}

/// The card of `workspace` `prepare`: the steps it plays again, each with the services its task
/// starts first, held to as those of a creation are.
async fn prepare_card(
    daemon: &Daemon,
    grant: &Grant,
    call: &WorkspaceCall,
) -> Result<Card, Outcome> {
    let workspace = named_workspace(daemon, grant, call.name.as_deref())?;
    let name = &workspace.name;
    if daemon.preparing.lock().unwrap().contains(&workspace.id) {
        let removing = daemon
            .removing_workspaces
            .lock()
            .unwrap()
            .contains(&workspace.id);
        let doing = if removing { "removed" } else { "prepared" };
        return Err(Outcome::Refused(format!(
            "refused: workspace {name} is being {doing}: workspace show follows it"
        )));
    }
    let checkouts = crate::workspaces::checkouts_now(daemon, &workspace).await;
    let redone = crate::workspaces::missing(&workspace, &checkouts)
        .await
        .map_err(Outcome::Failed)?;
    let again = numbered_again(&workspace, &redone);
    let worktrees = workspace
        .steps
        .iter()
        .any(|step| step.action == Action::Worktree && step.state != StepState::Done);
    if again.is_empty() && !worktrees {
        return Err(Outcome::Refused(format!(
            "refused: workspace {name} has nothing to resume: its setup is done"
        )));
    }
    let mut says = vec![format!(
        "Resume the preparation of the workspace {name}, from where it stopped"
    )];
    if again.is_empty() {
        return Ok(Card::from(says));
    }
    says.push("These steps of its setup run again, without the gate:".into());
    let first = says.len();
    says.extend(numbered(&again));
    let mut card = Card::from(says);
    let services = crate::services::load(daemon).unwrap_or_default();
    let project = projects::load_project(daemon, &workspace.project).ok();
    let mut pins = Vec::new();
    for (at, played) in again.iter().enumerate() {
        // The line is the one frozen; what the task needs is read as it is now.
        let Some(task) = played
            .task
            .as_ref()
            .and_then(|task| project.as_ref()?.tasks.get(task))
        else {
            continue;
        };
        for starts in crate::services::needs_said(daemon, &task.needs) {
            card.says[first + at].push_str(&format!(". {starts}"));
        }
        let what = json!([played.step.run, played.args]);
        pins.extend(crate::services::pin(daemon, &services, &what, &task.needs));
    }
    card.pin = (!pins.is_empty()).then(|| json!(pins).to_string());
    Ok(card)
}

/// What a call of `workspace` that neither makes, prepares nor removes one changes, in words, once
/// it can be done.
fn workspace_says(
    daemon: &Daemon,
    grant: &Grant,
    project: &Project,
    call: &WorkspaceCall,
) -> Result<Vec<String>, Outcome> {
    let action = call.action.as_str();
    if ![
        "list",
        "show",
        "create",
        "prepare",
        "link_ticket",
        "rename_branch",
        "remove",
    ]
    .contains(&action)
    {
        return Err(unknown("workspace", action, WORKSPACE_ACTIONS));
    }
    match action {
        "list" => Ok(Vec::new()),
        _ => {
            let workspace = named_workspace(daemon, grant, call.name.as_deref())?;
            let name = &workspace.name;
            match action {
                "show" => Ok(Vec::new()),
                _ => {
                    let ticket = match &call.ticket {
                        Some(Some(ticket)) => ticket,
                        Some(None) => {
                            let Some(was) = &workspace.ticket else {
                                return Err(Outcome::Refused(format!(
                                    "refused: workspace {name} is linked to no ticket"
                                )));
                            };
                            return Ok(vec![format!(
                                "Unlink the workspace {name} from the ticket {was}"
                            )]);
                        }
                        None => {
                            return Err(Outcome::Refused(
                                "refused: link_ticket needs ticket (null unlinks): \
                                 {\"action\": \"link_ticket\", \"name\": \"login\", \
                                 \"ticket\": \"#123\"}"
                                    .into(),
                            ));
                        }
                    };
                    let key = crate::tickets::accepted(project, ticket)
                        .map_err(|why| Outcome::Refused(format!("refused: {why}")))?;
                    let was = workspace
                        .ticket
                        .as_ref()
                        .map_or(String::new(), |was| format!(" (it was {was})"));
                    Ok(vec![format!(
                        "Link the workspace {name} to the ticket {}{was}",
                        key.text()
                    )])
                }
            }
        }
    }
}

/// The base an agent chose, by repository path: nothing when it chose none.
fn bases_of(
    project: &Project,
    base: Option<crate::workspaces::BaseChoice>,
    repositories: Option<&[String]>,
) -> Result<BTreeMap<String, String>, Outcome> {
    base.map_or_else(
        || Ok(BTreeMap::new()),
        |base| base.by_path(project, repositories).map_err(refusal),
    )
}

/// A workspace a call creates, as `workspace create` and `agent_launch` with `new_workspace`
/// name it.
struct Creation<'a> {
    name: &'a str,
    repositories: &'a Option<Vec<String>>,
    branch: Option<&'a str>,
    bases: &'a BTreeMap<String, String>,
    /// The labels of the setup steps it runs; those checked by default when none.
    steps: Option<&'a [String]>,
}

/// What creating a workspace does, in words, or the refusal of one that cannot be made: the
/// workspace, then each step of the setup, checked or not, and the services a task's step starts
/// first.
async fn create_says(
    daemon: &Daemon,
    project: &Project,
    creation: &Creation<'_>,
) -> Result<Card, Outcome> {
    let Creation {
        name,
        repositories,
        branch,
        bases,
        steps,
    } = *creation;
    if !flottille_core::project::valid_name(name) {
        return Err(Outcome::Refused(format!(
            "refused: {name} is not a name for a workspace: use 1 to 64 letters, digits, dots, \
             dashes or underscores, starting with a letter or a digit"
        )));
    }
    if let Some(why) = flottille_core::workspace::reserved(name) {
        return Err(Outcome::Refused(format!("refused: {why}")));
    }
    if let Ok(Some(_)) = daemon.read(|store| store.workspace(&project.name, name)) {
        return Err(Outcome::Refused(format!(
            "refused: project {} already has a workspace named {name}: choose another name",
            project.name
        )));
    }
    let known = |path: &String| project.repositories.iter().any(|r| &r.path == path);
    if let Some(unknown) = repositories.iter().flatten().find(|path| !known(path)) {
        return Err(Outcome::Refused(format!(
            "refused: {unknown} is not a repository of project {}: its repositories are {}",
            project.name,
            listed(project.repositories.iter().map(|r| &r.path))
        )));
    }
    // A base the workspace cannot use is refused here, from what is known without the network:
    // whether its remote has the branch is read when the workspace is made.
    let refused = |failure: crate::projects::Failure| {
        Outcome::Refused(format!("refused: {}", failure.message))
    };
    let used =
        crate::workspaces::taken_repositories(project, repositories.as_deref()).map_err(refused)?;
    for (path, base) in bases {
        if !known(path) {
            return Err(Outcome::Refused(format!(
                "refused: {path} is not a repository of project {}: its repositories are {}",
                project.name,
                listed(project.repositories.iter().map(|r| &r.path))
            )));
        }
        if !used.contains(path) {
            return Err(Outcome::Refused(format!(
                "refused: a base is chosen for {path}, which the workspace does not take"
            )));
        }
        crate::workspaces::check_branch(&project.folder, base)
            .await
            .map_err(refused)?;
    }
    let taken = match repositories {
        Some(paths) => format!("with the repositories {}", paths.join(", ")),
        None => "with the project's default repositories".into(),
    };
    let named = branch.is_some();
    let branch = branch.map_or_else(|| project.default_branch(name), str::to_owned);
    // Outside the format, only a branch the workspace may resume is left to the creation to judge.
    if let Some(why) = project.branch_refusal(&branch)
        && !(named
            && crate::workspaces::may_resume(project, repositories.as_deref(), &branch).await)
    {
        return Err(Outcome::Refused(format!(
            "refused: {why}: give a branch that does"
        )));
    }
    let mut says = vec![format!(
        "Create the workspace {name} on the branch {branch}, {taken}"
    )];
    says.extend(bases.iter().map(|(path, base)| {
        format!("The repository {path} starts from {base}, in place of its base rule")
    }));
    // Read again after the last wait: the setup said is the one held to.
    let project = &projects::load_project(daemon, &project.name).map_err(refused)?;
    let chosen = crate::workspaces::chosen_setup(project, steps).map_err(refused)?;
    // The services a step starts first, by its line: said on it, and held to by none.
    let mut started = Vec::new();
    // The line of a step's task, which the step only names: said on it, and held to by the pin.
    let mut pins = Vec::new();
    let services = crate::services::load(daemon).unwrap_or_default();
    match project.setup.is_empty() {
        true => says.push("The project has no setup: nothing else runs.".into()),
        false => {
            says.push("Its setup then runs, without the gate, the steps checked:".into());
            // One line a step, checked or not: the user's answer chooses them again.
            let names = flottille_core::project::setup_names(&project.setup);
            for ((step, name), chosen) in project.setup.iter().zip(names).zip(chosen) {
                let checked = match chosen {
                    true => SETUP_CHECKED,
                    false => SETUP_UNCHECKED,
                };
                let (runs, pin) = task_step(daemon, &services, project, step);
                started.push((says.len(), runs));
                pins.extend(pin);
                says.push(format!("{checked}“{name}”: {}", step_said(step)));
            }
        }
    }
    let mut card = Card::from(says);
    for (at, starts) in started {
        card.says[at].push_str(&starts);
    }
    card.pin = (!pins.is_empty()).then(|| json!(pins).to_string());
    Ok(card)
}

/// What a step of the setup of `project` that runs a task runs, which it only names: the task's line
/// and the services it starts first, after the words of the step, and their pin. Nothing for any
/// other step, whose words say it all.
fn task_step(
    daemon: &Daemon,
    services: &BTreeMap<String, flottille_core::service::Service>,
    project: &Project,
    step: &SetupStep,
) -> (String, Vec<String>) {
    let StepKind::Task(name) = step.kind() else {
        return Default::default();
    };
    let Some(task) = project.tasks.get(name) else {
        return Default::default();
    };
    let args = flottille_core::params::arguments(name, &task.params, Some(&step.params))
        .unwrap_or_default();
    let line = crate::runs::visible(&flottille_core::params::shown(&task.line, &args));
    let at = match (&step.repository, step.for_each_repository) {
        (None, false) => format!(
            " in {}",
            task.repository.as_deref().unwrap_or("the workspace folder")
        ),
        _ => String::new(),
    };
    let mut said = format!(". It runs `{line}`{at}");
    for starts in crate::services::needs_said(daemon, &task.needs) {
        said.push_str(&format!(". {starts}"));
    }
    let what = json!([task.line, args, task.repository, project.variables]);
    let pin = crate::services::pin(daemon, services, &what, &task.needs);
    (said, pin)
}

/// The `steps` of the setup of `project` that a launch from another machine plays, one line each as
/// a creation here says them, and what the user's answer, or the judge's, holds them to
/// (`services::same`).
pub fn plays_held(
    daemon: &Daemon,
    project: &Project,
    steps: &[Played],
) -> (Vec<String>, Vec<String>) {
    let services = crate::services::load(daemon).unwrap_or_default();
    let mut says = Vec::new();
    let mut pins = Vec::new();
    for played in steps {
        let (runs, pin) = task_step(daemon, &services, project, &played.step);
        let said = step_said(&played.step);
        says.push(format!("{}. {said}{runs}", played.number));
        pins.extend(crate::services::pin(
            daemon,
            &services,
            &json!(played.step),
            &[],
        ));
        pins.extend(pin);
    }
    if !says.is_empty() {
        says.insert(0, "Its setup then runs, without the gate:".to_owned());
    }
    (says, pins)
}

/// What a child is told of `agent_launch` with `root`.
pub const CHILD_ROOTS: &str = "refused: only the agent the user talks to starts a session; a \
    helper's work stays in its tree, under its parent: ask your parent (ask)";

/// The line of a launch's card that says the account it names.
pub(crate) fn account_says(account: &str) -> String {
    format!("On the account \"{account}\"")
}

/// The card of an `agent_launch`, with the account it names after what it starts.
async fn launch_says(daemon: &Daemon, grant: &Grant, args: &Value) -> Result<Card, Outcome> {
    let mut card = launch_card(daemon, grant, args).await?;
    let caller = daemon.read(|store| store.agent(&grant.agent));
    if let Ok(Some(caller)) = caller
        && let Some(account) = crate::tree::account_named(daemon, &caller, args)?
        && !card.says.is_empty()
    {
        card.says.insert(1, account_says(&account));
    }
    Ok(card)
}

/// What `agent_launch` does, in words, when it is judged: with `new_workspace`, as `workspace
/// create` says it, since it creates the workspace the same way; with `root`, the session it
/// starts for the user and its first message whole. Nothing for any other launch. Only a root
/// starts a root: a child doing so would leave its tree, its parent and its parent's sight.
async fn launch_card(daemon: &Daemon, grant: &Grant, args: &Value) -> Result<Card, Outcome> {
    let root = crate::tree::starts_session(args);
    if root && !is_root(daemon, grant) {
        return Err(Outcome::Refused(CHILD_ROOTS.into()));
    }
    // Only the daemon of a bot of another machine names its launch (`across::Named`).
    if !args["launch"].is_null() && !crate::across::is_stand_in(&grant.agent) {
        return Err(Outcome::Invalid(
            "refused: the arguments do not fit agent_launch: unknown field `launch`; see its \
             input schema"
                .into(),
        ));
    }
    // A bot's launch on another machine names the project whose checkout is copied there, and
    // its own agent the project of its scope it reads in: a bot has no project of its own.
    let bot = crate::bots::acts_as_bot(daemon, &grant.agent);
    let mut checked = args.clone();
    if bot
        && (!args["machine"].is_null() || !root)
        && let Some(checked) = checked.as_object_mut()
    {
        checked.remove("project");
    }
    let from = (
        grant.place.project.as_str(),
        grant.place.workspace.as_deref(),
    );
    crate::tree::launch_refusal(from.0, from.1, &checked)?;
    let starts = crate::starts::chosen(daemon, &grant.agent, from, args).await?;
    // A child says nothing to the user, a bot's as any other.
    if bot && !root {
        return Ok(Card::of_arguments(Vec::new()));
    }
    // Judged by the machine it starts on, with its own words.
    if !args["machine"].is_null() {
        return Ok(Card::of_arguments(Vec::new()));
    }
    if let Some(elsewhere) = crate::tree::launched_elsewhere(&grant.place.project, args) {
        return launch_elsewhere_says(daemon, grant, elsewhere, args, starts).await;
    }
    let title = args["title"].as_str().unwrap_or_default();
    let mut card = match (args["new_workspace"].as_str(), args["workspace"].is_null()) {
        (Some(name), true) => {
            let project = own(daemon, grant)?;
            let repositories: Option<Vec<String>> =
                serde_json::from_value(args["repositories"].clone()).unwrap_or_default();
            let branch = args["branch"].as_str();
            let steps: Option<Vec<String>> =
                serde_json::from_value(args["steps"].clone()).unwrap_or_default();
            let mut card = create_says(
                daemon,
                &project,
                &Creation {
                    name,
                    repositories: &repositories,
                    branch,
                    bases: &BTreeMap::new(),
                    steps: steps.as_deref(),
                },
            )
            .await?;
            starts_said(&mut card, starts).await;
            let whose = match args["kind"].as_str() {
                Some("led") => "a child session of this agent",
                Some("handed") => "a session of the user's",
                _ => "a helper",
            };
            card.says[0].push_str(&format!(", for {whose}: \"{title}\""));
            card
        }
        _ if root => {
            let named = args["workspace"].as_str();
            let main = match named {
                Some(name) => crate::tree::names_main(daemon, &own(daemon, grant)?.name, name),
                None => false,
            };
            let place = match named.or(grant.place.workspace.as_deref()) {
                Some(name) if !main => format!("the workspace {name}"),
                _ => "main, the project folder".to_owned(),
            };
            vec![match args["kind"].as_str() {
                Some("led") => format!(
                    "Start a child session of this agent in {place}: \"{title}\", which the user \
                     sees and may talk to"
                ),
                _ => format!(
                    "Start a session for the user in {place}: \"{title}\", theirs, not a child of \
                     this agent"
                ),
            }]
            .into()
        }
        _ => return Ok(Card::of_arguments(Vec::new())),
    };
    if root {
        card.says.push(format!(
            "{}{}",
            flottille_core::approval::FIRST_MESSAGE,
            args["brief"].as_str().unwrap_or_default()
        ));
    }
    Ok(card)
}

/// Says on the `card` of a workspace made for a session where it starts. Not held to: the choice is
/// the call's own argument, and what it leads to (a commit, the files changed) moves on while the
/// request waits.
async fn starts_said(card: &mut Card, starts: Option<crate::starts::Chosen>) {
    if let Some(starts) = starts {
        card.says.splice(1..1, starts.says().await);
    }
}

/// What a launch in another project does, in words, for the user who decides it every time: the
/// two projects and the caller, the kind, the place in that project and the first message whole
/// (`docs/tools.md`, "Sessions an agent starts"). A project that is not registered is refused
/// before anything is asked.
async fn launch_elsewhere_says(
    daemon: &Daemon,
    grant: &Grant,
    elsewhere: &str,
    args: &Value,
    starts: Option<crate::starts::Chosen>,
) -> Result<Card, Outcome> {
    let project = projects::load_project(daemon, elsewhere).map_err(|failure| {
        Outcome::Refused(format!(
            "refused: {}: agent_launch starts a session in a registered project only",
            failure.message
        ))
    })?;
    let caller = daemon
        .read(|store| store.agent(&grant.agent))
        .map_err(|error| Outcome::Failed(error.to_string()))?
        .ok_or_else(|| Outcome::Failed(format!("there is no agent {}", grant.agent)))?;
    let title = args["title"].as_str().unwrap_or_default();
    let whose = match args["kind"].as_str() {
        Some("led") => {
            "its child, a session of that project the user sees and may talk to, which asks it \
            its questions and wakes it"
        }
        _ => "for the user, theirs",
    };
    // A bot of another machine is stood in for here: named by its id there, and its machine.
    let asker =
        crate::across::stand_in_name(&caller).unwrap_or_else(|| format!("agent {}", caller.id));
    let mut card = Card::of_arguments(Vec::new());
    let place = match (args["new_workspace"].as_str(), args["workspace"].as_str()) {
        (Some(name), None) => {
            let repositories: Option<Vec<String>> =
                serde_json::from_value(args["repositories"].clone()).unwrap_or_default();
            let steps: Option<Vec<String>> =
                serde_json::from_value(args["steps"].clone()).unwrap_or_default();
            // The services its setup starts are told as that project's own place reaches them.
            card = create_says(
                daemon,
                &project,
                &Creation {
                    name,
                    repositories: &repositories,
                    branch: args["branch"].as_str(),
                    bases: &BTreeMap::new(),
                    steps: steps.as_deref(),
                },
            )
            .await?;
            starts_said(&mut card, starts).await;
            card.says[0].push_str(&format!(" of project {}", project.name));
            format!("the new workspace {name}")
        }
        (None, Some(name)) if !crate::tree::names_main(daemon, &project.name, name) => {
            if !matches!(
                daemon.read(|store| store.workspace(&project.name, name)),
                Ok(Some(_))
            ) {
                return Err(Outcome::Refused(format!(
                    "refused: project {} has no workspace {name}: name one of its workspaces, \
                     main for its folder, or new_workspace for a new one",
                    project.name
                )));
            }
            format!("its workspace {name}")
        }
        _ => "main, its project folder".to_owned(),
    };
    // Both say the call's arguments, the second with the title of who asks.
    card.says.push(format!(
        "{}{}",
        flottille_core::approval::FIRST_MESSAGE,
        args["brief"].as_str().unwrap_or_default()
    ));
    card.says.insert(
        0,
        format!(
            "{}'s session {} asks to start a session in {}: \"{title}\", {whose}, in {place}, \
             with that project's own tools, settings and vault entries (asked by {asker})",
            grant.place.project,
            match &caller.title {
                Some(title) => format!("\"{title}\""),
                None => asker.clone(),
            },
            project.name,
        ),
    );
    Ok(card)
}

/// What `session_send` does, in words: the session written to and the text whole, or, for its
/// first message to a session it did not start, the leave it asks with that message; or the
/// refusal of a session the caller may not write to, before anything is asked.
fn session_says(daemon: &Daemon, grant: &Grant, args: &Value) -> Result<Vec<String>, Outcome> {
    let asked: crate::tree::SessionSend = arguments("session_send", args.clone())?;
    let caller = daemon
        .read(|store| store.agent(&grant.agent))
        .map_err(|error| Outcome::Failed(error.to_string()))?
        .ok_or_else(|| Outcome::Failed(format!("there is no agent {}", grant.agent)))?;
    let (session, relation) = crate::tree::session_of(daemon, &caller, &asked)?;
    let whose = match relation {
        Relation::Started => "which you started",
        Relation::StartedYou => "the agent that started this session",
        Relation::Leave => "which the user let you write to",
        Relation::Scope => "a session of your scope",
        Relation::NoLeave if session.project != caller.project => {
            let (writer, reached) = crate::tree::sessions_across(daemon, &caller, &session);
            return Ok(vec![
                format!(
                    "Let the session {writer} read and write to {reached}, from now on without \
                     asking you"
                ),
                format!("Its first message: {}", asked.text),
            ]);
        }
        Relation::NoLeave => {
            return Ok(vec![
                format!(
                    "Let the session {} write to {}",
                    crate::tree::named(&caller),
                    crate::tree::other_session(daemon, &session)
                ),
                format!("Its first message: {}", asked.text),
            ]);
        }
    };
    let mut says = vec![format!(
        "Send to the session {}, {whose}: {}",
        crate::tree::named(&session),
        asked.text
    )];
    if let Some(seq) = asked.answers {
        says.push(format!("It answers its question #{seq} to you"));
    }
    Ok(says)
}

/// The project's workspaces, a line each.
fn workspaces_text(daemon: &Daemon, project: &Project) -> Result<String, Outcome> {
    let all = daemon
        .read(|store| store.workspaces(Some(&project.name)))
        .map_err(|error| Outcome::Failed(error.to_string()))?;
    if all.is_empty() {
        return Ok(format!(
            "Project {} has no workspace yet: workspace {{\"action\": \"create\", \"name\": \
             \"login\"}} makes one.",
            project.name
        ));
    }
    let mut text = format!("The workspaces of project {}:\n", project.name);
    for workspace in &all {
        text.push_str(&format!("- {}\n", workspace_line(workspace)));
    }
    Ok(text)
}

/// A workspace in a line: its state, branch, repositories and ticket.
fn workspace_line(workspace: &Workspace) -> String {
    let state = match workspace.state() {
        State::Preparing => "preparing",
        State::Failed => "its preparation failed",
        State::Ready => "ready",
    };
    let repositories: Vec<&str> = workspace
        .repositories
        .iter()
        .map(|r| r.path.as_str())
        .collect();
    let ticket = workspace
        .ticket
        .as_ref()
        .map_or(String::new(), |ticket| format!(", ticket {ticket}"));
    format!(
        "{}: {state}, branch {}, repositories {}{ticket}",
        workspace.name,
        workspace.branch,
        repositories.join(", ")
    )
}

/// A workspace whole: its line, its folder, and each step of its preparation with its state.
fn workspace_text(workspace: &Workspace, ready_at: Option<u64>) -> String {
    let mut text = format!(
        "Workspace {}\nFolder: {}\nIts preparation:\n",
        workspace_line(workspace),
        workspace.folder.display()
    );
    for (at, step) in workspace.steps.iter().enumerate() {
        let what = match step_of(step) {
            Some(set) => played_said(&set, &frozen_args(step)),
            None => format!("the copy of {}", step.repository.as_deref().unwrap_or(".")),
        };
        let took = step
            .duration_ms
            .map_or(String::new(), |took| format!(" · {}", took_said(took)));
        text.push_str(&format!(
            "{}. {what}: {}{took}\n",
            at + 1,
            step.state.as_str()
        ));
        if let Some(failure) = &step.failure {
            text.push_str(&format!(
                "   {}: {}\n",
                failure.doing,
                failure.output.trim_end()
            ));
        }
    }
    if let Some(at) = ready_at {
        text.push_str(&format!(
            "Ready in {}, from the request.\n",
            took_said(at.saturating_sub(workspace.created_at))
        ));
    }
    if workspace.state() == State::Failed {
        text.push_str(&format!(
            "workspace {{\"action\": \"prepare\", \"name\": \"{}\"}} resumes it once the cause \
             is fixed.\n",
            workspace.name
        ));
    }
    text
}

const PROJECT_ACTIONS: &str =
    "settings, set_settings, rules, set_rules, about, set_about, machines and done";

/// Whether a call lists the user's machines: it is of no project, and a bot, which has none, makes
/// it too.
fn lists_machines(tool: &str, args: &Value) -> bool {
    tool == "project" && args["action"] == "machines"
}

/// Whether a call reads what was done between two dates (`done`): a bot, which has no project,
/// makes it of its scope.
fn says_done(tool: &str, args: &Value) -> bool {
    tool == "project" && args["action"] == "done"
}

/// Refuses an argument of `done` given to another action of `project`: dropped without a word, a
/// `project` would leave the call acting on the agent's own while it named another.
fn only_done_takes(tool: &str, args: &Value) -> Result<(), Outcome> {
    if tool != "project" || says_done(tool, args) {
        return Ok(());
    }
    let done = ["project", "from", "to", "by", "by_ticket", "fresh"];
    match done.into_iter().find(|name| args.get(name).is_some()) {
        Some("project") => Err(Outcome::Invalid(
            "refused: the arguments do not fit project: only rules and done take `project`; see \
             its input schema"
                .into(),
        )),
        Some(name) => Err(Outcome::Invalid(format!(
            "refused: the arguments do not fit project: only done takes `{name}`; see its input \
             schema"
        ))),
        None => Ok(()),
    }
}

/// The user's machines as `remote.machines` says them to the window: each one's name, role, state
/// and agent providers with their accounts, never its key nor how it is reached; and of the caller's projects, those
/// it has and those a launch brings there.
async fn machines_text(daemon: &Arc<Daemon>, grant: &Grant) -> Result<String, Outcome> {
    if daemon.link().is_none() {
        let here = daemon.clone();
        let own = crate::timings::spawn_blocking(move || {
            let models = crate::named_models::here(&here);
            (crate::accounts::to_name(&here), models)
        });
        let (accounts, models) = own.await.unwrap_or_default();
        return Ok(format!(
            "This machine is linked to no other (remote is off): machine takes no name.{}{}",
            accounts_lines(&accounts),
            crate::named_models::lines(&models)
        ));
    }
    let read = crate::link::call(daemon.clone(), "remote.machines", json!({}))
        .await
        .map_err(refusal)?;
    let mut text = "The user's machines. agent_launch and bot_create take as machine the name of \
                    another one that is a runner and online."
        .to_owned();
    let (names, runners, models) = {
        let (daemon, caller) = (daemon.clone(), grant.agent.clone());
        let own = grant.place.project.clone();
        crate::timings::spawn_blocking(move || {
            (
                crate::bots::launches_in(&daemon, &caller, &own),
                crate::link::projects_elsewhere(&daemon),
                crate::named_models::here(&daemon),
            )
        })
        .await
        .unwrap_or_default()
    };
    let remote = crate::link::remote_of(daemon).ok();
    let here: Vec<Project> = names
        .iter()
        .filter_map(|name| projects::load_project(daemon, name).ok())
        .collect();
    text.push_str(&machine_line(&read["this"], true));
    if !here.is_empty() {
        let has: Vec<&str> = here.iter().map(|project| project.name.as_str()).collect();
        text.push_str(&format!("; has {}", has.join(", ")));
    }
    text.push_str(&accounts_lines(&accounts_of(&read["this"])));
    text.push_str(&crate::named_models::lines(&models));
    // What each project a launch would bring needs there, read once.
    let mut needs: BTreeMap<&str, String> = BTreeMap::new();
    let mut brings = false;
    for machine in read["machines"].as_array().into_iter().flatten() {
        text.push_str(&machine_line(machine, false));
        let mut accounts = accounts_lines(&accounts_of(machine));
        if let (Some(remote), Some(name)) = (&remote, machine["name"].as_str()) {
            accounts.push_str(&crate::named_models::lines(&remote.models_of(name)));
        }
        let Some(runner) = runners.iter().find(|r| machine["name"] == r.name.as_str()) else {
            text.push_str(&accounts);
            continue;
        };
        let has: Vec<String> = runner
            .projects
            .iter()
            .filter(|(name, _)| names.contains(name))
            .map(|(name, remotes)| match remotes.is_empty() {
                true => format!("{name} (no remote there)"),
                false => name.clone(),
            })
            .collect();
        if !has.is_empty() {
            text.push_str(&format!("; has {}", has.join(", ")));
        }
        let mut brought = Vec::new();
        for project in &here {
            if runner
                .projects
                .iter()
                .any(|(name, _)| *name == project.name)
            {
                continue;
            }
            if !needs.contains_key(project.name.as_str()) {
                needs.insert(&project.name, needed_there(project).await);
            }
            brought.push(format!("{}{}", project.name, needs[project.name.as_str()]));
        }
        if !brought.is_empty() {
            brings = true;
            text.push_str(&format!("; a launch brings {}", brought.join(", ")));
        }
        text.push_str(&accounts);
    }
    if brings {
        text.push_str(&format!(
            "\nagent_launch with machine takes a project it brings there at once, code and \
             settings: nothing is to be added by hand; {}.",
            crate::starts::SAY_IT
        ));
        if needs.values().any(|needed| !needed.is_empty()) {
            text.push_str(
                " A file one needs comes from the vault: the launch waits for the user, whose \
                 card shares it.",
            );
        }
        text.push(' ');
        text.push_str(&crate::bots::brought("<machine>"));
    }
    Ok(text)
}

/// The accounts of a machine of `remote.machines`: none for one that is off, or of before.
fn accounts_of(machine: &Value) -> Vec<flottille_link::OfferedAccount> {
    serde_json::from_value(machine["accounts"].clone()).unwrap_or_default()
}

/// A line for each program of a machine, under its own: the program's accounts, by the names a
/// launch takes them by.
fn accounts_lines(accounts: &[flottille_link::OfferedAccount]) -> String {
    let mut text = String::new();
    let mut program = "";
    for account in accounts {
        match account.provider == program {
            true => text.push_str(", "),
            false => text.push_str(&format!("\n  accounts of {}: ", account.provider)),
        }
        program = &account.provider;
        let mut said = Vec::new();
        if account.default {
            said.push("the default one".to_owned());
        }
        said.push(match account.signed_out {
            true => "signed out".to_owned(),
            false => "signed in".to_owned(),
        });
        if account.limited {
            let until = account
                .until
                .and_then(flottille_core::provider::reset_dated);
            said.push(match until {
                Some(when) => format!("at its usage limit until {when}"),
                None => "at its usage limit".to_owned(),
            });
        }
        text.push_str(&format!("{} ({})", account.name, said.join(", ")));
    }
    text
}

/// The files the setup of `project` copies, which a launch that brings it to another machine lays
/// there from the vault, as its line says them; nothing when it copies none. Its folder may be on
/// a disk that does not answer, which holds the listing 2 seconds at most.
async fn needed_there(project: &Project) -> String {
    if project.setup.iter().all(|step| step.copy.is_none()) {
        return String::new();
    }
    let paths: Vec<String> = project
        .repositories
        .iter()
        .map(|repository| repository.path.clone())
        .collect();
    let project = project.clone();
    let reading =
        crate::timings::spawn_blocking(move || crate::travelled::copied(&project, &paths));
    match tokio::time::timeout(std::time::Duration::from_secs(2), reading).await {
        Ok(Ok(files)) if files.is_empty() => String::new(),
        Ok(Ok(files)) => format!(
            " (needs {} from the vault)",
            crate::travelled::listed(&files)
        ),
        _ => " (the files its setup copies could not be read)".to_owned(),
    }
}

/// A machine of `remote.machines` as an agent reads it.
fn machine_line(machine: &Value, this: bool) -> String {
    let name = machine["name"].as_str().unwrap_or("not paired yet");
    let role = machine["role"].as_str().unwrap_or("role not known");
    let state = match this {
        true => "online",
        false => machine["state"].as_str().unwrap_or("offline"),
    };
    let offered: Option<Vec<String>> =
        serde_json::from_value(machine["offers"]["agents"].clone()).unwrap_or_default();
    let agents = offered.map(|agents| crate::accounts::programs(&agents, &accounts_of(machine)));
    let runs = match agents {
        _ if ["controller", "viewer"].contains(&role) => "runs no agent for the others".to_owned(),
        Some(agents) if agents.is_empty() => "no agent provider signed in".to_owned(),
        Some(agents) => format!("runs {}", agents.join(", ")),
        None if state == "online" => "has not said yet what it runs".to_owned(),
        None => "what it runs is said once it is back".to_owned(),
    };
    let here = if this { " (this machine)" } else { "" };
    format!("\n- {name}{here}: {role}, {state}, {runs}")
}

/// What `about` says before what `about.show` answers.
const ABOUT_READ: &str = "About you, as about.show answers it: what every agent started from now \
    on reads (yours is in your instructions). set_about proposes a change of this machine's, which \
    only the user can allow; set_about with all: true proposes the values of all machines, which \
    the user's device signs when they allow it.";

/// The fields of a `set_about`, as `about.set` takes them.
fn about_given(call: &ProjectCall) -> Value {
    let mut params = json!({});
    for (key, text) in [
        ("name", &call.name),
        ("pronouns", &call.pronouns),
        ("notes", &call.notes),
    ] {
        if let Some(text) = text {
            params[key] = json!(text);
        }
    }
    params
}

/// Whether a call proposes a change of the values of all machines (`set_about {all: true}`): the
/// user's Allow is the device's signed `about.share`, so its approval is checked against the
/// values all machines then carry ([`about_carried`]), not against its card's words, whose
/// "Before" the share itself changes.
pub fn sets_about_for_all(tool: &str, args: &Value) -> bool {
    tool == "project" && args["action"] == "set_about" && args["all"] == true
}

/// The fields a `set_about {all: true}` proposes, whole: what the window signs on Allow, which the
/// request's recorded arguments (cut to their length) could not carry.
pub fn about_fields(args: &Value) -> Vec<(&'static str, String)> {
    ["name", "pronouns", "notes"]
        .into_iter()
        .filter_map(|key| Some((key, args[key].as_str()?.to_owned())))
        .collect()
}

/// Whether the values of all machines carry what a `set_about {all: true}` proposed, as a machine
/// keeps each field: else why its approval stands for nothing.
pub fn about_carried(daemon: &Daemon, args: &Value) -> Result<(), String> {
    let shown = crate::about::show(daemon).map_err(|failure| failure.message)?;
    let missing: Vec<&str> = about_fields(args)
        .into_iter()
        .filter(|(key, text)| {
            crate::about::received(key, text).as_deref() != shown["all"][*key].as_str()
        })
        .map(|(key, _)| key)
        .collect();
    match missing.is_empty() {
        true => Ok(()),
        false => Err(format!(
            "the values of all machines do not carry it ({}): they change only as the request \
             the user's device signs on Allow, in the window",
            missing.join(", ")
        )),
    }
}

/// Whether the user reads each field of a `set_about` on its card as it would be kept: a field
/// the card masks (a secret, a value of the environment or the vault) would be shown, and signed
/// for all machines, as other than what the agent proposed; an invisible character (zero width,
/// a bidi control) would hide or reorder what the user reads. Refused at once, never saying the
/// value.
fn about_shown_whole(call: &ProjectCall, place: &Place) -> Result<(), Outcome> {
    for (key, text) in [
        ("name", &call.name),
        ("pronouns", &call.pronouns),
        ("notes", &call.notes),
    ] {
        let Some(text) = text else { continue };
        let holds = match key {
            "notes" => "hold",
            _ => "holds",
        };
        if text.chars().any(invisible) {
            return Err(Outcome::Refused(format!(
                "refused: set_about's {key} {holds} an invisible character (zero width or a \
                 direction control), which the user could not see on the card: send the text \
                 without it"
            )));
        }
        if crate::mcp::masked(text, place) != *text {
            return Err(Outcome::Refused(format!(
                "refused: set_about's {key} {holds} a value Flottille masks (a secret, or a value of \
                 the environment or the vault), which the user could not read on the card: keep \
                 secrets in the vault and name the entry instead"
            )));
        }
    }
    Ok(())
}

/// A character that takes no width or changes the direction of what follows it.
fn invisible(c: char) -> bool {
    matches!(
        c,
        '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

/// What `set_about` changes, each field before and after, or the refusal `about.set` would give
/// (`about.share`'s without a hub, for all machines).
fn about_says(daemon: &Daemon, call: &ProjectCall) -> Result<Vec<String>, Outcome> {
    if call.text.is_some()
        || call.rules_alone.is_some()
        || call.repositories.is_some()
        || call.tracker.is_some()
    {
        return Err(Outcome::Refused(
            "refused: set_about takes name, pronouns and notes only".into(),
        ));
    }
    let (name, pronouns, notes) = crate::about::given(about_given(call)).map_err(refusal)?;
    if name.is_none() && pronouns.is_none() && notes.is_none() {
        return Err(Outcome::Refused(
            "refused: set_about needs name, pronouns or notes: {\"action\": \"set_about\", \
             \"notes\": \"Answer in French.\"}, each the field whole; about reads the current \
             ones"
                .into(),
        ));
    }
    let all = call.all == Some(true);
    if all {
        crate::about::hub(daemon).map_err(refusal)?;
    }
    let shown = crate::about::show(daemon).map_err(refusal)?;
    let mut says = Vec::new();
    for (key, what, text) in [
        ("name", "the user's name", name),
        ("pronouns", "how to refer to the user", pronouns),
        ("notes", "what every agent should know", notes),
    ] {
        let Some(text) = text else { continue };
        let said = |text: &str| match text.trim().is_empty() {
            true => "nothing".to_owned(),
            false => text.trim_end().to_owned(),
        };
        if all {
            says.push(format!(
                "Change {what}, in About you for all machines: every agent started after it reads \
                 it, on every project and every machine that does not hold its own."
            ));
            says.push(format!(
                "Before: {}",
                said(shown["all"][key].as_str().unwrap_or_default())
            ));
            says.push(format!("After: {}", said(&text)));
            continue;
        }
        // A field cleared on a machine with a hub follows all machines' value again.
        let after = match (text.trim().is_empty(), shown["all"][key].as_str()) {
            (true, Some(all)) => format!("the value of all machines, {}", said(all)),
            _ => said(&text),
        };
        says.push(format!(
            "Change {what}, in About you on this machine: every agent started after it reads it, \
             on every project."
        ));
        says.push(format!(
            "Before: {}",
            said(shown[key].as_str().unwrap_or_default())
        ));
        says.push(format!("After: {after}"));
    }
    Ok(says)
}

/// What `set_rules` changes, in words, or the refusal of a call that does not fit.
fn rules_say(project: &Project, call: &ProjectCall) -> Result<Vec<String>, Outcome> {
    if call.text.is_none() && call.rules_alone.is_none() {
        return Err(Outcome::Refused(
            "refused: set_rules needs text or rules_alone: {\"action\": \"set_rules\", \
             \"text\": \"Answer in French.\"}, the project's rules whole, or {\"action\": \
             \"set_rules\", \"rules_alone\": true}; rules reads the current ones"
                .into(),
        ));
    }
    let alone = call.rules_alone.unwrap_or(project.rules_alone);
    let mut says = Vec::new();
    if let Some(text) = &call.text {
        crate::rules::check(text).map_err(|why| Outcome::Refused(format!("refused: {why}")))?;
        let gets = if alone {
            "which agents get alone, without the global ones"
        } else {
            "which agents get after the global ones"
        };
        says.push(format!(
            "Set the rules of project {}, {gets}, to:",
            project.name
        ));
        says.push(text.trim_end().to_owned());
    }
    if call.rules_alone.is_some() {
        says.push(if alone {
            format!(
                "Agents of project {} get only its own rules, not the global ones.",
                project.name
            )
        } else {
            format!(
                "Agents of project {} get the global rules, then its own.",
                project.name
            )
        });
    }
    Ok(says)
}

/// What `rules` answers: the rules the agents created from now on get, and where they come from.
fn rules_text(project: &Project, paths: &flottille_core::paths::Paths) -> String {
    let (rules, cuts) = crate::rules::resolved(paths, project);
    let global = match rules.source {
        crate::rules::Source::Global => "the user's rules for all projects",
        crate::rules::Source::All => "the user's rules for all projects, on all their machines",
        crate::rules::Source::Default => "Flottille's default rules",
        crate::rules::Source::Bots => "the user's rules for their bots",
    };
    let has_own = !rules.own.trim().is_empty();
    let gets = match (rules.alone, has_own) {
        (true, true) => "only this project's own rules".to_owned(),
        (true, false) => "no rules: this project uses its own alone and has none".to_owned(),
        (false, true) => format!("{global}, then this project's own rules"),
        (false, false) => global.to_owned(),
    };
    let mut notes = String::new();
    let global_cut = (!rules.alone)
        .then_some(&cuts.global)
        .and_then(Option::as_ref);
    for cut in global_cut.into_iter().chain(cuts.own.as_ref()) {
        notes.push_str(&format!(" Cut: {cut}."));
    }
    if rules.repeats {
        notes.push_str(
            " This project's text starts with the global rules, which agents get once: the \
             repeat is left out.",
        );
    }
    let mut text = format!(
        "The rules agents of project {} get from now on are {gets}.{notes} Yours are in your \
         instructions; set_rules proposes a change, which only the user can allow.",
        project.name
    );
    if !rules.shared.trim().is_empty() {
        text.push_str(&format!("\n\n# How to work\n\n{}", rules.shared.trim_end()));
    }
    if has_own {
        text.push_str(&format!(
            "\n\n# This project's rules\n\n{}",
            rules.own.trim_end()
        ));
    }
    text
}

/// The agent's own project, as its file says now.
fn own(daemon: &Daemon, grant: &Grant) -> Result<Project, Outcome> {
    projects::load_project(daemon, &grant.place.project)
        .map_err(|failure| Outcome::Failed(failure.message))
}

fn named<'a>(
    name: &'a Option<String>,
    tool: &str,
    action: &str,
    example: &str,
) -> Result<&'a str, Outcome> {
    name.as_deref().ok_or_else(|| {
        Outcome::Refused(format!(
            "refused: {tool} {action} needs name: {{\"action\": \"{action}\", \"name\": \
             \"{example}\"}}"
        ))
    })
}

fn unknown(tool: &str, action: &str, actions: &str) -> Outcome {
    Outcome::Refused(format!(
        "refused: {tool} has no action {action:?}: its actions are {actions}"
    ))
}

fn refusal(failure: Failure) -> Outcome {
    match failure.code {
        "unavailable" | "invalid-config" => Outcome::Failed(failure.message),
        _ => Outcome::Refused(format!("refused: {}", failure.message)),
    }
}

fn listed<'a>(names: impl Iterator<Item = &'a String>) -> String {
    let names: Vec<&str> = names.map(String::as_str).collect();
    match names.is_empty() {
        true => "none".into(),
        false => names.join(", "),
    }
}

/// Whether a skill's path is the project folder or a repository's root, on the text or, past a
/// link, on the disk: everything a checkout holds, which no agent makes a skill of.
fn whole_checkout(project: &Project, path: &str) -> bool {
    let real = |path: &str| project.folder.join(path).canonicalize().ok();
    let target = real(path);
    std::iter::once(".")
        .chain(project.repositories.iter().map(|r| r.path.as_str()))
        .any(|root| root == path || (target.is_some() && real(root) == target))
}

/// What a change of the settings does, in words, once each repository is the project's and each
/// declaration can be used.
fn settings_says(
    project: &Project,
    keyed: bool,
    call: &ProjectCall,
) -> Result<Vec<String>, Outcome> {
    let mut says = Vec::new();
    for setting in call.repositories.iter().flatten() {
        if !project.repositories.iter().any(|r| r.path == setting.path) {
            return Err(Outcome::Refused(format!(
                "refused: project {} has no repository {}: it has {}",
                project.name,
                setting.path,
                listed(project.repositories.iter().map(|r| &r.path))
            )));
        }
        match &setting.forge {
            Some(Some(forge)) => {
                let mut checked = forge.clone();
                checked.check().map_err(|error| {
                    Outcome::Refused(format!("refused: the forge of {}{error}", setting.path))
                })?;
                says.push(format!("Declare {} on {}", setting.path, checked.said()));
            }
            Some(None) => says.push(format!("Remove the forge of {}", setting.path)),
            None => {}
        }
        // Whether a branch is on the remote, or a dependency a cycle, is the daemon's to judge
        // when the call is done: the same refusal as the window's, nothing saved.
        if let Some(base) = &setting.base {
            says.push(format!(
                "Set the base branches of {} to {}",
                setting.path,
                listed(base.iter())
            ));
        }
        if let Some(paths) = &setting.depends_on {
            says.push(match paths.is_empty() {
                true => format!("Make {} depend on nothing", setting.path),
                false => format!("Make {} depend on {}", setting.path, listed(paths.iter())),
            });
        }
    }
    match &call.tracker {
        Some(Some(tracker)) => {
            let mut checked = tracker.clone();
            checked
                .check()
                .map_err(|error| Outcome::Refused(format!("refused: the tracker{error}")))?;
            says.push(format!("Set the tracker to {}", checked.said()));
            if let Some(site) = newly_sent(project, &checked).filter(|_| keyed) {
                says.push(format!(
                    "Jira API access with it: the project's tracker key will be sent to {site}"
                ));
            }
        }
        Some(None) => says.push("Remove the tracker".into()),
        None => {}
    }
    if says.is_empty() {
        return Err(Outcome::Refused(
            "refused: set_settings changes nothing: give repositories (forge, base, depends_on), \
             tracker or both, \
             {\"action\": \"set_settings\", \"repositories\": [{\"path\": \"api\", \"forge\": \
             {\"kind\": \"github\", \"repository\": \"acme/api\"}}]}"
                .into(),
        ));
    }
    Ok(says)
}

/// The site a Jira tracker sends the project's tracker key to, when the project's tracker does
/// not already send it there: the key is the tracker's, not a host's, and the user approves where
/// it goes.
fn newly_sent<'a>(project: &Project, tracker: &'a ProjectTracker) -> Option<&'a str> {
    let ProjectTracker::Jira { site, .. } = tracker else {
        return None;
    };
    let sent_already =
        matches!(&project.tracker, Some(ProjectTracker::Jira { site: was, .. }) if was == site);
    (!sent_already).then_some(site.as_str())
}

/// Whether a change of the settings would send the tracker's key to another site: only the user
/// allows it, in every mode, Full included, so that an agent
/// never sends the user's token to a host it chose. A call that cannot be read is refused before.
pub fn sends_a_worklog_token(daemon: &Daemon, grant: &Grant, tool: &str, args: &Value) -> bool {
    if family(tool, args) != Some("settings") {
        return false;
    }
    let Ok(ProjectCall {
        tracker: Some(Some(mut tracker)),
        ..
    }) = arguments::<ProjectCall>(tool, args.clone())
    else {
        return false;
    };
    if tracker.check().is_err() {
        return false;
    }
    // A project that cannot be read cannot say where the token goes already.
    own(daemon, grant).map_or(true, |project| {
        newly_sent(&project, &tracker).is_some() && crate::tickets::keyed(daemon, &project)
    })
}

/// Where a skill is: its path, or Flottille's data folder for a text.
fn where_is(skill: &Skill) -> String {
    match &skill.path {
        Some(path) => path.clone(),
        None => "a text Flottille keeps".into(),
    }
}

/// The text of a text skill as it is now; `None` for a path skill or a text not written.
fn text_of(daemon: &Daemon, project: &Project, name: &str, skill: &Skill) -> Option<String> {
    skill.path.is_none().then(|| {
        std::fs::read_to_string(Skill::text_file(&daemon.paths.data, &project.name, name))
            .unwrap_or_default()
    })
}

fn tasks_text(project: &Project, running: &BTreeMap<String, String>) -> String {
    if project.tasks.is_empty() {
        return format!(
            "Project {} has no task: run a line with run {{\"line\": …}}; tasks {{\"action\": \
             \"add\"}} adds one.",
            project.name
        );
    }
    let mut text = format!(
        "The tasks of project {} (run {{\"task\": …}} runs one):\n",
        project.name
    );
    for (name, task) in &project.tasks {
        let running = running.get(name).map_or("", String::as_str);
        text.push_str(&format!("- {name}: {}{running}\n", task_said(task)));
    }
    text
}

fn setup_text(project: &Project) -> String {
    if project.setup.is_empty() {
        return format!(
            "Project {} has no setup: a new workspace is its worktrees alone. setup {{\"action\": \
             \"add\", \"step\": …}} adds a step.\n{}",
            project.name,
            teardown_text(project)
        );
    }
    let mut text = format!(
        "The setup of project {}, done in order for each new workspace:\n",
        project.name
    );
    for (index, step) in project.setup.iter().enumerate() {
        text.push_str(&format!("{}. {}\n", index + 1, setup_step_said(step)));
    }
    text + &teardown_text(project)
}

/// The project's teardown, after its setup.
fn teardown_text(project: &Project) -> String {
    if project.teardown.is_empty() {
        return "It has no teardown: removing a workspace runs nothing first. setup {\"action\": \
                \"add\", \"teardown\": true, \"step\": {\"label\": …, \"run\": …}} adds a step.\n"
            .into();
    }
    let mut text = "Its teardown, run in order when a workspace is removed, each step chosen at \
                    the removal:\n"
        .to_owned();
    for (index, step) in project.teardown.iter().enumerate() {
        text.push_str(&format!("{}. {}\n", index + 1, teardown_step_said(step)));
    }
    text
}

fn skills_text(project: &Project) -> String {
    if project.skills.is_empty() {
        return format!(
            "Project {} has no skill: skills {{\"action\": \"add\"}} adds one, a path of the \
             project or a text.",
            project.name
        );
    }
    let mut text = format!(
        "The skills of project {} (skill_read reads one; skills {{\"action\": \"show\", \"name\": \
         …}} gives its definition):\n",
        project.name
    );
    for (name, skill) in &project.skills {
        text.push_str(&format!(
            "- {name} ({}): {}\n",
            where_is(skill),
            skill.description
        ));
    }
    text
}

fn skill_text(skill: &Value) -> String {
    let text = |key: &str| skill[key].as_str().unwrap_or_default().to_owned();
    let mut shown = format!("Skill {}: {}\n", text("name"), text("description"));
    match skill["path"].as_str() {
        Some(path) => shown.push_str(&format!(
            "Path: {path}, in the project folder: read it with skill_read.\n"
        )),
        None => shown.push_str(&format!("A text Flottille keeps:\n{}\n", text("text"))),
    }
    shown
}

fn commands_text(project: &Project) -> String {
    if project.commands.is_empty() {
        return format!(
            "Project {} has no command: commands {{\"action\": \"add\"}} adds one, or one of \
             Flottille's templates ({}).",
            project.name,
            commands::TEMPLATES.join(", ")
        );
    }
    let mut text = format!(
        "The commands of project {} (commands {{\"action\": \"show\", \"name\": …}} gives one \
         whole; /name at the start of agent_send's message sends one to a helper):\n",
        project.name
    );
    for (name, command) in &project.commands {
        text.push_str(&format!("- /{name}: {}\n", command.description));
    }
    text
}

fn command_text(command: &Value) -> String {
    let text = |key: &str| command[key].as_str().unwrap_or_default().to_owned();
    let mut shown = format!("Command /{}: {}\n", text("name"), text("description"));
    if command["path"].is_string() {
        shown.push_str(&format!(
            "Read from {} in the project folder each time it is used.\n",
            text("path")
        ));
    }
    match command["problem"].as_str() {
        Some(why) => shown.push_str(&format!("Its instructions cannot be read: {why}\n")),
        None => shown.push_str(&format!("Instructions:\n{}\n", text("instructions"))),
    }
    shown
}

fn settings_text(project: &Project, settings: &Value) -> String {
    let mut text = format!("Project {}.\nRepositories:\n", project.name);
    for repository in settings["repositories"].as_array().into_iter().flatten() {
        let forge = |key: &str| {
            serde_json::from_value::<RepositoryForge>(repository[key].clone())
                .ok()
                .map(|forge| forge.said())
        };
        let mut line = format!(
            "- {} (remote {}): ",
            repository["path"].as_str().unwrap_or_default(),
            repository["remote"].as_str().unwrap_or_default()
        );
        match (forge("forge"), forge("proposal")) {
            (Some(forge), _) => line.push_str(&format!("on {forge}")),
            (None, Some(proposal)) => line.push_str(&format!(
                "no forge declared; its remote proposes {proposal}"
            )),
            (None, None) => line.push_str("no forge declared"),
        }
        if let Some(why) = repository["disagrees"].as_str() {
            line.push_str(&format!("; it disagrees with its remote: {why}"));
        }
        text.push_str(&line);
        text.push('\n');
    }
    text.push_str(&format!(
        "Tracker: {}\n",
        project
            .tracker
            .as_ref()
            .map_or("none".into(), ProjectTracker::said)
    ));
    if let Some(format) = &project.branch_format {
        text.push_str(&format!(
            "Branch format: {format} (a branch a workspace starts, renames to or pushes must \
             match it)\n"
        ));
    }
    if let Some(template) = &project.pull_requests.template {
        text.push_str(&format!(
            "Pull request template (forge create without body uses it; fill it in body):\n\
             {template}\n"
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_child_of_another_machine_s_agent_is_refused_a_session_by_the_gate() {
        let dir = tempfile::tempdir().unwrap();
        let child = crate::tree::tests::a_child_of_another_machine();
        let daemon = crate::tree::tests::a_daemon_with(dir.path(), &child);
        let grant = Grant {
            agent: child.id.clone(),
            epoch: 0,
            tools: Vec::new(),
            place: crate::place::Place {
                project: "app".into(),
                workspace: None,
                root: dir.path().into(),
                repositories: Vec::new(),
                branch: String::new(),
                variables: Default::default(),
                home: None,
            },
            launched: false,
        };

        for kind in ["led", "handed"] {
            let says = launch_says(
                &daemon,
                &grant,
                &json!({"kind": kind, "title": "Another", "brief": "Do more."}),
            )
            .await;
            assert!(
                matches!(&says, Err(Outcome::Refused(why)) if why == CHILD_ROOTS),
                "{kind}"
            );
        }
    }

    #[test]
    fn only_the_writes_are_a_family_the_gate_holds() {
        let call = |tool: &str, action: &str| family(tool, &json!({"action": action}));
        for action in ["add", "edit", "remove"] {
            assert_eq!(call("tasks", action), Some("tasks"));
            assert_eq!(call("skills", action), Some("skills"));
            assert_eq!(call("commands", action), Some("commands"));
        }
        for action in ["add", "edit", "remove", "move"] {
            assert_eq!(call("setup", action), Some("setup"));
        }
        assert_eq!(call("project", "set_settings"), Some("settings"));
        for (tool, action) in [
            ("tasks", "list"),
            ("tasks", "show"),
            ("setup", "list"),
            ("skills", "list"),
            ("skills", "show"),
            ("commands", "list"),
            ("commands", "show"),
            ("project", "settings"),
            ("project", "machines"),
            ("project", "done"),
        ] {
            assert_eq!(call(tool, action), None, "{tool} {action}");
        }
        assert_eq!(family("commands", &json!({})), None);
    }

    fn project_with(forge: Option<RepositoryForge>) -> Project {
        let mut project = Project::new(
            "app",
            "/work/app".into(),
            vec!["api".into()],
            std::path::Path::new("/data"),
        );
        project.repositories[0].forge = forge;
        project
    }

    #[test]
    fn a_forge_left_out_is_kept_null_removes_it_and_one_given_replaces_it() {
        let github = RepositoryForge::Github {
            repository: "acme/api".into(),
        };
        let project = project_with(Some(github.clone()));
        let setting = |value: Value| serde_json::from_value::<RepositorySetting>(value).unwrap();

        let kept = setting(json!({"path": "api", "base": ["develop"]})).declared(&project);
        assert_eq!(kept.forge, Some(github));
        assert_eq!(kept.base, Some(vec!["develop".to_owned()]));
        assert_eq!(kept.depends_on, None);

        let removed = setting(json!({"path": "api", "forge": null})).declared(&project);
        assert_eq!(removed.forge, None);

        let replaced = setting(json!({"path": "api",
            "forge": {"kind": "github", "repository": "acme/other"}}))
        .declared(&project);
        assert_eq!(
            replaced.forge,
            Some(RepositoryForge::Github {
                repository: "acme/other".into()
            })
        );
    }

    #[test]
    fn changing_the_tracker_host_says_the_token_goes_there() {
        let mut project = project_with(None);
        project.tracker = Some(ProjectTracker::Jira {
            site: "acme.atlassian.net".into(),
            projects: vec!["ABC".into()],
            worklog_token: None,
        });
        let says = |tracker: Value| {
            let call = serde_json::from_value::<ProjectCall>(
                json!({"action": "set_settings", "tracker": tracker}),
            )
            .unwrap();
            settings_says(&project, true, &call)
                .ok()
                .unwrap()
                .join("\n")
        };
        let goes = "the project's tracker key will be sent to";

        // Another host: the user approves where the key goes.
        let moved = says(json!({"kind": "jira", "site": "elsewhere.atlassian.net",
            "projects": ["ABC"]}));
        assert!(
            moved.contains(&format!("{goes} elsewhere.atlassian.net")),
            "{moved}"
        );
        // The same host, other projects: nothing new is sent anywhere.
        let same = says(json!({"kind": "jira", "site": "acme.atlassian.net",
            "projects": ["ABC", "DEF"]}));
        assert!(!same.contains("will be sent to"), "{same}");
    }

    #[test]
    fn a_repository_with_nothing_to_change_changes_nothing_and_each_list_is_said() {
        let project = project_with(None);
        let call = |value: Value| serde_json::from_value::<ProjectCall>(value).unwrap();

        let only_a_path =
            call(json!({"action": "set_settings", "repositories": [{"path": "api"}]}));
        assert!(settings_says(&project, false, &only_a_path).is_err());

        let lists = call(json!({"action": "set_settings", "repositories": [
            {"path": "api", "base": ["develop", "main"], "depends_on": []}]}));
        assert_eq!(
            settings_says(&project, false, &lists).ok().unwrap(),
            [
                "Set the base branches of api to develop, main",
                "Make api depend on nothing"
            ]
        );
    }

    #[test]
    fn the_line_a_task_or_a_run_step_sets_is_what_the_gate_judges_as_a_run() {
        let line = |tool: &str, args: Value| line_of(tool, &args).map(str::to_owned);
        assert_eq!(
            line(
                "tasks",
                json!({"action": "add", "name": "t", "line": "make"})
            ),
            Some("make".into())
        );
        assert_eq!(
            line(
                "tasks",
                json!({"action": "edit", "name": "t", "check": true})
            ),
            None
        );
        assert_eq!(
            line(
                "setup",
                json!({"action": "edit", "number": 1, "step": {"run": "npm ci"}})
            ),
            Some("npm ci".into())
        );
        assert_eq!(
            line(
                "setup",
                json!({"action": "add", "step": {"copy": [".env"]}})
            ),
            None
        );
        assert_eq!(
            line("tasks", json!({"action": "show", "name": "t", "line": "x"})),
            None
        );
    }

    #[test]
    fn a_step_is_said_with_what_it_does_and_where() {
        let step = |value: Value| serde_json::from_value::<SetupStep>(value).unwrap();
        assert_eq!(
            step_said(&step(
                json!({"copy": [".env", ".env.*"], "for_each_repository": true})
            )),
            "copy .env, .env.* in each repository, leaves first"
        );
        assert_eq!(
            step_said(&step(
                json!({"run": "npm ci", "repository": "web", "time_limit": 60})
            )),
            "run `npm ci` in web, stopped after 60 s"
        );
        assert_eq!(
            step_said(&step(json!({"root_entries": true}))),
            "link the project folder's other entries"
        );
        assert_eq!(
            step_said(&step(json!({"task": "build"}))),
            "run the task build where the task says"
        );
        assert_eq!(
            step_said(&step(json!({"link": "node_modules"}))),
            "link node_modules in the workspace folder"
        );
    }
}
