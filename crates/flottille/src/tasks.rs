//! The `task.*` methods (`docs/protocol.md`, "The task methods"): the project's named command
//! lines, kept in its file under `[tasks.<name>]`, and the user's run of one from the window. The
//! file is edited where it stands, keeping what the user wrote around the entry.

use std::sync::Arc;

use flottille_core::params::{ParamKind, TaskParam};
use flottille_core::project::{Down, Project, Ready, Task, TaskUrl, Then};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value, json};

use crate::daemon::Daemon;
use crate::projects::{self, Failure};

type Answer = Result<Value, Failure>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OfProject {
    project: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    project: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ToRun {
    project: String,
    name: String,
    /// The workspace of the session whose rail ran it; the project folder without.
    workspace: Option<String>,
    /// The values of its parameters.
    #[serde(default)]
    params: Map<String, Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Copy {
    project: String,
    name: String,
    to: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Add {
    project: String,
    name: String,
    line: String,
    repository: Option<String>,
    #[serde(default)]
    serve: bool,
    #[serde(default)]
    check: bool,
    #[serde(default)]
    read_only: bool,
    #[serde(default)]
    ask_before_running: bool,
    #[serde(default)]
    restart_after_stop: bool,
    /// `null` or `""`: none.
    #[serde(default, deserialize_with = "present_or_empty")]
    ready: Option<Option<Box<Ready>>>,
    /// `null` or `""`: none.
    #[serde(default, deserialize_with = "present_or_empty")]
    down: Option<Option<Box<Down>>>,
    #[serde(default, deserialize_with = "present_or_empty")]
    url: Option<Option<Box<TaskUrl>>>,
    #[serde(default)]
    needs: Vec<String>,
    #[serde(default)]
    params: Vec<TaskParam>,
    /// What a run of it does once it exits with 0; `null` or `""`: nothing.
    #[serde(default, deserialize_with = "present_or_empty")]
    then: Option<Option<Box<Then>>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    project: String,
    name: String,
    line: Option<String>,
    /// Left out: unchanged; `null`: the task runs at the top of its place.
    #[serde(default, deserialize_with = "present")]
    repository: Option<Option<String>>,
    serve: Option<bool>,
    check: Option<bool>,
    read_only: Option<bool>,
    ask_before_running: Option<bool>,
    restart_after_stop: Option<bool>,
    /// Left out: unchanged; `null` or `""` (what the window sends, which drops a `null`):
    /// removed.
    #[serde(default, deserialize_with = "present_or_empty")]
    ready: Option<Option<Box<Ready>>>,
    /// Left out: unchanged; `null` or `""`: removed.
    #[serde(default, deserialize_with = "present_or_empty")]
    down: Option<Option<Box<Down>>>,
    #[serde(default, deserialize_with = "present_or_empty")]
    url: Option<Option<Box<TaskUrl>>>,
    /// The services it needs, all of them; left out: unchanged.
    needs: Option<Vec<String>>,
    /// Its parameters, all of them; left out: unchanged.
    params: Option<Vec<TaskParam>>,
    /// Left out: unchanged; `null` or `""`: removed.
    #[serde(default, deserialize_with = "present_or_empty")]
    then: Option<Option<Box<Then>>>,
}

/// A field given, `null` and `""` being none.
fn present_or_empty<'de, D: Deserializer<'de>, T: serde::de::DeserializeOwned>(
    deserializer: D,
) -> Result<Option<Option<T>>, D::Error> {
    match Value::deserialize(deserializer)? {
        Value::Null => Ok(Some(None)),
        Value::String(text) if text.is_empty() => Ok(Some(None)),
        value => serde_json::from_value(value)
            .map(|value| Some(Some(value)))
            .map_err(serde::de::Error::custom),
    }
}

/// A field given, `null` included.
pub(crate) fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(deserializer).map(Some)
}

impl Edit {
    /// The task as this edit leaves it.
    pub fn applied(&self, task: &Task) -> Task {
        let mut edited = task.clone();
        if let Some(line) = &self.line {
            edited.line = line.trim().to_owned();
        }
        if let Some(repository) = &self.repository {
            edited.repository = repository.clone().filter(|r| !r.is_empty());
        }
        for (field, value) in [
            (&mut edited.serve, self.serve),
            (&mut edited.check, self.check),
            (&mut edited.read_only, self.read_only),
            (&mut edited.ask_before_running, self.ask_before_running),
            (&mut edited.restart_after_stop, self.restart_after_stop),
        ] {
            if let Some(value) = value {
                *field = value;
            }
        }
        if let Some(ready) = &self.ready {
            edited.ready = ready.clone();
        }
        if let Some(down) = &self.down {
            edited.down = down.clone();
        }
        // A task that no longer says when it is ready cannot say when it is down.
        if edited.ready.is_none() {
            edited.down = None;
        }
        if let Some(url) = &self.url {
            edited.url = url.clone();
        }
        if let Some(needs) = &self.needs {
            edited.needs = needs.clone().into();
        }
        if let Some(params) = &self.params {
            edited.params = params.clone().into();
        }
        if let Some(then) = &self.then {
            edited.then = then.clone().filter(|then| !then.restart.is_empty());
        }
        edited
    }
}

/// Answers a `task.*` request but `task.run`, which `run` answers.
pub fn call(daemon: &Daemon, method: &str, params: Value) -> Answer {
    match method {
        "task.list" => {
            let asked: OfProject = serde_json::from_value(params)?;
            let project = projects::load_project(daemon, &asked.project)?;
            Ok(
                json!({"project": project.name, "tasks": project.tasks.iter()
                .map(|(name, task)| to_json(name, task))
                .collect::<Vec<_>>()}),
            )
        }
        "task.show" => {
            let asked: Named = serde_json::from_value(params)?;
            let project = projects::load_project(daemon, &asked.project)?;
            Ok(to_json(&asked.name, find(&project, &asked.name)?))
        }
        "task.add" => {
            let asked: Add = serde_json::from_value(params)?;
            let name = asked.name.clone();
            let task = Task {
                line: asked.line.trim().to_owned(),
                repository: asked.repository.filter(|r| !r.is_empty()),
                serve: asked.serve,
                check: asked.check,
                read_only: asked.read_only,
                ask_before_running: asked.ask_before_running,
                restart_after_stop: asked.restart_after_stop,
                added_by: None,
                then: asked.then.flatten().filter(|then| !then.restart.is_empty()),
                down: asked.down.flatten(),
                needs: asked.needs.into(),
                params: asked.params.into(),
                ready: asked.ready.flatten(),
                url: asked.url.flatten(),
            };
            let project = projects::rewrite(daemon, &asked.project, |project, document| {
                if project.tasks.contains_key(&name) {
                    return Err(Failure::refused(format!(
                        "project {} already has a task named {name}: edit it, or remove it first",
                        project.name
                    )));
                }
                write(document, &project.name, &name, &task)
            })?;
            Ok(to_json(&name, find(&project, &name)?))
        }
        "task.copy" => {
            let asked: Copy = serde_json::from_value(params)?;
            if asked.to == asked.project {
                return Err(Failure::refused(format!(
                    "project {} is where the task {} already is: copy it to another project",
                    asked.project, asked.name
                )));
            }
            // Read before the target's file is rewritten: both take the projects' lock.
            let source = projects::load_project(daemon, &asked.project)?;
            let copied = find(&source, &asked.name)?.clone();
            let name = asked.name.clone();
            let project = projects::rewrite(daemon, &asked.to, |project, document| {
                if project.tasks.contains_key(&name) {
                    return Err(Failure::refused(format!(
                        "project {} already has a task named {name}: edit it, or remove it first",
                        project.name
                    )));
                }
                let mut task = copied.clone();
                // Where it runs follows the repository's name; without one of that name here, the
                // task runs in the place's folder.
                task.repository
                    .take_if(|path| !project.repositories.iter().any(|r| r.path == *path));
                write(document, &project.name, &name, &task)
            })?;
            let mut copied = to_json(&name, find(&project, &name)?);
            copied["project"] = project.name.clone().into();
            Ok(copied)
        }
        "task.edit" => {
            let asked: Edit = serde_json::from_value(params)?;
            let name = asked.name.clone();
            let project = projects::rewrite(daemon, &asked.project, |project, document| {
                let task = asked.applied(find(project, &name)?);
                write(document, &project.name, &name, &task)
            })?;
            Ok(to_json(&name, find(&project, &name)?))
        }
        "task.remove" => {
            let asked: Named = serde_json::from_value(params)?;
            let name = asked.name.clone();
            projects::rewrite(daemon, &asked.project, |project, document| {
                find(project, &name)?;
                if let Some(at) = project
                    .setup
                    .iter()
                    .position(|step| step.task.as_deref() == Some(name.as_str()))
                {
                    return Err(Failure::refused(format!(
                        "step {} of the setup runs the task {name}: change or remove that step \
                         first",
                        at + 1
                    )));
                }
                if let Some((other, _)) = restarting(project, &name) {
                    return Err(Failure::refused(format!(
                        "the task {other} restarts {name}: change it first"
                    )));
                }
                let tasks = document
                    .get_mut("tasks")
                    .and_then(toml_edit::Item::as_table_like_mut)
                    .ok_or_else(|| not_a_table(&project.name))?;
                tasks.remove(&name);
                if tasks.is_empty() {
                    document.remove("tasks");
                }
                Ok(())
            })?;
            Ok(json!({"project": asked.project, "removed": asked.name}))
        }
        method => Err(Failure::new(
            "unknown-method",
            format!("unknown method `{method}`"),
        )),
    }
}

/// `task.run`: the user runs a task in the project folder, or in a workspace; answered with its
/// run at once.
pub async fn run(daemon: &Arc<Daemon>, params: Value) -> Answer {
    let asked: ToRun = serde_json::from_value(params)?;
    let project = projects::load_project(daemon, &asked.project)?;
    find(&project, &asked.name)?;
    let run = crate::runs::run_for_user(
        daemon,
        &project,
        &asked.name,
        asked.workspace.as_deref(),
        &asked.params,
    )
    .await
    .map_err(|why| Failure::refused(why.strip_prefix("refused: ").unwrap_or(&why)))?;
    Ok(json!({"project": project.name, "name": asked.name, "run": run}))
}

/// The first task that restarts the task `name` (`then.restart`).
pub(crate) fn restarting<'a>(project: &'a Project, name: &str) -> Option<(&'a String, &'a Task)> {
    project
        .tasks
        .iter()
        .find(|(_, task)| task.restarts().iter().any(|named| named == name))
}

fn find<'a>(project: &'a Project, name: &str) -> Result<&'a Task, Failure> {
    project.tasks.get(name).ok_or_else(|| {
        Failure::new(
            "not-found",
            format!("project {} has no task named {name}", project.name),
        )
    })
}

