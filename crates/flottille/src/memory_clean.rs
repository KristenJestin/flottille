//! What the clean check of a global entry knows of this machine (`docs/memory.md`, "Global or
//! project", D9): its projects (names, repositories, folders, forges, tracker, workspaces'
//! branches, private words), those of the other machines it shows (names and remotes), and the
//! names of the vault's entries.

use flottille_core::memory_clean::{Known, PUBLIC_HOSTS, Proper, found, refusal};
use flottille_core::project::Project;
use serde_json::Value;

use crate::daemon::Daemon;

/// The last part of a path or of an address: `app` of `acme/app`.
fn last(text: &str) -> Option<String> {
    text.trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|part| !part.is_empty() && *part != ".")
        .map(str::to_owned)
}

fn public(host: &str) -> bool {
    PUBLIC_HOSTS.contains(&host)
}

/// What is proper to a project of this machine.
fn proper(daemon: &Daemon, project: &Project) -> Proper {
    let mut proper = Proper {
        project: project.name.clone(),
        words: vec![project.name.clone()],
        folders: vec![project.folder.clone()],
        ..Proper::default()
    };
    proper.words.extend(
        project
            .folder
            .file_name()
            .map(|name| name.to_string_lossy().into_owned()),
    );
    if let Some(own) = &project.workspaces_root_own
        && !own.trim().is_empty()
    {
        proper.folders.push(project.workspaces_root.clone());
    }
    proper.words.extend(project.memory.private.iter().cloned());
    for repository in &project.repositories {
        proper.words.extend(last(&repository.path));
        if let Some(forge) = &repository.forge {
            proper.words.push(forge.repository().to_owned());
            proper.words.extend(last(forge.repository()));
            if !public(forge.host()) {
                proper.hosts.push(forge.host().to_owned());
            }
        }
    }
    match &project.tracker {
        Some(flottille_core::declared::ProjectTracker::Jira { site, projects, .. }) => {
            proper.hosts.push(site.clone());
            proper.keys.extend(projects.iter().cloned());
        }
        Some(flottille_core::declared::ProjectTracker::Github { .. }) | None => {}
    }
    let workspaces = daemon
        .read(|store| store.workspaces(Some(&project.name)))
        .unwrap_or_default();
    for workspace in workspaces {
        proper.folders.push(workspace.folder);
        proper.branches.push(workspace.branch);
    }
    proper.words.sort();
    proper.words.dedup();
    proper
}

/// What is proper to a project another machine told in its list (`{name, remotes}`): its name,
/// and its repositories' names and hosts from their remotes (`host/owner/name`).
fn told(project: &Value) -> Option<Proper> {
    let name = project["name"].as_str()?;
    let mut proper = Proper {
        project: name.to_owned(),
        words: vec![name.to_owned()],
        ..Proper::default()
    };
    for remote in project["remotes"].as_array().into_iter().flatten() {
        let Some((host, repository)) = remote.as_str().and_then(|remote| remote.split_once('/'))
        else {
            continue;
        };
        proper.words.push(repository.to_owned());
        proper.words.extend(last(repository));
        if !public(host) {
            proper.hosts.push(host.to_owned());
        }
    }
    Some(proper)
}

/// Everything the clean check knows of this machine now.
pub fn known(daemon: &Daemon) -> Known {
    let mut projects: Vec<Proper> = crate::projects::all(daemon)
        .iter()
        .map(|project| proper(daemon, project))
        .collect();
    let machines = daemon
        .read(|store| store.machine_sessions())
        .unwrap_or_default();
    for (_, _, list, _) in machines {
        projects.extend(
            list["projects"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(told),
        );
    }
    let vault = daemon
        .read(|store| store.vault_entries())
        .unwrap_or_default()
        .into_iter()
        .map(|entry| entry.name)
        .collect();
    Known {
        projects,
        vault,
        home: std::env::var_os("HOME").map(Into::into),
    }
}

/// Why a global write holding `texts` is refused (`refused: names …`), or `None` when it names
/// nothing proper to a project.
pub fn refused(daemon: &Daemon, texts: &[&str]) -> Option<String> {
    refusal(&found(&known(daemon), texts))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn another_machines_project_is_known_by_its_name_and_remotes() {
        let proper = told(&json!({"name": "orbit",
            "remotes": ["github.com/acme/orbit-api", "git.example.org/team/orbit-web"]}))
        .unwrap();
        assert_eq!(proper.project, "orbit");
        assert_eq!(
            proper.words,
            [
                "orbit",
                "acme/orbit-api",
                "orbit-api",
                "team/orbit-web",
                "orbit-web"
            ]
        );
        assert_eq!(proper.hosts, ["git.example.org"]);
        let known = Known {
            projects: vec![proper],
            ..Known::default()
        };
        let why = refusal(&found(&known, &["the orbit-web build is slow"])).unwrap();
        assert!(
            why.contains("`orbit-web`, proper to project orbit"),
            "{why}"
        );
    }
}
