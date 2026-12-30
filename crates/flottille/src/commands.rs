//! The `command.*` methods (`docs/commands.md`): a project's named instructions, kept in its file
//! beside its tasks. `/name` in a message to an agent (the user's to a root, a parent's to its
//! child) sends the command's instructions with it. A command grants
//! nothing: what its agent does goes through the gate's classes like any call.

use std::path::Path;

use flottille_core::came::Came;
use flottille_core::claude_folder;
use flottille_core::commands::{self, Command};
use flottille_core::project::Project;
use flottille_core::secrets;
use flottille_core::workspace::Workspace;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::claude_import::Kind;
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
struct Add {
    project: String,
    /// The template's name when it is left out.
    name: Option<String>,
    description: Option<String>,
    instructions: Option<String>,
    /// One of Flottille's commands, written as it is (`commands::TEMPLATES`).
    template: Option<String>,
}

impl Add {
    /// The command it adds, with its name.
    fn command(self) -> Result<(String, Command), Failure> {
        let Some(template) = self.template else {
            let (Some(name), Some(description), Some(instructions)) =
                (self.name, self.description, self.instructions)
            else {
                return Err(Failure::refused(
                    "a command is added with its name, its description and its instructions, or \
                     from a template",
                ));
            };
            return Ok((name, Command::new(description.trim(), instructions)));
        };
        if self.description.is_some() || self.instructions.is_some() {
            return Err(Failure::refused(
                "a template is added as it is: edit the command once it is in the project's file",
            ));
        }
        let command = commands::template(&template).ok_or_else(|| {
            Failure::new(
                "not-found",
                format!(
                    "there is no template {template}: the templates are {}",
                    commands::TEMPLATES.join(", ")
                ),
            )
        })?;
        Ok((self.name.unwrap_or(template), command))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    project: String,
    name: String,
    description: Option<String>,
    instructions: Option<String>,
}

/// Answers a `command.*` request.
pub fn call(daemon: &Daemon, method: &str, params: Value) -> Answer {
    match method {
        "command.list" => {
            let asked: OfProject = serde_json::from_value(params)?;
            let project = projects::load_project(daemon, &asked.project)?;
            Ok(
                json!({"project": project.name, "commands": project.commands.iter()
                .map(|(name, command)| to_json(&project.folder, name, command, false))
                .collect::<Vec<_>>()}),
            )
        }
        "command.show" => {
            let asked: Named = serde_json::from_value(params)?;
            let project = projects::load_project(daemon, &asked.project)?;
            Ok(to_json(
                &project.folder,
                &asked.name,
                find(&project, &asked.name)?,
                true,
            ))
        }
        "command.add" => {
            let asked: Add = serde_json::from_value(params)?;
            let project_name = asked.project.clone();
            let (name, command) = asked.command()?;
            command.check(&name).map_err(Failure::refused)?;
            let project = projects::rewrite(daemon, &project_name, |project, document| {
                if project.commands.contains_key(&name) {
                    return Err(Failure::refused(format!(
                        "project {} already has a command named {name}: edit it, or remove it \
                         first",
                        project.name
                    )));
                }
                put(document, &project.name, &name, &command)
            })?;
            Ok(to_json(
                &project.folder,
                &name,
                find(&project, &name)?,
                true,
            ))
        }
        "command.edit" => {
            let asked: Edit = serde_json::from_value(params)?;
            let name = asked.name.clone();
            let project = projects::rewrite(daemon, &asked.project, |project, document| {
                let mut command = find(project, &name)?.clone();
                if let Some(description) = &asked.description {
                    command.description = description.trim().to_owned();
                }
                if let Some(instructions) = &asked.instructions {
                    command.instructions = instructions.clone();
                }
                command.check(&name).map_err(Failure::refused)?;
                put(document, &project.name, &name, &command)
            })?;
            // An imported one's instructions are read from the project's folder.
            crate::turn::done();
            Ok(to_json(
                &project.folder,
                &asked.name,
                find(&project, &asked.name)?,
                true,
            ))
        }
        "command.detect" => crate::claude_import::detect(daemon, Kind::Command, params),
        "command.import" => crate::claude_import::import(daemon, Kind::Command, params),
        "command.remove" => {
            let asked: Named = serde_json::from_value(params)?;
            let name = asked.name.clone();
            projects::rewrite(daemon, &asked.project, |project, document| {
                find(project, &name)?;
                let commands = document
                    .get_mut("commands")
                    .and_then(toml_edit::Item::as_table_like_mut)
                    .ok_or_else(|| not_a_table(&project.name))?;
                commands.remove(&name);
                if commands.is_empty() {
                    document.remove("commands");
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

fn find<'a>(project: &'a Project, name: &str) -> Result<&'a Command, Failure> {
    project.commands.get(name).ok_or_else(|| {
        Failure::new(
            "not-found",
            format!("project {} has no command named {name}", project.name),
        )
    })
}

fn not_a_table(project: &str) -> Failure {
    Failure::new(
        "invalid-config",
        format!("projects/{project}.toml: commands: must be a table"),
    )
}

/// Writes the command under `[commands.<name>]`, in place of what was there.
pub(crate) fn put(
    document: &mut toml_edit::DocumentMut,
    project: &str,
    name: &str,
    command: &Command,
) -> Result<(), Failure> {
    let mut table = toml_edit::Table::new();
    table.insert("description", toml_edit::value(&command.description));
    // Either its own instructions or the file they are read from, never both.
    if let Some(path) = &command.path {
        table.insert("path", toml_edit::value(path));
    } else {
        table.insert("instructions", toml_edit::value(&command.instructions));
    }
    let commands = document.entry("commands").or_insert_with(|| {
        let mut commands = toml_edit::Table::new();
        // `[commands.<name>]` alone, without an empty `[commands]` above it.
        commands.set_implicit(true);
        toml_edit::Item::Table(commands)
    });
    let commands = commands
        .as_table_like_mut()
        .ok_or_else(|| not_a_table(project))?;
    // An entry edited keeps the comments the user wrote above it, and its form, inline or not.
    match commands
        .get_mut(name)
        .and_then(toml_edit::Item::as_table_like_mut)
    {
        Some(entry) => {
            if command.path.is_some() {
                entry.remove("instructions");
            } else {
                entry.remove("path");
            }
            for (key, value) in table.iter() {
                entry.insert(key, value.clone());
            }
        }
        None => {
            commands.insert(name, toml_edit::Item::Table(table));
        }
    }
    Ok(())
}

/// A command as the protocol shows it; with its instructions when `whole`, those of a command
/// that points at a file read from it now, or why they cannot be (`problem`).
pub(crate) fn to_json(folder: &Path, name: &str, command: &Command, whole: bool) -> Value {
    let mut shown = json!({
        "name": name,
        "description": command.description,
    });
    if let Some(path) = &command.path {
        shown["path"] = path.clone().into();
    }
    if whole {
        match &command.path {
            None => shown["instructions"] = command.instructions.clone().into(),
            Some(path) => {
                crate::test_time::may_hang(folder);
                match claude_folder::command_text(folder, path, &crate::claude_import::guard) {
                    // A file of the project may hold what the project's file would not.
                    Ok(text) => {
                        shown["instructions"] =
                            secrets::mask(&text, &std::env::vars_os().collect()).into()
                    }
                    Err(why) => shown["problem"] = format!("{path}: {why}").into(),
                }
            }
        }
    }
    shown
}

/// A message as it is sent to an agent: what the agent receives, and, when it used commands,
/// what was typed and the commands' names, in the order of their first use. The two texts are
/// kept apart: the one the agent receives holds the project's, the typed one is the sender's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message {
    pub text: String,
    pub typed: Option<String>,
    pub commands: Vec<String>,
    /// The passages it quotes: `text` holds them as the agent reads them, `typed` the user's own
    /// text.
    pub quotes: Vec<flottille_core::quote::Quote>,
    /// The asks it answers, as its writer said them.
    pub seen: flottille_core::approval::Seen,
    /// The things it tells, for what Flottille tells an agent by itself.
    pub came: Vec<Came>,
}

impl Message {
    /// A message sent as it was written.
    pub fn plain(text: &str) -> Message {
        Message::telling(text, Vec::new())
    }

    /// What Flottille tells an agent of the things `came` (`docs/bots.md`, "What came to it").
    pub fn telling(text: &str, came: Vec<Came>) -> Message {
        Message {
            text: text.to_owned(),
            came,
            ..Message::default()
        }
    }
}

/// The message `text` stands for when it is sent to an agent of `project` in `workspace`. Each
/// `/name` of it that names one of the project's commands (`commands::used`) is one: the agent
/// receives what the commands are about and, in a workspace, its repositories, the project's pull
/// requests and the ticket, which the commands Flottille ships read, once; then each command with
/// its description and its instructions, in the order of its first use, once; then the text as it
/// was written, each command marked at its place. Any other text is sent as it is.
///
/// The file of a command is read off the runtime's thread: what the caller knew of the agent
/// before is looked at again after.
pub async fn message_for(
    daemon: &Daemon,
    project: &str,
    workspace: Option<&str>,
    text: &str,
) -> Result<Message, Failure> {
    let Ok(project) = projects::load_project(daemon, project) else {
        return Ok(Message::plain(text));
    };
    // A command that points at a file reads it now: a file changed is read changed. One that
    // cannot be read sends nothing, rather than the bare `/name` as text.
    let expand = |text: &str, project: &Project| {
        commands::expanded(text, &project.commands, |name, command| {
            match &command.path {
                None => Ok(command.instructions.clone()),
                Some(path) => claude_folder::command_text(
                    &project.folder,
                    path,
                    &crate::claude_import::guard,
                )
                .map_err(|why| {
                    format!(
                        "the command {name} reads {path} each time it is used, and {why}; nothing \
                         was sent"
                    )
                }),
            }
        })
    };
    // A message that reads no file asks nothing of the project's folder, answering or not.
    let of_a_file = |name: &str| {
        let command = project.commands.get(name);
        command.is_some_and(|command| command.path.is_some())
    };
    let expanded = match commands::used(text, of_a_file).is_empty() {
        true => expand(text, &project),
        false => {
            let (text, of) = (text.to_owned(), project.clone());
            let read = move || expand(&text, &of);
            crate::git::held::read_in(&project.folder, crate::git::Class::Read, read)
                .await
                .and_then(|expanded| expanded)
        }
    }
    .map_err(Failure::refused)?;
    let Some(expanded) = expanded else {
        return Ok(Message::plain(text));
    };
    let names: Vec<String> = expanded
        .commands
        .iter()
        .map(|(name, _)| name.clone())
        .collect();
    let mut message = match names.as_slice() {
        [name] => format!(
            "The message below uses the command {name} of project {}: its instructions follow, \
             then the message as it was written.\n",
            project.name
        ),
        _ => format!(
            "The message below uses the commands {} of project {}: their instructions follow, in \
             the order they are used, then the message as it was written.\n",
            names.join(", "),
            project.name
        ),
    };
    let workspace = workspace.and_then(|workspace| {
        daemon
            .read(|store| store.workspace(&project.name, workspace))
            .ok()
            .flatten()
    });
    if let Some(workspace) = &workspace {
        message.push_str(&format!(
            "\nIt runs in workspace {} (branch {}).\n",
            workspace.name, workspace.branch
        ));
        message.push_str(&repositories_text(&project, workspace));
        message.push_str(&pull_requests_text(&project));
        if let Some(ticket) = &workspace.ticket {
            message.push_str(&format!(
                "\nThe workspace is linked to the ticket {ticket} (tickets show).\n"
            ));
        }
    }
    for (name, instructions) in &expanded.commands {
        message.push_str(&format!(
            "\n---\n\nThe command {name} of project {}: {}\n\n{instructions}\n",
            project.name,
            project.commands[name].description.trim()
        ));
    }
    message.push_str(&format!(
        "\n---\n\nThe message, each command marked [command <name>] where it was written:\n\n{}",
        expanded.marked
    ));
    Ok(Message {
        text: message,
        typed: Some(text.to_owned()),
        commands: names,
        ..Message::default()
    })
}

/// The workspace's repositories by dependency level, as the project declares them
/// (`depends_on`), each with its base and its remote.
fn repositories_text(project: &Project, workspace: &Workspace) -> String {
    let paths: Vec<String> = workspace
        .repositories
        .iter()
        .map(|r| r.path.clone())
        .collect();
    let mut text = String::from(
        "\nIts repositories, by dependency level (a level is built on the levels before it):\n",
    );
    for (at, level) in project.dependency_levels(&paths).iter().enumerate() {
        let each: Vec<String> = level
            .iter()
            .filter_map(|path| workspace.repositories.iter().find(|r| r.path == *path))
            .map(|r| format!("{} (base {}, on {})", r.path, r.base.branch, r.base.remote))
            .collect();
        text.push_str(&format!("- level {}: {}\n", at + 1, each.join(", ")));
    }
    text
}

/// What the project's file says of its pull requests (`[pull_requests]`).
fn pull_requests_text(project: &Project) -> String {
    let settings = &project.pull_requests;
    let mut text = String::new();
    if let Some(title) = &settings.title {
        text.push_str(&format!(
            "\nA pull request's title follows the project's format: {}\n",
            title.trim()
        ));
    }
    if !settings.reviewers.is_empty() {
        text.push_str(&format!(
            "{}Flottille asks {} to review each pull request it opens.\n",
            if settings.title.is_some() { "" } else { "\n" },
            settings.reviewers.join(", ")
        ));
    }
    text
}
