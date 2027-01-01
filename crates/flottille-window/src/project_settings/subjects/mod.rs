//! The ten subjects of a project's settings, one file each, by the life of a session in it: what the
//! project is made of, how its sessions work, what they use. A setting few need is under "More" of
//! its subject, and one that follows every project's is drawn by `settings/own.rs`.

mod ends;
mod memory;
mod overview;
mod repositories;
mod runs;
mod tickets;
mod told;
mod vault;
mod works;
mod workspaces;

use super::ProjectSettingsPage;
use crate::settings::subject::Subject;

/// Every subject, in the order of the page.
pub static SUBJECTS: [&Subject<ProjectSettingsPage>; 10] = [
    &overview::SUBJECT,
    &repositories::SUBJECT,
    &tickets::SUBJECT,
    &works::SUBJECT,
    &told::SUBJECT,
    &workspaces::SUBJECT,
    &runs::SUBJECT,
    &ends::SUBJECT,
    &vault::SUBJECT,
    &memory::SUBJECT,
];

/// The headings of the list.
mod groups {
    use crate::sentences::say;

    /// The first subject, under no heading.
    pub fn top() -> &'static str {
        ""
    }

    pub fn made_of() -> &'static str {
        say!("project_settings.groups.made_of")
    }

    pub fn sessions() -> &'static str {
        say!("project_settings.groups.sessions")
    }

    pub fn uses() -> &'static str {
        say!("project_settings.groups.uses")
    }
}

#[cfg(test)]
mod tests {
    use super::SUBJECTS;
    use crate::project_settings::Reveal;
    use crate::settings::subject::find;

    /// The names a project's settings had in the dialog, and what only its file said, by the subject
    /// each is in now.
    const BEFORE: [(&str, &[&str]); 10] = [
        (
            "overview",
            &["Notifications", "Remove project", "Hide on this machine"],
        ),
        (
            "repositories",
            &[
                "Repositories",
                "Base branches",
                "Depends on",
                "Forge",
                "Repository on the forge",
                "Host",
                "Its remote",
                "What a workspace takes",
            ],
        ),
        (
            "tickets",
            &[
                "Tracker",
                "Tickets from",
                "Site",
                "Project keys",
                "Account",
                "Lend it to agents too",
            ],
        ),
        ("works", &["Their model", "Agents at work at once"]),
        (
            "told",
            &[
                "Rules",
                "Use only this project's rules",
                "Commands",
                "Skills",
                "Session titles",
                "Title rule",
            ],
        ),
        (
            "workspaces",
            &[
                "Workspaces folder",
                "Prefix",
                "Allowed names",
                "Branch format",
                "Setup",
                "Teardown",
                "Time limit",
                "Variables",
            ],
        ),
        (
            "runs",
            &["Tasks", "Agents may open windows on my screen", "Never run"],
        ),
        (
            "ends",
            &[
                "Features",
                "Review the work",
                "What it checks",
                "Start a review",
                "Commit checks",
                "Commit and pull request checks",
                "Reviewers",
                "Pull request template",
                "How its title is written",
                "Delete the branch after merging",
            ],
        ),
        ("vault", &["Vault"]),
        ("memory", &["Keep the memory of the work"]),
    ];

    #[test]
    fn every_setting_of_a_project_today_is_found_in_its_subject() {
        assert_eq!(BEFORE.map(|(key, _)| key), SUBJECTS.map(|s| s.key));
        for (key, names) in BEFORE {
            for name in names {
                let hits = find(&SUBJECTS, name);
                assert!(
                    hits.iter().any(|hit| hit.subject.key == key),
                    "{name:?} is not found in {key:?}"
                );
            }
        }
    }

    #[test]
    fn a_link_to_a_project_s_settings_leads_to_a_line_of_its_subject() {
        for at in [
            Reveal::Repository("api".into()),
            Reveal::Tracker,
            Reveal::Tasks,
            Reveal::Feature("review".into()),
            Reveal::Vault,
        ] {
            let (subject, place) = at.place();
            let subject = SUBJECTS.iter().find(|known| known.key == subject);
            let lines = subject.expect("a subject").lines;
            assert!(lines.iter().any(|line| line.place == place), "{at:?}");
        }
    }
}