fn not_a_table(project: &str) -> Failure {
    Failure::new(
        "invalid-config",
        format!("projects/{project}.toml: tasks: must be a table"),
    )
}

/// Writes the task under `[tasks.<name>]`, in place of what was there: a flag that is off is
/// left out, as the user would write it. A line no run could split is refused, as a run of it
/// would be, and so are its ready's and its address's commands.
fn write(
    document: &mut toml_edit::DocumentMut,
    project: &str,
    name: &str,
    task: &Task,
) -> Result<(), Failure> {
    for line in std::iter::once(task.line.as_str()).chain(task.other_lines()) {
        flottille_core::command::split_line(line).map_err(Failure::refused)?;
    }
    let tasks = document.entry("tasks").or_insert_with(|| {
        let mut tasks = toml_edit::Table::new();
        // `[tasks.<name>]` alone, without an empty `[tasks]` above it.
        tasks.set_implicit(true);
        toml_edit::Item::Table(tasks)
    });
    let tasks = tasks
        .as_table_like_mut()
        .ok_or_else(|| not_a_table(project))?;
    if tasks.get(name).is_none() {
        tasks.insert(name, toml_edit::Item::Table(toml_edit::Table::new()));
    }
    // An entry edited keeps the comments the user wrote above it, and its form, inline or not.
    let entry = tasks
        .get_mut(name)
        .and_then(toml_edit::Item::as_table_like_mut)
        .ok_or_else(|| {
            Failure::new(
                "invalid-config",
                format!("projects/{project}.toml: tasks.{name}: must be a table"),
            )
        })?;
    entry.insert("line", toml_edit::value(&task.line));
    match &task.repository {
        Some(repository) => {
            entry.insert("repository", toml_edit::value(repository));
        }
        None => {
            entry.remove("repository");
        }
    }
    for (key, set) in [
        ("serve", task.serve),
        ("check", task.check),
        ("read_only", task.read_only),
        ("ask_before_running", task.ask_before_running),
        ("restart_after_stop", task.restart_after_stop),
    ] {
        if set {
            entry.insert(key, toml_edit::value(true));
        } else {
            entry.remove(key);
        }
    }
    // Inline tables, as the user writes them: `ready = { line = "ready in" }`.
    match task.ready.as_deref() {
        Some(ready) => {
            let (key, text) = match ready {
                Ready::Line(text) => ("line", text),
                Ready::Url(url) => ("url", url),
                Ready::Command(line) => ("command", line),
            };
            entry.insert("ready", inline(key, text));
        }
        None => {
            entry.remove("ready");
        }
    }
    match task.down.as_deref() {
        Some(down) => {
            entry.insert("down", inline("line", &down.line));
        }
        None => {
            entry.remove("down");
        }
    }
    match task.url.as_deref() {
        Some(TaskUrl::Address(url)) => {
            entry.insert("url", toml_edit::value(url));
        }
        Some(TaskUrl::Command { command }) => {
            entry.insert("url", inline("command", command));
        }
        None => {
            entry.remove("url");
        }
    }
    if task.needs.is_empty() {
        entry.remove("needs");
    } else {
        entry.insert(
            "needs",
            toml_edit::value(task.needs.iter().collect::<toml_edit::Array>()),
        );
    }
    // An array of inline tables, as the user writes them: `{ name = "from", kind = "string", … }`.
    if task.params.is_empty() {
        entry.remove("params");
    } else {
        let params: toml_edit::Array = task.params.iter().map(param_table).collect();
        entry.insert("params", toml_edit::value(params));
    }
    // `then = { restart = ["api:dev"] }`, as the user writes it.
    match task.then.as_deref() {
        Some(then) => {
            let mut table = toml_edit::InlineTable::new();
            table.insert(
                "restart",
                then.restart.iter().collect::<toml_edit::Array>().into(),
            );
            entry.insert("then", toml_edit::value(table));
        }
        None => {
            entry.remove("then");
        }
    }
    Ok(())
}

