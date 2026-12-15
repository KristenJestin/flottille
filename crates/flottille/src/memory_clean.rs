//! What the clean check of a global entry knows of this machine (`docs/memory.md`, "Global or
//! project", D9): its projects (names, repositories, folders, forges, tracker, workspaces'
//! branches, private words), those of the other machines it shows (their names and remotes, and
//! the words each told over its link), and the names of the vault's entries. Machines are one: a
//! global write is refused on any machine as on the project's own.

use flottille_core::declared::ProjectTracker;
use flottille_core::memory_clean::{Known, PUBLIC_HOSTS, Proper, found, refusal};
use flottille_core::project::Project;
use flottille_link::{ProjectWords, WordList};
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

/// The keys of a project's tracker's tickets.
fn keys(project: &Project) -> Vec<String> {
    match &project.tracker {
        Some(ProjectTracker::Jira { projects, .. }) => projects.clone(),
        Some(ProjectTracker::Github { .. }) | None => Vec::new(),
    }
}

/// The branches of a project's workspaces.
fn branches(daemon: &Daemon, project: &str) -> Vec<String> {
    daemon
        .read(|store| store.workspaces(Some(project)))
        .unwrap_or_default()
        .into_iter()
        .map(|workspace| workspace.branch)
        .collect()
}

/// The base branches of a project's repositories, each once.
fn bases(project: &Project) -> Vec<String> {
    let mut bases: Vec<String> = Vec::new();
    for base in project
        .repositories
        .iter()
        .flat_map(|repository| &repository.base)
    {
        if !bases.contains(base) {
            bases.push(base.clone());
        }
    }
    bases
}

/// What is proper to a project of this machine.
fn proper(daemon: &Daemon, project: &Project) -> Proper {
    let mut proper = Proper {
        names: vec![project.name.clone()],
        private: project.memory.private.clone(),
        folders: vec![project.folder.clone()],
        keys: keys(project),
        ..Proper::default()
    };
    proper.names.extend(
        project
            .folder
            .file_name()
            .map(|name| name.to_string_lossy().into_owned()),
    );
    if project
        .workspaces_root_own
        .as_deref()
        .is_some_and(|own| !own.trim().is_empty())
    {
        proper.folders.push(project.workspaces_root.clone());
    }
    proper.bases = bases(project);
    for repository in &project.repositories {
        proper.repositories.extend(last(&repository.path));
        if let Some(forge) = &repository.forge {
            proper.repositories.push(forge.repository().to_owned());
            proper.repositories.extend(last(forge.repository()));
            if !public(forge.host()) {
                proper.hosts.push(forge.host().to_owned());
            }
        }
    }
    if let Some(ProjectTracker::Jira { site, .. }) = &project.tracker {
        proper.hosts.push(site.clone());
    }
    let workspaces = daemon
        .read(|store| store.workspaces(Some(&project.name)))
        .unwrap_or_default();
    for workspace in workspaces {
        proper.folders.push(workspace.folder);
        proper.branches.push(workspace.branch);
    }
    proper
}

/// What is proper to a project another machine told in its list (`{name, remotes}`), with the
/// words it told of it (`{name, private, keys, branches}`): its name, its repositories' names and
/// hosts from their remotes (`host/owner/name`), its private words, tracker keys and branches.
fn told(project: &Value, words: &[ProjectWords]) -> Option<Proper> {
    let name = project["name"].as_str()?;
    let mut proper = Proper {
        names: vec![name.to_owned()],
        ..Proper::default()
    };
    for remote in project["remotes"].as_array().into_iter().flatten() {
        let Some((host, repository)) = remote.as_str().and_then(|remote| remote.split_once('/'))
        else {
            continue;
        };
        proper.repositories.push(repository.to_owned());
        proper.repositories.extend(last(repository));
        if !public(host) {
            proper.hosts.push(host.to_owned());
        }
    }
    if let Some(words) = words.iter().find(|words| words.name == name) {
        proper.names.extend(words.folder.iter().cloned());
        proper.private.extend(words.private.iter().cloned());
        proper.keys.extend(words.keys.iter().cloned());
        proper.branches.extend(words.branches.iter().cloned());
        proper.bases.extend(words.bases.iter().cloned());
    }
    Some(proper)
}

/// What this machine tells the machines it links to of its projects' words (`MachineMessage::
/// Words`): each project's private words, tracker keys and workspaces' branches.
pub fn words_of(daemon: &Daemon) -> WordList {
    let mut projects: Vec<ProjectWords> = crate::projects::all(daemon)
        .iter()
        .map(|project| ProjectWords {
            name: project.name.clone(),
            private: project.memory.private.clone(),
            keys: keys(project),
            branches: branches(daemon, &project.name),
            bases: bases(project),
            folder: project
                .folder
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .filter(|folder| *folder != project.name),
        })
        .collect();
    projects.sort_by(|a, b| a.name.cmp(&b.name));
    projects.truncate(flottille_link::MOST_PROJECTS);
    WordList { projects }
}

/// Everything the clean check knows of this machine now.
pub fn known(daemon: &Daemon) -> Known {
    let mut projects: Vec<Proper> = crate::projects::all(daemon)
        .iter()
        .map(|project| proper(daemon, project))
        .collect();
    // A machine that left the user's keeps no say: its words go with it, as its sessions do.
    for list in crate::link::lists_elsewhere(daemon) {
        let words: Vec<ProjectWords> =
            serde_json::from_value(list["words"].clone()).unwrap_or_default();
        projects.extend(
            list["projects"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|project| told(project, &words)),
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
    fn another_machines_project_is_known_by_its_name_remotes_and_words() {
        let words = [ProjectWords {
            name: "orbit".into(),
            private: vec!["Globex".into()],
            keys: vec!["ORB".into()],
            branches: vec!["fix/orbit-upload".into(), "release".into()],
            bases: vec!["release".into()],
            folder: Some("orbit-checkout".into()),
        }];
        let proper = told(
            &json!({"name": "orbit",
                "remotes": ["github.com/acme/orbit-api", "git.example.org/team/orbit-web"]}),
            &words,
        )
        .unwrap();
        assert_eq!(proper.names, ["orbit", "orbit-checkout"]);
        assert_eq!(
            proper.repositories,
            ["acme/orbit-api", "orbit-api", "team/orbit-web", "orbit-web"]
        );
        assert_eq!(proper.hosts, ["git.example.org"]);
        let known = Known {
            projects: vec![proper],
            ..Known::default()
        };
        for (text, what) in [
            (
                "the orbit-web build is slow",
                "`orbit-web` (a repository's name)",
            ),
            ("reports go to Globex", "`Globex` (a private word)"),
            ("as orb-12 said", "`orb-12` (a ticket)"),
            ("on fix/orbit-upload", "`fix/orbit-upload` (a branch)"),
            (
                "in the orbit-checkout folder",
                "`orbit-checkout` (a project's name)",
            ),
        ] {
            let why = refusal(&found(&known, &[text])).unwrap();
            assert!(why.contains(what), "{text}: {why}");
        }
        // Its base branch is every project's word, even told as a branch of its own.
        assert_eq!(refusal(&found(&known, &["cut a release branch"])), None);
    }
}
