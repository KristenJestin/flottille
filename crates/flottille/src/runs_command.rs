//! `flottille runs` (`flottille commands` before tasks): the commands the agents run and the tasks
//! the user ran, listed by project, and stopped (`docs/cli.md`).

use clap::Subcommand;
use flottille_core::ansi;
use flottille_core::paths::Paths;
use serde_json::{Value, json};

use crate::client::Client;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Subcommand)]
pub enum RunsAction {
    /// The commands running now, of a project or of all of them
    List {
        project: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Stop a running command and everything it started: the agent that ran it is told
    Stop { run: String },
    /// Run a command again, in the same place: it is stopped first if it runs, and its agent is
    /// told. A task that changed since is said, and runs again only with --read
    Restart {
        run: String,
        /// What the refusal of a task that changed gave: runs it as it is now, as you read it
        #[arg(long)]
        read: Option<String>,
    },
}

pub fn run(paths: &Paths, action: RunsAction) -> Result<()> {
    let mut client = Client::connect_or_start(paths)?;
    match action {
        RunsAction::List { project, json } => {
            let listed = client.request("run.list", json!({"project": project}))?;
            if json {
                println!("{listed}");
            } else {
                print!("{}", commands_text(&listed));
            }
        }
        RunsAction::Stop { run } => {
            let stopped = client.request("run.stop", json!({"run": run}))?;
            let state = stopped["run"]["state"].as_str().unwrap_or("?");
            match stopped["run"]["agent"].as_str() {
                Some(_) => println!("Run {run} is {state}; its agent is told it was you."),
                None => println!("Run {run} is {state}."),
            }
        }
        RunsAction::Restart { run, read } => {
            let mut asked = json!({"run": run});
            if let Some(read) = read {
                asked["read"] = read.into();
            }
            let restarted = client.request("run.restart", asked).map_err(|error| {
                let changed = error
                    .downcast_ref::<crate::client::DaemonError>()
                    .filter(|refused| refused.code == "changed")
                    .and_then(|refused| {
                        let read = refused.data.as_ref()?["read"].as_str()?;
                        Some(format!(
                            "{}\n`{} runs restart {run} --read {read}` runs it again as it is now.",
                            refused.message,
                            crate::program::name()
                        ))
                    });
                changed.map_or(error, Into::into)
            })?;
            let new = restarted["run"]["run"].as_str().unwrap_or("?");
            match restarted["run"]["agent"].as_str() {
                Some(_) => println!("Run {run} restarted as {new}; its agent is told."),
                None => println!("Run {run} restarted as {new}."),
            }
            if let Some(notice) = restarted["notice"].as_str() {
                println!("{notice}.");
            }
        }
    }
    Ok(())
}

fn commands_text(listed: &Value) -> String {
    let commands = listed["commands"].as_array().map_or(&[][..], Vec::as_slice);
    if commands.is_empty() {
        return "No command is running.\n".into();
    }
    let mut text = String::new();
    for command in commands {
        let place = match (command["project"].as_str(), command["workspace"].as_str()) {
            (Some(project), Some(workspace)) => format!("{project}/{workspace}"),
            (Some(project), None) => project.to_owned(),
            _ => "?".to_owned(),
        };
        let who = match command["agent"].as_str() {
            Some(agent) => format!("agent {agent}"),
            None => "you".to_owned(),
        };
        text.push_str(&format!(
            "{} {who} ({place}): {}\n",
            command["run"].as_str().unwrap_or("?"),
            command["line"].as_str().unwrap_or("?"),
        ));
        // The program's own colours are for the window: a terminal shows the words.
        let last = ansi::strip(command["last_line"].as_str().unwrap_or_default());
        if !last.is_empty() {
            text.push_str(&format!("    {last}\n"));
        }
    }
    text.push_str("Stop one with `flottille runs stop <run>`.\n");
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_is_shown_with_its_agent_or_you_its_place_and_its_last_line_without_colours() {
        let listed = json!({"commands": [
            {"run": "r1", "agent": "3f9a1c0b7d2e", "project": "app", "workspace": "login",
                "line": "npm run dev", "last_line": "\u{1b}[32mready\u{1b}[0m on :3000"},
            {"run": "r2", "agent": null, "project": "app", "workspace": null,
                "line": "make test", "last_line": ""}]});

        assert_eq!(
            commands_text(&listed),
            "r1 agent 3f9a1c0b7d2e (app/login): npm run dev\n    ready on :3000\n\
             r2 you (app): make test\n\
             Stop one with `flottille runs stop <run>`.\n"
        );
        assert_eq!(
            commands_text(&json!({"commands": []})),
            "No command is running.\n"
        );
    }
}
