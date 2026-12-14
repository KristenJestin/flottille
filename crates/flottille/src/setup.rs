//! The `setup.*` methods (`docs/protocol.md`, "The setup methods"): the steps that prepare a new
//! workspace, kept in the project's file as `[[setup]]` tables, in order. A step is named by its
//! number, from 1. The file is edited where it stands: a step keeps the comments the user wrote
//! above it, and moves with them.

use flottille_core::project::{
    OnFailure, Project, SetupStep, StepKind, TeardownStep, check_step, check_teardown_step,
};
use serde::Deserialize;
use serde_json::{Value, json};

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
struct Add {
    project: String,
    step: Value,
    /// Its number once added; the last when left out.
    at: Option<usize>,
    /// A step of the teardown, not of the setup.
    #[serde(default)]
    teardown: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    project: String,
    number: usize,
    step: Value,
    #[serde(default)]
    teardown: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Numbered {
    project: String,
    number: usize,
    #[serde(default)]
    teardown: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Move {
    project: String,
    number: usize,
    to: usize,
    #[serde(default)]
    teardown: bool,
}

/// The part of the project's file a request edits: the setup, or the teardown.
#[derive(Clone, Copy)]
struct Part(bool);

impl Part {
    fn key(self) -> &'static str {
        match self.0 {
            true => "teardown",
            false => "setup",
        }
    }

    fn len(self, project: &Project) -> usize {
        match self.0 {
            true => project.teardown.len(),
            false => project.setup.len(),
        }
    }

    /// The step of that number, or the refusal that says which there are.
    fn numbered(self, project: &Project, number: usize) -> Result<(), Failure> {
        let len = self.len(project);
        if (1..=len).contains(&number) {
            return Ok(());
        }
        let key = self.key();
        Err(Failure::new(
            "not-found",
            match len {
                0 => format!("project {} has no {key} step", project.name),
                len => format!(
                    "project {} has no {key} step {number}: its steps are 1 to {len}",
                    project.name
                ),
            },
        ))
    }

    /// The step `step` as the table the file gets, refused as the file would be, `number` being
    /// the place it takes.
    fn table(
        self,
        project: &Project,
        step: &Value,
        number: usize,
        replacing: Option<usize>,
    ) -> Result<toml_edit::Table, Failure> {
        let key = format!("{}[{}]", self.key(), number - 1);
        let known = |path: &str| project.repositories.iter().any(|r| r.path == path);
        let refused = |error: serde_json::Error| Failure::refused(format!("{key}: {error}"));
        match self.0 {
            false => {
                let step: SetupStep = serde_json::from_value(step.clone()).map_err(refused)?;
                check_step(&key, &step, &known, &project.tasks).map_err(Failure::refused)?;
                if let Some(label) = &step.label
                    && project.setup.iter().enumerate().any(|(index, other)| {
                        Some(index + 1) != replacing && other.label.as_ref() == Some(label)
                    })
                {
                    return Err(Failure::refused(format!(
                        "{key}.label: another step is labelled \"{label}\": a creation names a \
                         step by its label"
                    )));
                }
                Ok(table_of(&step))
            }
            true => {
                let step: TeardownStep = serde_json::from_value(step.clone()).map_err(refused)?;
                check_teardown_step(&key, &step, &known, &project.tasks)
                    .map_err(Failure::refused)?;
                let twice = project.teardown.iter().enumerate().any(|(index, other)| {
                    Some(index + 1) != replacing && other.label == step.label
                });
                if twice {
                    return Err(Failure::refused(format!(
                        "{key}.label: another step is labelled \"{}\": a removal names a step \
                         by its label",
                        step.label
                    )));
                }
                Ok(teardown_table_of(&step))
            }
        }
    }
}

/// Answers a `setup.*` request.
pub fn call(daemon: &Daemon, method: &str, params: Value) -> Answer {
    match method {
        "setup.list" => {
            let asked: OfProject = serde_json::from_value(params)?;
            let project = projects::load_project(daemon, &asked.project)?;
            Ok(listed(&project))
        }
        "setup.add" => {
            let asked: Add = serde_json::from_value(params)?;
            let part = Part(asked.teardown);
            let project = projects::rewrite(daemon, &asked.project, |project, document| {
                let len = part.len(project);
                let at = asked.at.unwrap_or(len + 1);
                if !(1..=len + 1).contains(&at) {
                    return Err(Failure::refused(format!(
                        "at must be 1 to {}: the {} has {len} steps",
                        len + 1,
                        part.key()
                    )));
                }
                let table = part.table(project, &asked.step, at, None)?;
                let steps = steps_of(document, &project.name, part)?;
                steps.insert(at - 1, table);
                Ok(())
            })?;
            Ok(listed(&project))
        }
        "setup.edit" => {
            let asked: Edit = serde_json::from_value(params)?;
            let part = Part(asked.teardown);
            let project = projects::rewrite(daemon, &asked.project, |project, document| {
                part.numbered(project, asked.number)?;
                let edited = part.table(project, &asked.step, asked.number, Some(asked.number))?;
                let steps = steps_of(document, &project.name, part)?;
                let table = steps
                    .get_mut(asked.number - 1)
                    .expect("a step of the project is a table of the file");
                // What the user wrote above it stays.
                let keys: Vec<String> = table.iter().map(|(key, _)| key.to_owned()).collect();
                for key in keys {
                    table.remove(&key);
                }
                for (key, value) in edited.iter() {
                    table.insert(key, value.clone());
                }
                Ok(())
            })?;
            Ok(listed(&project))
        }
        "setup.remove" => {
            let asked: Numbered = serde_json::from_value(params)?;
            let part = Part(asked.teardown);
            let project = projects::rewrite(daemon, &asked.project, |project, document| {
                part.numbered(project, asked.number)?;
                let steps = steps_of(document, &project.name, part)?;
                steps.remove(asked.number - 1);
                if steps.is_empty() {
                    document.remove(part.key());
                }
                Ok(())
            })?;
            Ok(listed(&project))
        }
        "setup.move" => {
            let asked: Move = serde_json::from_value(params)?;
            let part = Part(asked.teardown);
            let project = projects::rewrite(daemon, &asked.project, |project, document| {
                part.numbered(project, asked.number)?;
                part.numbered(project, asked.to)?;
                let steps = steps_of(document, &project.name, part)?;
                // The places of the steps in the file stay; the steps change places.
                let places: Vec<Option<isize>> = steps.iter().map(|t| t.position()).collect();
                let step = steps.remove(asked.number - 1);
                steps.insert(asked.to - 1, step);
                for (table, place) in steps.iter_mut().zip(places) {
                    table.set_position(place);
                }
                Ok(())
            })?;
            Ok(listed(&project))
        }
        method => Err(Failure::new(
            "unknown-method",
            format!("unknown method `{method}`"),
        )),
    }
}

/// The step of that number, or the refusal that says which there are.
pub fn numbered(project: &Project, number: usize) -> Result<&SetupStep, Failure> {
    number
        .checked_sub(1)
        .and_then(|index| project.setup.get(index))
        .ok_or_else(|| {
            Failure::new(
                "not-found",
                match project.setup.len() {
                    0 => format!("project {} has no setup step", project.name),
                    len => format!(
                        "project {} has no setup step {number}: its steps are 1 to {len}",
                        project.name
                    ),
                },
            )
        })
}

fn listed(project: &Project) -> Value {
    json!({"project": project.name, "steps": project.setup.iter().enumerate()
        .map(|(index, step)| to_json(index + 1, step))
        .collect::<Vec<_>>(),
        "teardown": project.teardown.iter().enumerate()
        .map(|(index, step)| teardown_json(index + 1, step))
        .collect::<Vec<_>>()})
}

/// A teardown step as the protocol shows it: its number, then its keys, `checked` and
/// `on_failure` always said.
pub fn teardown_json(number: usize, step: &TeardownStep) -> Value {
    let mut shown = serde_json::to_value(step).expect("a step is JSON");
    shown["number"] = number.into();
    shown["checked"] = step.checked.into();
    shown["on_failure"] = json!(step.on_failure);
    shown
}

/// A step as the protocol shows it: its number, then its keys as the file has them, `checked`
/// always said, and `name`, what a creation names it by.
pub fn to_json(number: usize, step: &SetupStep) -> Value {
    let mut shown = serde_json::to_value(step).expect("a step is JSON");
    shown["number"] = number.into();
    shown["checked"] = step.checked.into();
    shown["name"] = step.name().into();
    shown
}

/// The `[[setup]]` or `[[teardown]]` tables of the file, made when there are none.
fn steps_of<'a>(
    document: &'a mut toml_edit::DocumentMut,
    project: &str,
    part: Part,
) -> Result<&'a mut toml_edit::ArrayOfTables, Failure> {
    let key = part.key();
    document
        .entry(key)
        .or_insert_with(|| toml_edit::Item::ArrayOfTables(toml_edit::ArrayOfTables::new()))
        .as_array_of_tables_mut()
        .ok_or_else(|| {
            Failure::new(
                "invalid-config",
                format!(
                    "projects/{project}.toml: {key}: Flottille edits [[{key}]] tables; write the \
                     steps that way to edit them here"
                ),
            )
        })
}

