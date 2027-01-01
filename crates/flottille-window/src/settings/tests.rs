//! The words of the settings.

use super::subject::find;
use super::subjects::SUBJECTS;
use super::{Reveal, SECTIONS, View, grouped, in_dialog};

#[test]
fn the_compaction_never_says_compactor() {
    let sentences = crate::sentences::english();
    let compaction = sentences
        .iter()
        .filter(|(key, _)| key.starts_with("settings.compaction."));
    assert!(compaction.clone().count() > 20);
    for (key, text) in compaction {
        assert!(!text.contains("compactor"), "{key}: {text}");
    }
}

#[test]
fn a_count_sets_its_thousands_apart() {
    assert_eq!(grouped(0), "0");
    assert_eq!(grouped(999), "999");
    assert_eq!(grouped(1_000), "1,000");
    assert_eq!(grouped(9_400), "9,400");
    assert_eq!(grouped(1_234_567), "1,234,567");
}

/// The names of the settings of before the page, by the subject each is in now: a setting that
/// changes its name keeps the one it had among the words of its line.
const BEFORE: [(&str, &[&str]); 12] = [
    (
        "general",
        &[
            "About you",
            "Name",
            "How to refer to you",
            "Anything every agent should know",
            "Appearance",
            "Colours",
            "Shade",
            "Hidden",
        ],
    ),
    (
        "notifications",
        &[
            "Do not disturb",
            "What rings",
            "Sound",
            "Default sound",
            "Volume",
            "Quiet hours",
            "Notify the phone",
        ],
    ),
    (
        "sessions",
        &[
            "New sessions",
            "Start on",
            "Mode",
            "Session titles",
            "Rules for every project",
            "Remind agents of what is unanswered",
            "End inactive sessions",
            "Resume when a usage limit resets",
            "Compaction",
            "Compact long conversations",
            "Summary written by",
            "Compact automatically",
            "When the context reaches",
            "Or above",
            "Recent messages kept as they are, in tokens",
            "Compact an idle agent before its cache expires",
            "Compact when a session comes back after its cache expired",
            "Long tool results",
            "Cut above",
            "Say when a file is unchanged",
            "Filter command output",
            "Offer the outline of a file",
            "Workspaces folder",
        ],
    ),
    ("reviews", &["Review changes"]),
    (
        "approvals",
        &[
            "Auto judge",
            "Let a model decide in Auto",
            "Model",
            "What the judge is told",
        ],
    ),
    (
        "programs",
        &["Providers", "Accounts", "Forges and trackers"],
    ),
    ("connections", &["Servers", "Web", "Brave Search key"]),
    ("vault", &["Vault"]),
    (
        "memory",
        &[
            "Keep the memory of the work",
            "What a session is given",
            "How long it is kept",
            "The memory writer",
            "Types",
        ],
    ),
    (
        "machines",
        &["Remote", "Hub", "Devices", "Projects from other machines"],
    ),
    (
        "usage",
        &[
            "Cost per merged task",
            "Where the tokens go",
            "Weekly trend",
            "Costliest tasks",
            "Refused and failed calls",
        ],
    ),
    (
        "version",
        &[
            "Update channel",
            "Updates",
            "Check Flottille",
            "Developer mode",
            "Log what Flottille decides",
            "Record timings",
            "Export findings",
        ],
    ),
];

#[test]
fn the_names_of_all_today_s_settings_are_found_by_the_search() {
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
fn a_setting_is_found_by_what_people_call_it() {
    let found = |query: &str| {
        find(&SUBJECTS, query)
            .into_iter()
            .map(|hit| (hit.subject.key, (hit.line.name)()))
            .collect::<Vec<_>>()
    };
    assert_eq!(found("quota")[0].0, "sessions");
    assert!(found("mute").contains(&("notifications", "Do not disturb")));
    // Neither the case nor the accents count, and nothing typed finds nothing.
    assert_eq!(found("QUIÉT")[0], ("notifications", "Quiet hours"));
    assert!(found("  ").is_empty());
    assert!(found("zzzz").is_empty());
}

#[test]
fn a_subject_says_its_name_and_follows_the_one_it_is_in() {
    let mut keys = Vec::new();
    for subject in SUBJECTS {
        assert!(
            !keys.contains(&subject.key),
            "{} is there twice",
            subject.key
        );
        assert!(!(subject.name)().is_empty(), "{} has no name", subject.key);
        if let Some(outer) = subject.within {
            let before = SUBJECTS[keys.len() - 1];
            assert!(
                before.key == outer || before.within == Some(outer),
                "{} is not under {outer}",
                subject.key
            );
        }
        let mut names = Vec::new();
        for line in subject.lines {
            let name = (line.name)();
            assert!(!name.is_empty(), "a line of {} has no name", subject.key);
            assert!(!names.contains(&name), "{name} is there twice");
            names.push(name);
        }
        keys.push(subject.key);
    }
}

#[test]
fn a_link_leads_to_a_line_of_its_subject() {
    let links = [
        Reveal::Judge,
        Reveal::Providers,
        Reveal::Guidance,
        Reveal::Sessions,
        Reveal::Rules,
        Reveal::Compaction,
        Reveal::Vault,
        Reveal::Feature("review".into()),
        Reveal::Feature("connections".into()),
        Reveal::Feature("web".into()),
        Reveal::Feature("compaction".into()),
        Reveal::Version,
        Reveal::Machines,
    ];
    for link in links {
        let (subject, place) = link.place();
        let subject = SUBJECTS.iter().find(|s| s.key == subject);
        let subject = subject.unwrap_or_else(|| panic!("{link:?} goes nowhere"));
        assert!(
            subject.lines.iter().any(|line| line.place == place),
            "{link:?} goes to {place}, which no line of {} names",
            subject.key
        );
    }
}

/// The quick switcher finds a setting by the page's lines and opens the dialog of before.
#[test]
fn a_line_of_a_subject_has_its_place_in_the_dialog() {
    let mut reached = Vec::new();
    for subject in SUBJECTS {
        // The local services have a page of their own beside the dialog, never a tab of it.
        if subject.key == "services" {
            assert_eq!(in_dialog("services", "services"), None);
            continue;
        }
        for line in subject.lines {
            let (tab, view) = in_dialog(subject.key, line.place)
                .unwrap_or_else(|| panic!("the dialog has no {}", line.place));
            let own = !matches!(view, View::Top) || tab == subject.key;
            assert!(
                own || line.place == "notifications-phone",
                "{} of {} is nowhere",
                line.place,
                subject.key
            );
            reached.push(tab);
        }
    }
    for (tab, _) in SECTIONS {
        assert!(reached.contains(&tab), "no setting opens the tab {tab}");
    }
    // A subject alone is where its first setting is.
    assert_eq!(
        in_dialog("sessions", ""),
        Some(("agents", View::Block("new-sessions")))
    );
}