/// A parameter as an inline table, its keys in the order the user reads them.
fn param_table(param: &TaskParam) -> toml_edit::Value {
    let mut table = toml_edit::InlineTable::new();
    table.insert("name", param.name.as_str().into());
    let kind = match param.kind {
        ParamKind::String => "string",
        ParamKind::Boolean => "boolean",
        ParamKind::Choice => "choice",
    };
    table.insert("kind", kind.into());
    if let Some(pattern) = &param.pattern {
        table.insert("pattern", pattern.as_str().into());
    }
    if !param.values.is_empty() {
        let values: toml_edit::Array = param.values.iter().collect();
        table.insert("values", values.into());
    }
    if let Some(position) = param.position {
        table.insert("position", i64::from(position).into());
    }
    if let Some(flag) = &param.flag {
        table.insert("flag", flag.as_str().into());
    }
    if param.optional {
        table.insert("optional", true.into());
    }
    toml_edit::Value::InlineTable(table)
}

/// `{ <key> = "<text>" }`.
fn inline(key: &str, text: &str) -> toml_edit::Item {
    let mut table = toml_edit::InlineTable::new();
    table.insert(key, text.into());
    toml_edit::value(table)
}

/// A task as the protocol shows it.
pub fn to_json(name: &str, task: &Task) -> Value {
    json!({
        "name": name,
        "line": task.line,
        "repository": task.repository,
        "serve": task.serve,
        "check": task.check,
        "read_only": task.read_only,
        "ask_before_running": task.ask_before_running,
        "restart_after_stop": task.restart_after_stop,
        "ready": task.ready,
        "down": task.down,
        "url": task.url,
        "needs": task.needs,
        "params": task.params,
        "then": task.then,
    })
}