/// The keys of a checked teardown step, in the order the user would write them.
fn teardown_table_of(step: &TeardownStep) -> toml_edit::Table {
    let mut table = toml_edit::Table::new();
    table.insert("label", toml_edit::value(&step.label));
    if !step.checked {
        table.insert("checked", toml_edit::value(false));
    }
    for (key, value) in table_of(&step.as_setup()).iter() {
        table.insert(key, value.clone());
    }
    if step.on_failure == OnFailure::Block {
        table.insert("on_failure", toml_edit::value("block"));
    }
    table
}

/// The keys of a checked step, in the order the user would write them.
fn table_of(step: &SetupStep) -> toml_edit::Table {
    let mut table = toml_edit::Table::new();
    if let Some(label) = &step.label {
        table.insert("label", toml_edit::value(label));
    }
    if !step.checked {
        table.insert("checked", toml_edit::value(false));
    }
    match step.kind() {
        StepKind::Copy(globs) => {
            table.insert(
                "copy",
                toml_edit::value(globs.iter().collect::<toml_edit::Array>()),
            );
        }
        StepKind::Link(path) => {
            table.insert("link", toml_edit::value(path));
        }
        StepKind::RootEntries => {
            table.insert("root_entries", toml_edit::value(true));
        }
        StepKind::Run(line) => {
            table.insert("run", toml_edit::value(line));
        }
        StepKind::Task(name) => {
            table.insert("task", toml_edit::value(name));
            // `params = { from = "app" }`, as the user writes it. A checked step's values are a
            // parameter's: a string or a boolean.
            if !step.params.is_empty() {
                let mut params = toml_edit::InlineTable::new();
                for (key, value) in &step.params {
                    let value: toml_edit::Value = match value {
                        serde_json::Value::Bool(set) => (*set).into(),
                        serde_json::Value::String(text) => text.as_str().into(),
                        other => other.to_string().into(),
                    };
                    params.insert(key, value);
                }
                table.insert("params", toml_edit::value(params));
            }
        }
    }
    if let Some(repository) = &step.repository {
        table.insert("repository", toml_edit::value(repository));
    }
    if step.for_each_repository {
        table.insert("for_each_repository", toml_edit::value(true));
    }
    if let Some(limit) = step.time_limit {
        table.insert("time_limit", toml_edit::value(limit as i64));
    }
    table
}
