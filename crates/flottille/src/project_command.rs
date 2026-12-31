//! `flottille project`: registering folders and looking after what Flottille keeps for them.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Subcommand;
use flottille_core::declared::{ProjectTracker, RepositoryForge};
use flottille_core::paths::Paths;
use flottille_core::protocol::{Author, ProjectCreate, ProjectFolder, ProjectName, ProjectPlace};
use serde_json::Value;

use crate::client::Client;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Subcommand)]
pub enum ProjectAction {
    /// Register a folder: its repositories are detected and shown, and you confirm them. One with
    /// none gets a repository and a first commit of what it holds, its files as they are
    Add {
        folder: PathBuf,
        /// The project's name (default: a slug of the folder's name)
        #[arg(long)]
        name: Option<String>,
        #[command(flatten)]
        author: AuthorArgs,
        /// Register without asking
        #[arg(short, long)]
        yes: bool,
        #[arg(long)]
        json: bool,
    },
    /// Make a project from nothing: its folder, its repository and a first commit
    New {
        /// In your words: the folder and the project are named by a slug of it
        name: String,
        /// The folder it goes in (default: beside your other projects, else ~/Flottille)
        #[arg(long = "in", value_name = "FOLDER")]
        parent: Option<PathBuf>,
        #[command(flatten)]
        author: AuthorArgs,
        #[arg(long)]
        json: bool,
    },
    /// The registered projects, or with --hidden the projects this machine's window hides
    List {
        /// The projects hidden on this machine instead
        #[arg(long)]
        hidden: bool,
        #[arg(long)]
        json: bool,
    },
    /// Hide a project on this machine: its row and its sessions leave this machine's window, and
    /// nothing changes for the project, its sessions or its machine
    Hide {
        name: String,
        #[arg(long)]
        json: bool,
    },
    /// Show a project hidden on this machine again
    Unhide {
        name: String,
        #[arg(long)]
        json: bool,
    },
    /// One project's configuration
    Show {
        name: String,
        #[arg(long)]
        json: bool,
    },
    /// The project's work: each ticket with its sessions and its pull requests as one piece, what
    /// waits for you first
    Work {
        name: String,
        #[arg(long)]
        json: bool,
    },
    /// Remove a project: stop its agents and command runs, remove its workspaces, forget its
    /// configuration. Its folder and its repositories are never touched; a workspace holding
    /// work not committed or not pushed is kept
    Remove {
        name: String,
        /// Also remove the workspaces holding work not committed or not pushed: it is lost.
        /// What would be lost is shown and you confirm it
        #[arg(long)]
        discard: bool,
        /// Discard without asking
        #[arg(short, long, requires = "discard")]
        yes: bool,
        #[arg(long)]
        json: bool,
    },
    /// Detect the repositories again and say how they differ from the configuration
    Check {
        name: String,
        #[arg(long)]
        json: bool,
    },
    /// Each repository's commit checks, and the lines its hooks propose, read and never run
    CommitChecks {
        name: String,
        #[arg(long)]
        json: bool,
    },
    /// Replace one repository's commit checks: none given removes them
    SetCommitChecks {
        name: String,
        /// The repository's path in the project, `.` for the project's folder
        repository: String,
        /// A line run before an agent's commit in the repository; one per option
        #[arg(long = "pre-commit", value_name = "LINE")]
        pre_commit: Vec<String>,
        /// A line run on the commit's message, `{message_file}`; one per option
        #[arg(long = "commit-msg", value_name = "LINE")]
        commit_msg: Vec<String>,
        #[arg(long)]
        json: bool,
    },
    /// Change one of the project's settings
    Edit {
        name: String,
        /// Whether its agents' runs may open windows on your screen: each run gets the session's
        /// Wayland socket alone (X11 only without Wayland, where a client can read what is typed
        /// in other windows and type into them)
        #[arg(long, value_parser = ["on", "off"], required_unless_present = "title_rule")]
        windows: Option<String>,
        /// How its sessions are titled, in your words, in place of the global rule; empty to
        /// follow the global one
        #[arg(long)]
        title_rule: Option<String>,
        #[arg(long)]
        json: bool,
    },
}

/// Who signs the first commit, when Git was told no name.
#[derive(clap::Args)]
pub struct AuthorArgs {
    /// The name on the commits of this project alone, when Git has none
    #[arg(long, requires = "author_email")]
    author_name: Option<String>,
    /// The email address on the commits of this project alone, when Git has none
    #[arg(long, requires = "author_name")]
    author_email: Option<String>,
}

impl AuthorArgs {
    fn given(self) -> Option<Author> {
        Some(Author {
            name: self.author_name?,
            email: self.author_email?,
        })
    }
}

/// `path` as the daemon takes it, which does not know where the command runs.
fn absolute(path: &std::path::Path) -> Result<String> {
    Ok(std::path::absolute(path)?
        .to_str()
        .ok_or("the folder's path is not valid UTF-8")?
        .to_owned())
}

/// Fails (without a message of its own) when `list` found a file it cannot use, or `check` a
/// difference: the output says what.
pub fn run(paths: &Paths, action: ProjectAction) -> Result<ExitCode> {
    let mut client = Client::connect_or_start(paths)?;
    let mut ask = |method: &str, params: Value| {
        client
            .request(method, params)
            .map_err(|error| Box::<dyn std::error::Error>::from(in_full(paths, &error.to_string())))
    };
    let name = |name: String| serde_json::to_value(ProjectName { name });
    let outcome = |ok: bool| {
        if ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        }
    };
    match action {
        ProjectAction::Add {
            folder,
            name,
            author,
            yes,
            json,
        } => {
            let found = ask(
                "project.detect",
                serde_json::to_value(ProjectFolder {
                    folder: absolute(&folder)?,
                    name,
                    repositories: None,
                })?,
            )?;
            let file = paths.projects().join(format!(
                "{}.toml",
                found["name"].as_str().unwrap_or_default()
            ));
            eprintln!("{}", detected_text(&found, &file));
            if !yes {
                confirm(
                    "Register it?",
                    "not registered",
                    "use --yes to register without asking",
                )?;
            }
            // What was shown is what is registered: the daemon refuses if the folder changed meanwhile.
            let project = ask(
                "project.add",
                serde_json::json!({
                    "folder": found["folder"],
                    "name": found["name"],
                    "repositories": found["repositories"],
                    "start": !found["start"].is_null(),
                    "author": author.given(),
                }),
            )?;
            if json {
                println!("{project}");
            } else {
                println!(
                    "Registered project {}. Its configuration is {}.",
                    project["name"].as_str().unwrap_or_default(),
                    file.display()
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        ProjectAction::New {
            name,
            parent,
            author,
            json,
        } => {
            let place = ProjectPlace {
                name,
                parent: parent.as_deref().map(absolute).transpose()?,
            };
            let author = author.given();
            let project = ask(
                "project.create",
                serde_json::to_value(ProjectCreate { place, author })?,
            )?;
            match json {
                true => println!("{project}"),
                false => println!(
                    "Made project {} in {}, with its repository and a first commit.",
                    text(&project, "name"),
                    text(&project, "folder")
                ),
            }
            Ok(ExitCode::SUCCESS)
        }
        ProjectAction::List { hidden: true, json } => {
            let listed = ask("project.hidden", Value::Null)?;
            if json {
                println!("{listed}");
            } else {
                print!("{}", hidden_text(&listed));
            }
            Ok(ExitCode::SUCCESS)
        }
        ProjectAction::Hide { name: wanted, json } => {
            let hidden = ask("project.hide", name(wanted.clone())?)?;
            match json {
                true => println!("{hidden}"),
                false => println!("Hid {wanted} on this machine."),
            }
            Ok(ExitCode::SUCCESS)
        }
        ProjectAction::Unhide { name: wanted, json } => {
            let hidden = ask("project.unhide", name(wanted.clone())?)?;
            match json {
                true => println!("{hidden}"),
                false => println!("Showing {wanted} again on this machine."),
            }
            Ok(ExitCode::SUCCESS)
        }
        ProjectAction::List { json, .. } => {
            let list = ask("project.list", Value::Null)?;
            let errors = list["errors"].as_array().map_or(&[][..], Vec::as_slice);
            if json {
                println!("{list}");
            } else {
                print!("{}", list_text(&list));
            }
            for error in errors {
                eprintln!(
                    "{}",
                    in_full(
                        paths,
                        &format!(
                            "{}: {}",
                            error["file"].as_str().unwrap_or_default(),
                            error["message"].as_str().unwrap_or_default()
                        )
                    )
                );
            }
            Ok(outcome(errors.is_empty()))
        }
        ProjectAction::Show { name: wanted, json } => {
            let project = ask("project.show", name(wanted)?)?;
            if json {
                println!("{project}");
            } else {
                print!("{}", show_text(&project));
            }
            Ok(ExitCode::SUCCESS)
        }
        ProjectAction::Work { name, json } => {
            let work = ask("project.work", serde_json::json!({"project": name}))?;
            match json {
                true => println!("{work}"),
                false => print!("{}", work_text(&work)),
            }
            Ok(ExitCode::SUCCESS)
        }
        ProjectAction::Remove {
            name: wanted,
            discard,
            yes,
            json,
        } => {
            let mut asked = serde_json::json!({"name": wanted});
            if discard {
                // What is discarded is what was shown and confirmed: the daemon keeps a workspace
                // that changed meanwhile.
                let removal = ask("project.removal", name(wanted.clone())?)?;
                let losses = losses_text(&removal);
                eprint!("{losses}");
                if !yes && !losses.is_empty() {
                    confirm(
                        "Discard it and remove the project?",
                        "not removed, nothing was touched",
                        "use --yes to discard without asking",
                    )?;
                }
                asked["discard"] = removal["workspaces"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|w| {
                        serde_json::json!({
                            "name": w["name"],
                            "losses": w["losses"],
                            "digest": w["digest"],
                        })
                    })
                    .collect();
            }
            let removed = ask("project.remove", asked)?;
            if json {
                println!("{removed}");
            } else {
                print!("{}", removed_text(&removed));
            }
            Ok(ExitCode::SUCCESS)
        }
        ProjectAction::Check { name: wanted, json } => {
            let result = ask("project.check", name(wanted)?)?;
            let same = list_of(&result["new"]).is_empty() && list_of(&result["missing"]).is_empty();
            if json {
                println!("{result}");
            } else {
                print!("{}", check_text(&result));
            }
            Ok(outcome(same))
        }
        ProjectAction::CommitChecks { name: wanted, json } => {
            let checks = ask("project.commit_checks", name(wanted)?)?;
            match json {
                true => println!("{checks}"),
                false => print!("{}", commit_checks_text(&checks)),
            }
            Ok(ExitCode::SUCCESS)
        }
        ProjectAction::SetCommitChecks {
            name,
            repository,
            pre_commit,
            commit_msg,
            json,
        } => {
            let asked = flottille_core::protocol::CommitChecks {
                name,
                repository,
                pre_commit,
                commit_msg,
            };
            let checks = ask("project.set_commit_checks", serde_json::to_value(asked)?)?;
            match json {
                true => println!("{checks}"),
                false => print!("{}", commit_checks_text(&checks)),
            }
            Ok(ExitCode::SUCCESS)
        }
        ProjectAction::Edit {
            name,
            windows,
            title_rule,
            json,
        } => {
            if let Some(windows) = windows {
                // The tracker is given as it stands: `project.set_settings` removes one left out.
                let current = ask(
                    "project.settings",
                    serde_json::to_value(ProjectName { name: name.clone() })?,
                )?;
                let on = windows == "on";
                let saved = ask(
                    "project.set_settings",
                    serde_json::json!({"name": name, "tracker": current["tracker"], "windows": on}),
                )?;
                match json {
                    true => println!("{saved}"),
                    false => println!(
                        "{}",
                        match saved["windows"] == true {
                            true => format!(
                                "Project {name}: its agents' runs may open windows on your screen."
                            ),
                            false => format!(
                                "Project {name}: its agents' runs open no window on your screen."
                            ),
                        }
                    ),
                }
            }
            if let Some(title_rule) = title_rule {
                let saved = ask(
                    "project.set_conventions",
                    serde_json::json!({"name": name, "title_rule": title_rule}),
                )?;
                match json {
                    true => println!("{saved}"),
                    false => println!(
                        "{}",
                        match saved["title_rule"].as_str() {
                            Some(rule) => format!(
                                "Project {name}: its sessions are titled by its rule: {}.",
                                rule.trim_end_matches('.')
                            ),
                            None => format!(
                                "Project {name}: its sessions are titled by the global rule."
                            ),
                        }
                    ),
                }
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// Each repository's commit checks by hook, then what its hooks propose and what they hold that
/// cannot be a check.
fn commit_checks_text(checks: &Value) -> String {
    let mut out = String::new();
    for repository in checks["repositories"].as_array().into_iter().flatten() {
        out.push_str(&format!("{}\n", text(repository, "path")));
        for (hook, key) in [("pre-commit", "pre_commit"), ("commit-msg", "commit_msg")] {
            let lines = list_of(&repository[key]);
            match lines.is_empty() {
                true => out.push_str(&format!("  {hook}: none\n")),
                false => {
                    out.push_str(&format!("  {hook}:\n"));
                    for line in lines {
                        out.push_str(&format!("    {line}\n"));
                    }
                }
            }
        }
        for proposal in repository["proposed"].as_array().into_iter().flatten() {
            out.push_str(&format!(
                "  proposed for {} (from {}): {}\n",
                text(proposal, "hook"),
                text(proposal, "from"),
                text(proposal, "line")
            ));
        }
        for left in repository["left_out"].as_array().into_iter().flatten() {
            out.push_str(&format!(
                "  left out of {} ({}): {}: {}\n",
                text(left, "from"),
                text(left, "hook"),
                text(left, "line"),
                text(left, "why")
            ));
        }
    }
    out
}

/// The daemon names a configuration file `projects/<name>.toml`; the user needs to know which
/// file to open, so the folder it is in comes in front.
pub fn in_full(paths: &Paths, message: &str) -> String {
    match message.strip_prefix("projects/") {
        Some(rest) => format!("{}/{rest}", paths.projects().display()),
        None => message.to_owned(),
    }
}

/// Asks `question` on the standard input; anything but a yes refuses with `refused`, and no
/// answer at all says `instead` too.
pub(crate) fn confirm(question: &str, refused: &str, instead: &str) -> Result<()> {
    eprint!("{question} [y/N] ");
    std::io::stderr().flush()?;
    let mut answer = String::new();
    if std::io::stdin().lock().read_line(&mut answer)? == 0 {
        eprintln!();
        return Err(format!("{refused}: nothing to read an answer from, {instead}").into());
    }
    match answer.trim().to_lowercase().as_str() {
        "y" | "yes" => Ok(()),
        _ => Err(refused.into()),
    }
}

/// What `project.remove` did: what it stopped, removed and kept, and why.
fn removed_text(removed: &Value) -> String {
    let mut out = match removed["project_kept"].as_str() {
        Some(kept) => format!("The project is not removed: {kept}.\n"),
        None => format!(
            "Removed project {}. Its folder was not touched.\n",
            text(removed, "removed")
        ),
    };
    let entries = |value: &Value| value.as_array().cloned().unwrap_or_default();
    for agent in entries(&removed["stopped"]["agents"]) {
        let title = match agent["title"].as_str() {
            Some(title) => format!(" ({title})"),
            None => String::new(),
        };
        out.push_str(&format!(
            "Stopped the agent {}{title}.\n",
            text(&agent, "id")
        ));
    }
    for run in entries(&removed["stopped"]["runs"]) {
        out.push_str(&format!(
            "Stopped the command run {} ({}).\n",
            text(&run, "run"),
            text(&run, "line")
        ));
    }
    for workspace in entries(&removed["workspaces"]["removed"]) {
        out.push_str(&format!(
            "Removed the workspace {}.{}\n",
            text(&workspace, "name"),
            crate::workspaces::left_said(&workspace).unwrap_or_default()
        ));
    }
    let kept = entries(&removed["workspaces"]["kept"]);
    for workspace in &kept {
        let changed = match workspace["changed"] == true {
            true => " (it changed since it was shown)",
            false => "",
        };
        out.push_str(&format!(
            "Kept the workspace {}{changed}: {}.\n",
            text(workspace, "name"),
            list_of(&workspace["why"]).join("; ")
        ));
    }
    if !kept.is_empty() {
        out.push_str(
            "A workspace kept stays on disk with its branch: save its work, then remove it with \
             `flottille workspace remove <project> <name>`.\n",
        );
    }
    out
}

/// What each workspace of `project.removal` would lose, said before it is discarded.
fn losses_text(removal: &Value) -> String {
    let mut out = String::new();
    for workspace in removal["workspaces"].as_array().into_iter().flatten() {
        let losses = list_of(&workspace["losses"]);
        if !losses.is_empty() {
            out.push_str(&format!(
                "The workspace {} would lose: {}.\n",
                text(workspace, "name"),
                losses.join("; ")
            ));
        }
    }
    out
}

fn list_of(value: &Value) -> Vec<&str> {
    value.as_array().map_or_else(Vec::new, |items| {
        items.iter().filter_map(Value::as_str).collect()
    })
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

fn detected_text(found: &Value, file: &std::path::Path) -> String {
    let repositories = list_of(&found["repositories"]);
    let mut shown = format!(
        "Project {}, folder {}\n",
        text(found, "name"),
        text(found, "folder")
    );
    if repositories.is_empty() {
        shown.push_str(
            "There is no Git repository yet: Flottille starts one there and records its files in \
             a first commit. None of them is changed.",
        );
        let left = list_of(&found["start"]["left_out"]);
        if !left.is_empty() {
            shown.push_str(&format!("\nLeft out: {}.", left.join(", ")));
        }
        return shown;
    }
    shown.push_str(&match repositories.len() {
        1 => "1 repository:\n".to_owned(),
        count => format!("{count} repositories:\n"),
    });
    for repository in &repositories {
        shown.push_str(&format!(
            "  {repository}, base branch {}\n",
            text(&found["base"], repository)
        ));
    }
    shown.push_str(&format!(
        "Each takes the remote origin; edit {} to change that.",
        file.display()
    ));
    shown
}

/// The projects this machine hides, one a line.
fn hidden_text(listed: &Value) -> String {
    let names = list_of(&listed["hidden"]);
    match names.is_empty() {
        true => "No project is hidden on this machine.\n".to_owned(),
        false => names.iter().map(|name| format!("{name}\n")).collect(),
    }
}

fn list_text(list: &Value) -> String {
    let projects = list["projects"].as_array().map_or(&[][..], Vec::as_slice);
    let left = list["unconfigured"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    if projects.is_empty() && list["errors"].as_array().is_none_or(Vec::is_empty) && left.is_empty()
    {
        return "No project is registered. Add one with `flottille project add <folder>`.\n".into();
    }
    let width = |key: &str, title: &str| {
        projects
            .iter()
            .map(|project| text(project, key).chars().count())
            .chain([title.len()])
            .max()
            .unwrap_or(0)
    };
    let (names, folders) = (width("name", "NAME"), width("folder", "FOLDER"));
    let mut table = format!("{:names$}  {:folders$}  REPOSITORIES\n", "NAME", "FOLDER");
    for project in projects {
        let count = project["repositories"].as_array().map_or(0, Vec::len);
        table.push_str(&format!(
            "{:names$}  {:folders$}  {count}\n",
            text(project, "name"),
            text(project, "folder"),
        ));
    }
    if !left.is_empty() {
        table.push_str(
            "\nNo settings file, with sessions or workspaces left \
             (`flottille project remove <name>` removes them):\n",
        );
        for project in left {
            let counted = |key: &str, noun: &str| match project[key].as_u64() {
                Some(1) => format!("1 {noun}"),
                other => format!("{} {noun}s", other.unwrap_or_default()),
            };
            table.push_str(&format!(
                "{}  {}  {}\n",
                text(project, "name"),
                counted("sessions", "session"),
                counted("workspaces", "workspace"),
            ));
        }
    }
    table
}

fn show_text(project: &Value) -> String {
    let mut shown = format!("{}\n", text(project, "name"));
    let set = &project["default_repositories"];
    let takes = match set.as_str() {
        Some(_) => "all repositories".to_owned(),
        None => list_of(set).join(", "),
    };
    for (label, value) in [
        ("folder", text(project, "folder").to_owned()),
        ("branch prefix", text(project, "branch_prefix").to_owned()),
        (
            "workspaces root",
            text(project, "workspaces_root").to_owned(),
        ),
        ("workspaces take", takes),
        ("helpers at once", project["max_children"].to_string()),
    ] {
        shown.push_str(&format!("  {label}: {value}\n"));
    }
    if let Some(why) = project["workspaces_default_error"].as_str() {
        shown.push_str(&format!(
            "  workspaces.toml is not followed, the data folder is used: {why}\n"
        ));
    }
    let never: Vec<String> = project["never"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|entry| list_of(entry).join(" "))
        .collect();
    if !never.is_empty() {
        shown.push_str(&format!("  never: {}\n", never.join(", ")));
    }

    shown.push_str("Repositories:\n");
    for repository in project["repositories"].as_array().into_iter().flatten() {
        shown.push_str(&format!(
            "  {}: remote {}, base {}",
            text(repository, "path"),
            text(repository, "remote"),
            list_of(&repository["base"]).join(" then "),
        ));
        let after = list_of(&repository["depends_on"]);
        if !after.is_empty() {
            shown.push_str(&format!(", after {}", after.join(", ")));
        }
        let forge = serde_json::from_value::<RepositoryForge>(repository["forge"].clone());
        match forge {
            Ok(forge) => shown.push_str(&format!(", on {}", forge.said())),
            Err(_) => shown.push_str(", no forge set"),
        }
        shown.push('\n');
    }
    let tracker = serde_json::from_value::<ProjectTracker>(project["tracker"].clone());
    shown.push_str(&match tracker {
        Ok(tracker) => format!("Tickets: {}\n", tracker.said()),
        Err(_) => "Tickets: no tracker set\n".to_owned(),
    });
    for obsolete in list_of(&project["obsolete"]) {
        shown.push_str(&format!("Not read: {obsolete}\n"));
    }
    if let Some(variables) = project["variables"].as_object() {
        shown.push_str("Variables:\n");
        for (name, value) in variables {
            shown.push_str(&format!(
                "  {name} = {}\n",
                value.as_str().unwrap_or_default()
            ));
        }
    }
    if let Some(tasks) = project["tasks"].as_object() {
        shown.push_str("Tasks:\n");
        for (name, command) in tasks {
            let flags: Vec<String> = ["serve", "check", "read_only", "ask_before_running"]
                .into_iter()
                .filter(|flag| command[flag] == true)
                .map(|flag| flag.replace('_', " "))
                .collect();
            let mut details: Vec<String> = command["repository"]
                .as_str()
                .map(|repository| format!("in {repository}"))
                .into_iter()
                .collect();
            if !flags.is_empty() {
                details.push(flags.join(", "));
            }
            shown.push_str(&format!("  {name}: {}", text(command, "line")));
            if !details.is_empty() {
                shown.push_str(&format!(" ({})", details.join("; ")));
            }
            shown.push('\n');
        }
    }
    shown
}

/// The pieces of `project.work`, a line each under the state they are in: the title, the tickets and
/// the pull requests, and what the piece is doing when that says more.
fn work_text(work: &Value) -> String {
    let rows = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let mut shown = String::new();
    let mut group = String::new();
    for piece in rows(&work["pieces"]) {
        let state = text(&piece, "state");
        if state != group {
            let said = flottille_protocol::words::task_state_said(state);
            shown.push_str(&format!("{said}\n"));
            group = state.to_owned();
        }
        let held: Vec<String> = [rows(&piece["tickets"]), rows(&piece["pulls"])]
            .concat()
            .iter()
            .map(|one| match one["repository"].as_str() {
                Some(repository) if repository != "." => {
                    format!("{repository} {}", text(one, "key"))
                }
                _ => text(one, "key").to_owned(),
            })
            .collect();
        shown.push_str(&format!("  {}", text(&piece, "title")));
        if !held.is_empty() {
            shown.push_str(&format!(" ({})", held.join(", ")));
        }
        let doing = &piece["doing"];
        if doing["code"] != group.as_str() && doing["code"] != "you" {
            shown.push_str(&format!(": {}", text(doing, "says")));
        }
        shown.push('\n');
    }
    if shown.is_empty() {
        shown.push_str(&format!("No work in {}.\n", text(work, "project")));
    }
    if work["more"] == true {
        shown.push_str("There is more than one answer holds: the last pieces are left out.\n");
    }
    shown
}

fn check_text(result: &Value) -> String {
    let (new, missing) = (list_of(&result["new"]), list_of(&result["missing"]));
    if new.is_empty() && missing.is_empty() {
        return format!(
            "Project {}: the repositories match the configuration.\n",
            text(result, "name")
        );
    }
    let mut shown = String::new();
    if !new.is_empty() {
        shown.push_str(&format!(
            "Repositories found and not in the configuration: {}\n",
            new.join(", ")
        ));
    }
    if !missing.is_empty() {
        shown.push_str(&format!(
            "Repositories in the configuration, not found: {}\n",
            missing.join(", ")
        ));
    }
    shown
}
